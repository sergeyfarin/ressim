//! C11 well contract tests (`comp_well_*`).
//!
//! The gates are internal invariants, because no external well oracle exists — see
//! `docs/COMPOSITIONAL_WELL_DESIGN.md`, "Provenance". Nothing here claims agreement with OPM.

use super::assembly::{Face, assemble, assemble_with_well_bhp};
use super::flux::Gravity;
use super::layout::CompositionalLayout;
use super::linear::solve_dense;
use super::relperm::RelativePermeabilityModel;
use super::state::{CompositionalCellState, CompositionalState, RockView};
use super::test_support::{
    evaluate_well_control, rate_constraint_at_bhp, well_source, well_source_at_bhp,
};
use super::timestep::{CompositionalRun, TimestepOptions};
use super::wells::{
    Completion, CompositionalWell, InjectedFluid, RateMeasure, SurfacePhase, WellControl,
    WellError, WellResult, WellSource, rate_limit_binds, take_well_source_evaluations,
};
use crate::fluid::flash::{PhaseState, flash};
use crate::fluid::specification::{FluidSpecification, SurfaceConditions};
use crate::fluid::transport::pinned_surface_conditions;
use crate::fluid::{pinned, units::bar_to_pa};

fn relperm() -> RelativePermeabilityModel {
    RelativePermeabilityModel::Linear
}
/// Peaceman geometry without mobility: 100 mD, 10 m of pay, 200 m spacing, 0.1 m radius.
const WELL_INDEX: f64 = 8.526_988_8e-3 * 2.0 * std::f64::consts::PI * 100.0 * 10.0 / 5.3;

fn cell(p_bar: f64, z: &[f64]) -> CompositionalCellState {
    CompositionalCellState::new(p_bar, z.to_vec()).unwrap()
}

fn rel(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(f64::MIN_POSITIVE)
}

fn producer(target_bar: f64) -> CompositionalWell {
    CompositionalWell::single("P1", 0, WELL_INDEX, WellControl::Bhp { target_bar })
}

fn injector(target_bar: f64, z_inj: Vec<f64>) -> CompositionalWell {
    let mut well = CompositionalWell::single("I1", 0, WELL_INDEX, WellControl::Bhp { target_bar });
    well.injection = Some(InjectedFluid::Hydrocarbon(z_inj));
    well
}

/// A one-cell "grid" for the single-completion tests.
fn one(c: CompositionalCellState) -> Vec<CompositionalCellState> {
    vec![c]
}

/// The single completion's source, for tests written against one connection.
fn only(result: &WellResult) -> &WellSource {
    assert_eq!(result.completions.len(), 1);
    &result.completions[0]
}

/// The pinned ternary with surface conditions attached, for the surface-rate control.
fn spec_with_surface() -> FluidSpecification {
    let base = pinned::ternary().unwrap();
    FluidSpecification::new(
        base.components().to_vec(),
        (0..3)
            .map(|i| (0..3).map(|j| base.interaction(i, j)).collect())
            .collect(),
        base.eos(),
        base.viscosity_model(),
        base.reservoir_temperature_k(),
        Some(pinned_surface_conditions()),
    )
    .unwrap()
}

// ---------------------------------------------------------------------------------------------
// Signs and direction
// ---------------------------------------------------------------------------------------------

/// The sign convention, which every other test depends on: positive means moles entering the cell,
/// so a producer is negative and an injector positive. Getting this backwards gives a well that
/// fills the reservoir while reporting production.
#[test]
fn comp_well_bhp_sign_convention_is_moles_into_the_cell() {
    let spec = pinned::ternary().unwrap();
    let c = cell(200.0, &[0.2, 0.5]);

    let p = well_source(&spec, &relperm(), &producer(150.0), &one(c.clone())).unwrap();
    assert!(p.is_producing());
    for (i, q) in only(&p).component_moles_per_day.iter().enumerate() {
        assert!(
            *q < 0.0,
            "producer component {i} has a positive source: {q}"
        );
    }
    assert!(only(&p).reservoir_rate_m3_per_day < 0.0);

    let inj = well_source(
        &spec,
        &relperm(),
        &injector(250.0, vec![1.0, 0.0, 0.0]),
        &one(c.clone()),
    )
    .unwrap();
    assert!(!inj.is_producing());
    assert!(inj.total_moles_per_day() > 0.0);
    assert!(only(&inj).reservoir_rate_m3_per_day > 0.0);
}

/// A larger drawdown produces more, monotonically. The connection law's basic behaviour.
#[test]
fn comp_well_bhp_production_increases_with_drawdown() {
    let spec = pinned::ternary().unwrap();
    let c = cell(200.0, &[0.2, 0.5]);

    let mut previous = 0.0;
    for bhp in [199.0, 190.0, 170.0, 150.0, 120.0] {
        let s = well_source(&spec, &relperm(), &producer(bhp), &one(c.clone())).unwrap();
        let rate = -s.total_moles_per_day();
        assert!(
            rate > previous,
            "bhp {bhp}: rate {rate} did not exceed {previous}"
        );
        previous = rate;
    }
}

/// A producer whose BHP exceeds the cell pressure is not producing, and it does not become an
/// injector of a composition nobody specified.
#[test]
fn comp_well_a_producer_above_cell_pressure_is_shut_in() {
    let spec = pinned::ternary().unwrap();
    let c = cell(150.0, &[0.2, 0.5]);
    for bhp in [150.0, 160.0, 300.0] {
        let s = well_source(&spec, &relperm(), &producer(bhp), &one(c.clone())).unwrap();
        assert_eq!(s.total_moles_per_day(), 0.0, "bhp {bhp}");
        assert_eq!(only(&s).reservoir_rate_m3_per_day, 0.0);
        assert!(only(&s).component_moles_per_day.iter().all(|q| *q == 0.0));
    }
}

/// #291: exactly at zero drawdown a producer's rate is zero, but its derivatives are the flowing
/// well's. The rate has a corner there, and a Newton step that lands on it has to see the side the
/// well flows on. Checked against one-sided differences from that side.
#[test]
fn comp_well_a_producer_at_zero_drawdown_has_the_flowing_derivatives() {
    let spec = pinned::ternary().unwrap();
    let z = [0.2, 0.5];
    let (p, head) = (150.0, 5.0);
    let at = |p_cell: f64, bhp: f64| {
        let mut well = producer(bhp);
        well.completions[0].head_offset_bar = head;
        let result = well_source(&spec, &relperm(), &well, &one(cell(p_cell, &z))).unwrap();
        only(&result).clone()
    };
    let corner = at(p, p - head);
    assert_eq!(corner.potential_bar, 0.0);
    assert_eq!(corner.component_moles_per_day, vec![0.0; 3]);
    assert_eq!(corner.reservoir_rate_m3_per_day, 0.0);

    let h = 1e-5;
    let (raised, lowered) = (at(p + h, p - head), at(p, p - head - h));
    for i in 0..3 {
        let by_pressure = raised.component_moles_per_day[i] / h;
        let by_bhp = -lowered.component_moles_per_day[i] / h;
        assert!(by_pressure < 0.0 && by_bhp > 0.0, "component {i}");
        assert!(rel(corner.cell_jacobian[i][0], by_pressure) < 1e-5);
        assert!(rel(corner.bhp_derivative[i], by_bhp) < 1e-5);
        // No flow, so the composition of what flows changes nothing yet.
        assert_eq!(corner.cell_jacobian[i][1..], [0.0, 0.0]);
    }

    // Just past the corner the well is shut off, derivatives included.
    let shut = at(p - h, p - head);
    assert!(shut.cell_jacobian.iter().flatten().all(|d| *d == 0.0));
    assert!(shut.bhp_derivative.iter().all(|d| *d == 0.0));
}

/// #295: an injector at or below its cell pressure is shut in, whatever fixes its BHP and however
/// many completions it has. It used to draw the cell's own fluid.
#[test]
fn comp_well_an_injector_below_cell_pressure_is_shut_in() {
    let spec = pinned::ternary().unwrap();
    let cells = vec![cell(150.0, &[0.2, 0.5]); 2];
    for completions in [1, 2] {
        for at_rate_limit in [false, true] {
            for bhp in [50.0, 140.0, 150.0, 160.0] {
                let mut well = multi_producer(bhp, [WELL_INDEX; 3], [0.0; 3]);
                well.completions.truncate(completions);
                well.injection = Some(InjectedFluid::Hydrocarbon(vec![0.7, 0.3, 0.0]));
                if at_rate_limit {
                    well.control = WellControl::MolarRate {
                        target_mol_per_day: 1.0e12,
                        bhp_limit_bar: bhp,
                    };
                }
                let result = well_source(&spec, &relperm(), &well, &cells).unwrap();
                let label = format!("{completions} completions, limit {at_rate_limit}, bhp {bhp}");
                assert_eq!(result.on_bhp_limit, at_rate_limit, "{label}");
                assert_eq!(result.completions.len(), completions, "{label}");
                for source in &result.completions {
                    if bhp > 150.0 {
                        assert!(source.reservoir_rate_m3_per_day > 0.0, "{label}");
                        assert!(source.component_moles_per_day[0] > 0.0, "{label}");
                    } else {
                        assert_eq!(source.component_moles_per_day, vec![0.0; 3], "{label}");
                        assert_eq!(source.reservoir_rate_m3_per_day, 0.0, "{label}");
                    }
                }
            }
        }
    }
}

/// #295: a rate control's direction is the sign of its target, so a producer that carries an
/// injection stream does not inject it when its BHP limit is above the cell pressure.
#[test]
fn comp_well_a_rate_controls_direction_is_the_sign_of_its_target() {
    let spec = pinned::ternary().unwrap();
    let cells = one(cell(150.0, &[0.2, 0.5]));
    let at = |target: f64, limit: f64, stream: bool| {
        let mut well = producer(0.0);
        well.control = WellControl::MolarRate {
            target_mol_per_day: target,
            bhp_limit_bar: limit,
        };
        well.injection = stream.then(|| InjectedFluid::Hydrocarbon(vec![1.0, 0.0, 0.0]));
        well_source(&spec, &relperm(), &well, &cells)
    };
    let shut = at(-1.0e6, 160.0, true).unwrap();
    assert!(shut.on_bhp_limit);
    assert_eq!(shut.total_moles_per_day(), 0.0);
    let (with, without) = (at(-1.0e6, 100.0, true), at(-1.0e6, 100.0, false));
    assert!(with.as_ref().unwrap().total_moles_per_day() < 0.0);
    assert_eq!(with, without);
}

/// #295: the mirror of [`comp_well_a_producer_at_zero_drawdown_has_the_flowing_derivatives`].
#[test]
fn comp_well_an_injector_at_zero_drawdown_has_the_flowing_derivatives() {
    let spec = pinned::ternary().unwrap();
    let (p, head) = (150.0, 5.0);
    let stream = [0.7, 0.3, 0.0];
    let at = |p_cell: f64, bhp: f64| {
        let mut well = injector(bhp, stream.to_vec());
        well.completions[0].head_offset_bar = head;
        let cells = one(cell(p_cell, &[0.2, 0.5]));
        only(&well_source(&spec, &relperm(), &well, &cells).unwrap()).clone()
    };
    let corner = at(p, p - head);
    assert_eq!(corner.potential_bar, 0.0);
    assert_eq!(corner.component_moles_per_day, vec![0.0; 3]);
    assert_eq!(corner.reservoir_rate_m3_per_day, 0.0);

    let h = 1e-5;
    let (lowered, raised) = (at(p - h, p - head), at(p, p - head + h));
    for i in 0..2 {
        let by_pressure = -lowered.component_moles_per_day[i] / h;
        let by_bhp = raised.component_moles_per_day[i] / h;
        assert!(by_pressure < 0.0 && by_bhp > 0.0, "component {i}");
        assert!(rel(corner.cell_jacobian[i][0], by_pressure) < 1e-5);
        assert!(rel(corner.bhp_derivative[i], by_bhp) < 1e-5);
        assert_eq!(corner.cell_jacobian[i][1..], [0.0, 0.0]);
    }
    // The stream has none of the last component.
    assert_eq!(corner.cell_jacobian[2], vec![0.0; 3]);

    let shut = at(p + h, p - head);
    assert!(shut.cell_jacobian.iter().flatten().all(|d| *d == 0.0));
    assert!(shut.bhp_derivative.iter().all(|d| *d == 0.0));
}

/// The head offset shifts the connection pressure, so a deeper completion draws harder at the same
/// datum BHP.
#[test]
fn comp_well_head_offset_shifts_the_connection_pressure() {
    let spec = pinned::ternary().unwrap();
    let c = cell(200.0, &[0.2, 0.5]);
    let mut deep = producer(150.0);
    deep.completions[0].head_offset_bar = 20.0;

    let flat = well_source(&spec, &relperm(), &producer(150.0), &one(c.clone())).unwrap();
    let with_head = well_source(&spec, &relperm(), &deep, &one(c.clone())).unwrap();

    // p_conn = 170 instead of 150, so the drawdown is smaller and so is the rate.
    assert!(-with_head.total_moles_per_day() < -flat.total_moles_per_day());
    // And it matches shifting the BHP directly.
    let equivalent = well_source(&spec, &relperm(), &producer(170.0), &one(c.clone())).unwrap();
    assert!(
        rel(
            with_head.total_moles_per_day(),
            equivalent.total_moles_per_day()
        ) < 1e-12
    );
}

// ---------------------------------------------------------------------------------------------
// Composition
// ---------------------------------------------------------------------------------------------

/// A producer removes the cell's own fluid, and the mix it removes is not the cell's overall
/// composition — the phases move at different mobilities, which is the compositional effect.
#[test]
fn comp_well_producer_draws_the_cells_fluid() {
    let spec = pinned::ternary().unwrap();
    let c = cell(150.0, &[0.2, 0.5]);
    let state = flash(
        &spec,
        bar_to_pa(150.0),
        spec.reservoir_temperature_k(),
        &c.overall_composition(),
        None,
    )
    .unwrap();
    assert_eq!(state.phase_state, PhaseState::TwoPhase);

    let s = well_source(&spec, &relperm(), &producer(120.0), &one(c.clone())).unwrap();
    let total = s.total_moles_per_day();
    let produced: Vec<f64> = only(&s)
        .component_moles_per_day
        .iter()
        .map(|q| q / total)
        .collect();

    // Every component is produced.
    assert!(produced.iter().all(|f| *f > 0.0));
    assert!((produced.iter().sum::<f64>() - 1.0).abs() < 1e-12);

    // The light components are over-represented relative to the cell, because the vapour is more
    // mobile. Compare against the cell's overall composition.
    let z = c.overall_composition();
    assert!(
        produced[1] > z[1],
        "methane should be over-produced: {} vs {} in place",
        produced[1],
        z[1]
    );
    assert!(
        produced[2] < z[2],
        "n-decane should be under-produced: {} vs {} in place",
        produced[2],
        z[2]
    );
}

/// An injector delivers **exactly** the prescribed composition. Nothing about the cell's fluid may
/// enter the injected stream — that is the property that makes injection auditable.
#[test]
fn comp_well_injector_delivers_exactly_the_prescribed_composition() {
    let spec = pinned::ternary().unwrap();
    let z_inj = vec![0.7, 0.3, 0.0];

    for cell_z in [vec![0.2, 0.5], vec![0.05, 0.05], vec![0.4, 0.4]] {
        let c = cell(150.0, &cell_z);
        let s = well_source(
            &spec,
            &relperm(),
            &injector(250.0, z_inj.clone()),
            &one(c.clone()),
        )
        .unwrap();
        let total = s.total_moles_per_day();
        assert!(total > 0.0);
        for i in 0..3 {
            let fraction = only(&s).component_moles_per_day[i] / total;
            assert!(
                (fraction - z_inj[i]).abs() < 1e-12,
                "cell {cell_z:?}: injected fraction {fraction} for component {i}, prescribed {}",
                z_inj[i]
            );
        }
    }
}

/// **The failure the plan names.** An injector delivering a vapour into a liquid-filled cell must
/// still inject: using the vapour relative permeability at the *cell's* saturation would be zero
/// and would eliminate injectivity for a reason that has nothing to do with the well.
#[test]
fn comp_well_a_vapour_injector_into_a_liquid_cell_still_injects() {
    let spec = pinned::binary().unwrap();
    // 400 bar is single-phase liquid; there is no vapour in the cell at all.
    let c = cell(400.0, &[0.6]);
    let state = flash(
        &spec,
        bar_to_pa(400.0),
        spec.reservoir_temperature_k(),
        &c.overall_composition(),
        None,
    )
    .unwrap();
    assert_eq!(state.phase_state, PhaseState::SingleLiquid);

    // Inject nearly pure methane, which at the connection pressure is a vapour or a light
    // supercritical fluid — in either case not the cell's liquid.
    let s = well_source(
        &spec,
        &relperm(),
        &injector(450.0, vec![0.999, 0.001]),
        &one(c.clone()),
    )
    .unwrap();
    assert!(
        s.total_moles_per_day() > 0.0,
        "injectivity vanished: {} mol/day",
        s.total_moles_per_day()
    );
    assert!(only(&s).reservoir_rate_m3_per_day > 0.0);
}

/// A positive rate target makes the well an injector, so one with nothing to inject is an error,
/// whether or not its BHP limit lets it flow now. It used to be shut in without a word (#295). On
/// BHP control a well without a stream is a producer.
#[test]
fn comp_well_an_injector_without_a_composition_is_rejected() {
    let spec = pinned::ternary().unwrap();
    for bhp_limit_bar in [140.0, 150.0, 160.0] {
        let mut well = producer(0.0);
        well.control = WellControl::MolarRate {
            target_mol_per_day: 1.0e6,
            bhp_limit_bar,
        };
        let result = well_source(&spec, &relperm(), &well, &one(cell(150.0, &[0.2, 0.5])));
        assert!(
            matches!(result, Err(WellError::MissingInjectionComposition { .. })),
            "limit {bhp_limit_bar} bar: {result:?}"
        );
    }
}

#[test]
fn comp_well_rejects_an_invalid_well_index() {
    let spec = pinned::ternary().unwrap();
    let c = cell(200.0, &[0.2, 0.5]);
    for bad in [-1.0, f64::NAN, f64::INFINITY] {
        let mut well = producer(150.0);
        well.completions[0].well_index = bad;
        assert!(matches!(
            well_source(&spec, &relperm(), &well, &one(c.clone())),
            Err(WellError::InvalidWellIndex { .. })
        ));
    }
}

// ---------------------------------------------------------------------------------------------
// Derivatives
// ---------------------------------------------------------------------------------------------

/// The `N x N` cell block and the `N x 1` BHP column against finite differences. Both come from one
/// AD evaluation, so a disagreement between them is impossible by construction — this checks they
/// are both right rather than merely consistent.
#[test]
fn comp_well_derivatives_match_finite_differences() {
    let cases: Vec<(&str, FluidSpecification, CompositionalWell, f64, Vec<f64>)> = vec![
        (
            "ternary producer, two-phase",
            pinned::ternary().unwrap(),
            producer(150.0),
            200.0,
            vec![0.2, 0.5],
        ),
        (
            "binary producer, liquid",
            pinned::binary().unwrap(),
            producer(380.0),
            400.0,
            vec![0.6],
        ),
        (
            "ternary injector",
            pinned::ternary().unwrap(),
            injector(250.0, vec![0.7, 0.3, 0.0]),
            200.0,
            vec![0.2, 0.5],
        ),
    ];

    let mut worst = (0.0f64, String::new());

    for (name, spec, well, p, z) in cases {
        let n = spec.component_count();
        let bhp = match well.control {
            WellControl::Bhp { target_bar } => target_bar,
            _ => unreachable!(),
        };
        let base = well_source_at_bhp(&spec, &relperm(), &well, &one(cell(p, &z)), bhp).unwrap();

        // Cell pressure.
        let h = 1e-3;
        let up = well_source_at_bhp(&spec, &relperm(), &well, &one(cell(p + h, &z)), bhp).unwrap();
        let dn = well_source_at_bhp(&spec, &relperm(), &well, &one(cell(p - h, &z)), bhp).unwrap();
        for i in 0..n {
            let fd = (only(&up).component_moles_per_day[i] - only(&dn).component_moles_per_day[i])
                / (2.0 * h);
            let scale = fd
                .abs()
                .max(only(&base).component_moles_per_day[i].abs() * 1e-3)
                .max(1e-6);
            let e = (only(&base).cell_jacobian[i][0] - fd).abs() / scale;
            if e > worst.0 {
                worst = (e, format!("{name}/dS{i}/dp"));
            }
        }

        // Cell composition.
        for k in 0..(n - 1) {
            let hz = 1e-6;
            let mut zp = z.clone();
            let mut zm = z.clone();
            zp[k] += hz;
            zm[k] -= hz;
            let up = well_source_at_bhp(&spec, &relperm(), &well, &one(cell(p, &zp)), bhp).unwrap();
            let dn = well_source_at_bhp(&spec, &relperm(), &well, &one(cell(p, &zm)), bhp).unwrap();
            for i in 0..n {
                let fd = (only(&up).component_moles_per_day[i]
                    - only(&dn).component_moles_per_day[i])
                    / (2.0 * hz);
                let scale = fd
                    .abs()
                    .max(only(&base).component_moles_per_day[i].abs() * 1e-3)
                    .max(1e-6);
                let e = (only(&base).cell_jacobian[i][1 + k] - fd).abs() / scale;
                if e > worst.0 {
                    worst = (e, format!("{name}/dS{i}/dz{k}"));
                }
            }
        }

        // BHP.
        let hb = 1e-3;
        let up = well_source_at_bhp(&spec, &relperm(), &well, &one(cell(p, &z)), bhp + hb).unwrap();
        let dn = well_source_at_bhp(&spec, &relperm(), &well, &one(cell(p, &z)), bhp - hb).unwrap();
        for i in 0..n {
            let fd = (only(&up).component_moles_per_day[i] - only(&dn).component_moles_per_day[i])
                / (2.0 * hb);
            let scale = fd
                .abs()
                .max(only(&base).component_moles_per_day[i].abs() * 1e-3)
                .max(1e-6);
            let e = (only(&base).bhp_derivative[i] - fd).abs() / scale;
            if e > worst.0 {
                worst = (e, format!("{name}/dS{i}/dbhp"));
            }
        }
    }

    assert!(
        worst.0 < 1e-4,
        "well derivatives disagree with FD: worst {:e} at {}",
        worst.0,
        worst.1
    );
}

/// A producer's rate falls as the BHP rises, so every BHP derivative is positive (less negative
/// production). A sign error here would make the rate-control solve run the wrong way.
#[test]
fn comp_well_bhp_derivative_has_the_right_sign() {
    let spec = pinned::ternary().unwrap();
    let c = cell(200.0, &[0.2, 0.5]);

    let p =
        well_source_at_bhp(&spec, &relperm(), &producer(150.0), &one(c.clone()), 150.0).unwrap();
    for (i, d) in only(&p).bhp_derivative.iter().enumerate() {
        assert!(
            *d > 0.0,
            "producer component {i}: dS/dbhp = {d} should be positive"
        );
    }

    let z_inj = vec![0.7, 0.3, 0.0];
    let inj = injector(250.0, z_inj.clone());
    let s = well_source_at_bhp(&spec, &relperm(), &inj, &one(c.clone()), 250.0).unwrap();
    for (i, d) in only(&s).bhp_derivative.iter().enumerate() {
        if z_inj[i] == 0.0 {
            // A component the stream does not contain has an exactly zero rate and an exactly
            // zero derivative. Not an oversight — there is nothing of it to inject.
            assert_eq!(*d, 0.0, "injector component {i} is absent from the stream");
            continue;
        }
        assert!(
            *d > 0.0,
            "injector component {i}: dS/dbhp = {d} should be positive"
        );
    }
}

/// What an injector takes from the cell, and what it does not.
///
/// The **composition** is the prescribed stream's and nothing about the cell changes it. The
/// **rate** is the cell's business twice over: through the drawdown, and through the cell's total
/// mobility, which is the resistance the stream has to move through. Separating those two is the
/// whole content of the connection law, so both halves are asserted here.
///
/// ResSim used to take the mobility from the injected stream as well, which made the whole source
/// independent of the cell's composition. C12 measured that against `flowexp_comp` and it
/// over-injects while the perforation cell is still unswept — see `wells.rs`.
#[test]
fn comp_well_injector_composition_is_prescribed_but_its_rate_is_the_cells() {
    let spec = pinned::ternary().unwrap();
    let inj = injector(250.0, vec![0.7, 0.3, 0.0]);
    let base = well_source_at_bhp(
        &spec,
        &relperm(),
        &inj,
        &one(cell(200.0, &[0.2, 0.5])),
        250.0,
    )
    .unwrap();

    // The rate depends on the cell's composition, because the mobility does. A component the
    // stream does not carry still has an exactly zero row: there is nothing of it to inject.
    for i in 0..3 {
        if only(&base).component_moles_per_day[i] == 0.0 {
            assert_eq!(only(&base).cell_jacobian[i][1], 0.0);
            assert_eq!(only(&base).cell_jacobian[i][2], 0.0);
            continue;
        }
        assert!(
            only(&base).cell_jacobian[i][1] != 0.0 || only(&base).cell_jacobian[i][2] != 0.0,
            "component {i}: the injection rate must move with the cell's mobility"
        );
    }

    // The *rate* does depend on the cell pressure, through the drawdown — that is not the same
    // thing as the stream depending on the cell's fluid, and it must not be zero. A higher cell
    // pressure means less injection, so the derivative is negative.
    for i in 0..3 {
        if only(&base).component_moles_per_day[i] == 0.0 {
            continue;
        }
        assert!(
            only(&base).cell_jacobian[i][0] < 0.0,
            "component {i}: raising the cell pressure should reduce injection, got {}",
            only(&base).cell_jacobian[i][0]
        );
    }

    // And the composition entering the cell is unchanged by the cell's state: the mobility is one
    // scalar multiplying every component, so the ratios are constant however the cell differs.
    let nearby = well_source_at_bhp(
        &spec,
        &relperm(),
        &inj,
        &one(cell(210.0, &[0.4, 0.4])),
        250.0,
    )
    .unwrap();
    let base_total: f64 = only(&base).component_moles_per_day.iter().sum();
    let nearby_total: f64 = only(&nearby).component_moles_per_day.iter().sum();
    for i in 0..3 {
        let a = only(&base).component_moles_per_day[i] / base_total;
        let b = only(&nearby).component_moles_per_day[i] / nearby_total;
        assert!(
            (a - b).abs() < 1e-12,
            "component {i}: injected fraction moved from {a} to {b}"
        );
    }
}

// ---------------------------------------------------------------------------------------------
// Controls
// ---------------------------------------------------------------------------------------------

/// A molar rate target is achieved when it is achievable, and the BHP that achieves it is reported.
#[test]
fn comp_well_molar_rate_control_hits_its_target() {
    let spec = pinned::ternary().unwrap();
    let c = cell(200.0, &[0.2, 0.5]);

    // Find an achievable rate by asking what a moderate drawdown gives.
    let reference = well_source(&spec, &relperm(), &producer(180.0), &one(c.clone())).unwrap();
    let target = reference.total_moles_per_day();
    assert!(target < 0.0);

    let mut well = producer(0.0);
    well.control = WellControl::MolarRate {
        target_mol_per_day: target,
        bhp_limit_bar: 50.0,
    };
    let s = well_source(&spec, &relperm(), &well, &one(c.clone())).unwrap();

    assert!(!s.on_bhp_limit, "the limit should not have bound");
    assert!(
        rel(s.total_moles_per_day(), target) < 1e-6,
        "achieved {} against a target of {target}",
        s.total_moles_per_day()
    );
    assert!(
        (s.bhp_bar - 180.0).abs() < 1e-3,
        "the solved BHP is {}, expected about 180",
        s.bhp_bar
    );
}

/// When the BHP limit binds, the well reverts to BHP control at the limit and reports the achieved
/// rate — not the target it could not reach.
#[test]
fn comp_well_a_binding_bhp_limit_overrides_the_rate_target() {
    let spec = pinned::ternary().unwrap();
    let c = cell(200.0, &[0.2, 0.5]);

    let at_limit = well_source(&spec, &relperm(), &producer(150.0), &one(c.clone())).unwrap();
    // Ask for ten times what the limit can deliver.
    let target = at_limit.total_moles_per_day() * 10.0;

    let mut well = producer(0.0);
    well.control = WellControl::MolarRate {
        target_mol_per_day: target,
        bhp_limit_bar: 150.0,
    };
    let s = well_source(&spec, &relperm(), &well, &one(c.clone())).unwrap();

    assert!(s.on_bhp_limit, "the limit must be reported as binding");
    assert_eq!(s.bhp_bar, 150.0);
    assert!(
        rel(s.total_moles_per_day(), at_limit.total_moles_per_day()) < 1e-12,
        "the achieved rate is not the limit's rate"
    );
    assert!(
        s.total_moles_per_day() > target,
        "the achieved production must be less than the unreachable target"
    );
}

/// The same for an injector, whose limit is a maximum rather than a minimum.
#[test]
fn comp_well_an_injector_respects_its_bhp_limit() {
    let spec = pinned::ternary().unwrap();
    let c = cell(200.0, &[0.2, 0.5]);
    let z_inj = vec![0.7, 0.3, 0.0];

    let at_limit = well_source(
        &spec,
        &relperm(),
        &injector(230.0, z_inj.clone()),
        &one(c.clone()),
    )
    .unwrap();
    let target = at_limit.total_moles_per_day() * 10.0;

    let mut well = injector(0.0, z_inj);
    well.control = WellControl::MolarRate {
        target_mol_per_day: target,
        bhp_limit_bar: 230.0,
    };
    let s = well_source(&spec, &relperm(), &well, &one(c.clone())).unwrap();

    assert!(s.on_bhp_limit);
    assert_eq!(s.bhp_bar, 230.0);
    assert!(s.total_moles_per_day() < target);
    assert!(s.total_moles_per_day() > 0.0, "it must still be injecting");
}

/// Surface volumetric control goes through C5's single-stage flash, and it is **not** a reservoir
/// rate. The two differ by the formation volume factor, and the test checks they differ by a lot
/// rather than checking that they agree.
#[test]
fn comp_well_surface_rate_control_is_not_a_reservoir_rate() {
    let spec = spec_with_surface();
    let c = cell(200.0, &[0.2, 0.5]);

    let reference = well_source(&spec, &relperm(), &producer(180.0), &one(c.clone())).unwrap();
    let reservoir_rate = only(&reference).reservoir_rate_m3_per_day;
    assert!(reservoir_rate < 0.0);

    // What that same well delivers at surface, as gas.
    let stream: Vec<f64> = only(&reference)
        .component_moles_per_day
        .iter()
        .map(|m| -m)
        .collect();
    let separated = crate::fluid::transport::surface_separation(&spec, &stream).unwrap();
    let surface_gas = separated.vapour_volume;

    assert!(
        surface_gas > 50.0 * reservoir_rate.abs(),
        "surface gas {surface_gas} is not much larger than the reservoir rate {}; \
         the two should differ by the formation volume factor",
        reservoir_rate.abs()
    );

    // Now control on it and check the target is hit.
    let mut well = producer(0.0);
    well.control = WellControl::SurfaceRate {
        target_m3_per_day: -surface_gas,
        phase: SurfacePhase::Vapour,
        bhp_limit_bar: 50.0,
    };
    let s = well_source(&spec, &relperm(), &well, &one(c.clone())).unwrap();
    assert!(!s.on_bhp_limit);
    assert!(
        (s.bhp_bar - 180.0).abs() < 1e-2,
        "the solved BHP is {}, expected about 180",
        s.bhp_bar
    );
}

/// Surface control without pinned surface conditions is refused rather than assuming a standard
/// state.
#[test]
fn comp_well_surface_control_requires_pinned_conditions() {
    let spec = pinned::ternary().unwrap();
    assert!(spec.surface().is_none());
    let c = cell(200.0, &[0.2, 0.5]);

    let mut well = producer(0.0);
    well.control = WellControl::SurfaceRate {
        target_m3_per_day: -100.0,
        phase: SurfacePhase::Vapour,
        bhp_limit_bar: 50.0,
    };
    assert!(matches!(
        well_source(&spec, &relperm(), &well, &one(c.clone())),
        Err(WellError::SurfaceConditionsNotPinned)
    ));
}

/// Surface conditions are validated by the specification, so an implausible pair cannot reach the
/// well model at all.
#[test]
fn comp_well_surface_conditions_are_validated_upstream() {
    let base = pinned::ternary().unwrap();
    let build = |s: SurfaceConditions| {
        FluidSpecification::new(
            base.components().to_vec(),
            vec![vec![0.0; 3]; 3],
            base.eos(),
            base.viscosity_model(),
            base.reservoir_temperature_k(),
            Some(s),
        )
    };
    assert!(
        build(SurfaceConditions {
            pressure_pa: -1.0,
            temperature_k: 288.71
        })
        .is_err()
    );
    assert!(build(pinned_surface_conditions()).is_ok());
}

// ---------------------------------------------------------------------------------------------
// Inventory closure through the lifecycle
// ---------------------------------------------------------------------------------------------

/// The closure gate: over several accepted steps, what the grid lost equals what the well produced.
/// C10's test used an imposed source; this drives the same closure through a real well whose rate
/// changes as the cell depletes.
#[test]
fn comp_well_production_closes_the_grid_inventory_over_several_steps() {
    let spec = pinned::ternary().unwrap();
    let cells = 3;
    let layout = CompositionalLayout::new(3, cells, 0, 0).unwrap();
    let state = CompositionalState::new(
        &layout,
        (0..cells).map(|_| cell(220.0, &[0.2, 0.5])).collect(),
    )
    .unwrap();
    let pore_volumes = vec![1000.0; cells];
    let rock = RockView {
        pore_volume_ref_m3: &pore_volumes,
        reference_pressure_bar: 200.0,
        compressibility_per_bar: 4.0e-5,
    };
    let faces: Vec<Face> = (0..cells - 1)
        .map(|i| Face {
            cell_i: i,
            cell_j: i + 1,
            geom_t: 8.526_988_8e-3 * 100.0 * (100.0 * 10.0) / 100.0,
            gravity: Gravity::OFF,
        })
        .collect();

    let mut run = CompositionalRun::new(state);
    let initial = run.accepted_inventory(&spec, &rock).unwrap();
    let initial_total: Vec<f64> = (0..3)
        .map(|i| initial.iter().map(|c| c[i]).sum::<f64>())
        .collect();

    // A producer on the last cell, at a BHP that depletes it slowly.
    let mut well = producer(215.0);
    well.completions[0].cell = 2;

    let mut produced = vec![0.0; 3];
    for _ in 0..5 {
        // The well's source is re-evaluated at the current state each step, which is what makes
        // this a well rather than a fixed source.
        let source = well_source(&spec, &relperm(), &well, run.state().cells()).unwrap();
        let mut sources = vec![vec![0.0; 3]; cells];
        source.add_to_sources(&mut sources);

        let report = run.step(
            &spec,
            &layout,
            &rock,
            &relperm(),
            &faces,
            &[],
            &sources,
            1.0,
            TimestepOptions::default(),
        );
        assert!(report.succeeded(), "{report:?}");
        let dt = report.accepted_dt_days.unwrap();
        for i in 0..3 {
            produced[i] += dt * only(&source).component_moles_per_day[i];
        }
    }

    let final_inventory = run.accepted_inventory(&spec, &rock).unwrap();
    for i in 0..3 {
        let final_total: f64 = final_inventory.iter().map(|c| c[i]).sum();
        let lost = initial_total[i] - final_total;
        let removed = -produced[i];
        assert!(
            (lost - removed).abs() / removed.abs().max(1.0) < 1e-6,
            "component {i}: the grid lost {lost} moles but the well removed {removed}"
        );
        assert!(removed > 0.0, "component {i} was not produced at all");
    }

    // And the rate must have declined as the cell depleted, which is the behaviour that makes this
    // a well rather than a constant source.
    assert!(run.state().cell(2).pressure_bar < 220.0);
}

/// Injection adds exactly the prescribed stream to the grid, and the grid's composition moves
/// toward it.
#[test]
fn comp_well_injection_adds_the_prescribed_stream_to_the_grid() {
    let spec = pinned::ternary().unwrap();
    let layout = CompositionalLayout::new(3, 1, 0, 0).unwrap();
    let state = CompositionalState::new(&layout, vec![cell(200.0, &[0.05, 0.25])]).unwrap();
    let pore_volumes = vec![1000.0];
    let rock = RockView {
        pore_volume_ref_m3: &pore_volumes,
        reference_pressure_bar: 200.0,
        compressibility_per_bar: 4.0e-5,
    };

    let mut run = CompositionalRun::new(state);
    let initial = run.accepted_inventory(&spec, &rock).unwrap();

    // A BHP well above the cell's pressure, and a well index scaled down so a single 1000 m3 cell
    // is not filled in one step. At the full index this well delivers ~4e5 m3/day into 1000 m3 of
    // pore volume, which is a statement about the test grid rather than about the well model.
    let mut well = injector(280.0, vec![1.0, 0.0, 0.0]); // pure CO2
    well.completions[0].cell = 0;
    well.completions[0].well_index = WELL_INDEX * 1e-4;

    for step in 0..3 {
        let source = well_source(&spec, &relperm(), &well, run.state().cells()).unwrap();
        assert!(
            source.total_moles_per_day() > 0.0,
            "step {step}: injection stopped at cell pressure {}",
            run.state().cell(0).pressure_bar
        );
        let sources = vec![vec![0.0; 3]; 1];
        let report = run.step(
            &spec,
            &layout,
            &rock,
            &relperm(),
            &[],
            std::slice::from_ref(&well),
            &sources,
            0.05,
            TimestepOptions::default(),
        );
        assert!(report.succeeded(), "{report:?}");
    }

    // The run's own cumulative, which comes from the rate each accepted solve actually ran at.
    // Accumulating a rate evaluated before or after a step is off by however much it moved during
    // the step, and for a BHP injector against a pressurizing cell that is not small — 0.25% over
    // three steps here, which is far outside the closure this test checks.
    let injected: Vec<f64> = run.cumulative_well_moles()[0].clone();

    // Only CO2 was injected.
    assert!(injected[0] > 0.0);
    assert!(injected[1].abs() < 1e-9 * injected[0]);
    assert!(injected[2].abs() < 1e-9 * injected[0]);

    let final_inventory = run.accepted_inventory(&spec, &rock).unwrap();
    for i in 0..3 {
        let gained = final_inventory[0][i] - initial[0][i];
        assert!(
            (gained - injected[i]).abs() / injected[i].abs().max(1.0) < 1e-6,
            "component {i}: the cell gained {gained} but {} was injected",
            injected[i]
        );
    }

    // And the cell is now richer in CO2 and at higher pressure.
    assert!(run.state().cell(0).independent_z()[0] > 0.05);
    assert!(run.state().cell(0).pressure_bar > 200.0);
}

// ---------------------------------------------------------------------------------------------
// Multiple completions
// ---------------------------------------------------------------------------------------------

/// Three cells at the same pressure, for the multi-completion cases.
fn three_cells(p: f64) -> Vec<CompositionalCellState> {
    (0..3).map(|_| cell(p, &[0.2, 0.5])).collect()
}

fn multi_producer(bhp: f64, indices: [f64; 3], heads: [f64; 3]) -> CompositionalWell {
    CompositionalWell {
        id: "P-MULTI".to_string(),
        completions: (0..3)
            .map(|i| Completion {
                cell: i,
                well_index: indices[i],
                head_offset_bar: heads[i],
            })
            .collect(),
        control: WellControl::Bhp { target_bar: bhp },
        injection: None,
    }
}

/// Completions share one BHP and each draws from its own cell. The totals are the sum, and
/// `add_to_sources` places them in the right cells.
#[test]
fn comp_well_multiperf_completions_share_one_bhp() {
    let spec = pinned::ternary().unwrap();
    let cells = three_cells(200.0);
    let well = multi_producer(150.0, [WELL_INDEX, WELL_INDEX, WELL_INDEX], [0.0; 3]);

    let result = well_source(&spec, &relperm(), &well, &cells).unwrap();
    assert_eq!(result.completions.len(), 3);
    assert_eq!(result.bhp_bar, 150.0);
    assert!(result.is_producing());

    // Identical cells, identical indices, no head: every completion must produce the same.
    for i in 1..3 {
        for c in 0..3 {
            assert!(
                rel(
                    result.completions[i].component_moles_per_day[c],
                    result.completions[0].component_moles_per_day[c]
                ) < 1e-12,
                "completion {i} differs from completion 0 on component {c}"
            );
        }
    }

    // The total is three times one completion's.
    let totals = result.total_component_moles_per_day(3);
    for c in 0..3 {
        assert!(
            rel(
                totals[c],
                3.0 * result.completions[0].component_moles_per_day[c]
            ) < 1e-12
        );
    }

    // And they land in the right cells.
    let mut sources = vec![vec![0.0; 3]; 3];
    result.add_to_sources(&mut sources);
    for i in 0..3 {
        assert_eq!(sources[i], result.completions[i].component_moles_per_day);
        assert_eq!(result.completions[i].cell, i);
    }
}

/// A larger well index draws more, proportionally, at the same BHP. The completions differ only
/// through their geometry.
#[test]
fn comp_well_multiperf_rate_scales_with_each_completions_index() {
    let spec = pinned::ternary().unwrap();
    let cells = three_cells(200.0);
    let well = multi_producer(
        150.0,
        [WELL_INDEX, 2.0 * WELL_INDEX, 0.5 * WELL_INDEX],
        [0.0; 3],
    );
    let result = well_source(&spec, &relperm(), &well, &cells).unwrap();

    let base = result.completions[0].total_moles_per_day();
    assert!(rel(result.completions[1].total_moles_per_day(), 2.0 * base) < 1e-12);
    assert!(rel(result.completions[2].total_moles_per_day(), 0.5 * base) < 1e-12);
}

/// Head offsets differ between completions when gravity is enabled, and a deeper completion sees a
/// higher connection pressure from the same shared BHP — so it draws less.
#[test]
fn comp_well_multiperf_head_offsets_differentiate_the_connections() {
    let spec = pinned::ternary().unwrap();
    let cells = three_cells(220.0);
    // Completion 0 at the datum, 1 and 2 progressively deeper.
    let well = multi_producer(150.0, [WELL_INDEX; 3], [0.0, 10.0, 20.0]);
    let result = well_source(&spec, &relperm(), &well, &cells).unwrap();

    let rates: Vec<f64> = result
        .completions
        .iter()
        .map(|s| -s.total_moles_per_day())
        .collect();
    assert!(
        rates[0] > rates[1] && rates[1] > rates[2],
        "a deeper completion should draw less at the same BHP: {rates:?}"
    );

    // The potentials differ by exactly the head offsets.
    assert!(
        (result.completions[0].potential_bar - result.completions[1].potential_bar - 10.0).abs()
            < 1e-12
    );
}

/// **Crossflow is rejected, not clipped.** A producer whose shallow cell is well below the
/// connection pressure would take fluid from the wellbore, and V1 does not model the wellbore
/// mixture that would re-enter the formation.
#[test]
fn comp_well_multiperf_crossflow_is_rejected_not_clipped() {
    let spec = pinned::ternary().unwrap();
    // Two cells well above the BHP and one below it: that last connection would flow backwards.
    let cells = vec![
        cell(220.0, &[0.2, 0.5]),
        cell(210.0, &[0.2, 0.5]),
        cell(140.0, &[0.2, 0.5]),
    ];
    let well = multi_producer(150.0, [WELL_INDEX; 3], [0.0; 3]);

    match well_source(&spec, &relperm(), &well, &cells) {
        Err(WellError::Crossflow {
            completion,
            cell,
            potential_bar,
            ..
        }) => {
            assert_eq!(completion, 2);
            assert_eq!(cell, 2);
            assert!(
                potential_bar < 0.0,
                "the crossflowing completion's potential should be negative: {potential_bar}"
            );
        }
        other => panic!("expected a Crossflow rejection, got {other:?}"),
    }
}

/// The same for an injector: a connection that would draw formation fluid into the wellbore is
/// rejected, because what the other connections then inject would no longer be the prescribed
/// composition.
#[test]
fn comp_well_multiperf_injector_crossflow_is_rejected() {
    let spec = pinned::ternary().unwrap();
    let cells = vec![
        cell(150.0, &[0.2, 0.5]),
        cell(150.0, &[0.2, 0.5]),
        cell(300.0, &[0.2, 0.5]),
    ];
    let mut well = multi_producer(250.0, [WELL_INDEX; 3], [0.0; 3]);
    well.id = "I-MULTI".to_string();
    well.injection = Some(InjectedFluid::Hydrocarbon(vec![0.7, 0.3, 0.0]));

    match well_source(&spec, &relperm(), &well, &cells) {
        Err(WellError::Crossflow {
            completion,
            potential_bar,
            ..
        }) => {
            assert_eq!(completion, 2);
            assert!(potential_bar > 0.0);
        }
        other => panic!("expected a Crossflow rejection, got {other:?}"),
    }
}

/// A **single**-completion well at or above its cell pressure is shut in rather than rejected:
/// there is no other connection for wellbore fluid to have come from, so nothing is being silently
/// invented. The distinction between the two cases is the whole content of the crossflow policy.
#[test]
fn comp_well_a_single_completion_is_shut_in_rather_than_rejected() {
    let spec = pinned::ternary().unwrap();
    let c = cell(150.0, &[0.2, 0.5]);
    let result = well_source(&spec, &relperm(), &producer(200.0), &one(c)).unwrap();
    assert_eq!(result.total_moles_per_day(), 0.0);
    assert!(!result.completions.is_empty());
}

/// Rate control across several completions solves one BHP for the well's **total**, not per
/// connection.
#[test]
fn comp_well_multiperf_rate_control_targets_the_well_total() {
    let spec = pinned::ternary().unwrap();
    let cells = three_cells(220.0);

    let reference = well_source(
        &spec,
        &relperm(),
        &multi_producer(180.0, [WELL_INDEX; 3], [0.0; 3]),
        &cells,
    )
    .unwrap();
    let target = reference.total_moles_per_day();
    assert!(target < 0.0);

    let mut well = multi_producer(0.0, [WELL_INDEX; 3], [0.0; 3]);
    well.control = WellControl::MolarRate {
        target_mol_per_day: target,
        bhp_limit_bar: 50.0,
    };
    let result = well_source(&spec, &relperm(), &well, &cells).unwrap();

    assert!(!result.on_bhp_limit);
    assert!(
        rel(result.total_moles_per_day(), target) < 1e-6,
        "achieved {} against a target of {target}",
        result.total_moles_per_day()
    );
    assert!((result.bhp_bar - 180.0).abs() < 1e-3);
    // Each completion carries its share, and they sum to the target.
    let sum: f64 = result
        .completions
        .iter()
        .map(|s| s.total_moles_per_day())
        .sum();
    assert!(rel(sum, result.total_moles_per_day()) < 1e-15);
}

/// Surface control across several completions flashes the **summed** stream. Summing mole rates is
/// all the mixing a producing wellbore needs; what V1 does not model is a mixture flowing back
/// into the formation, which is why crossflow is rejected rather than this being a limitation.
#[test]
fn comp_well_multiperf_surface_control_flashes_the_summed_stream() {
    let spec = spec_with_surface();
    // Different compositions per cell, so the summed stream is genuinely a mixture.
    let cells = vec![
        cell(220.0, &[0.05, 0.60]),
        cell(220.0, &[0.30, 0.40]),
        cell(220.0, &[0.20, 0.20]),
    ];
    let well = multi_producer(180.0, [WELL_INDEX; 3], [0.0; 3]);
    let result = well_source(&spec, &relperm(), &well, &cells).unwrap();

    let totals = result.total_component_moles_per_day(3);
    // The mixture is not any one completion's stream.
    for i in 0..3 {
        let single = &result.completions[i].component_moles_per_day;
        let differs = (0..3).any(|c| {
            let a = totals[c] / totals.iter().sum::<f64>();
            let b = single[c] / single.iter().sum::<f64>();
            (a - b).abs() > 1e-6
        });
        assert!(differs, "the summed stream matches completion {i} exactly");
    }

    let stream: Vec<f64> = totals.iter().map(|m| -m).collect();
    let separated = crate::fluid::transport::surface_separation(&spec, &stream).unwrap();
    assert!(separated.vapour_volume > 0.0);

    let mut rate_well = multi_producer(0.0, [WELL_INDEX; 3], [0.0; 3]);
    rate_well.control = WellControl::SurfaceRate {
        target_m3_per_day: -separated.vapour_volume,
        phase: SurfacePhase::Vapour,
        bhp_limit_bar: 50.0,
    };
    let solved = well_source(&spec, &relperm(), &rate_well, &cells).unwrap();
    assert!(!solved.on_bhp_limit);
    assert!(
        (solved.bhp_bar - 180.0).abs() < 1e-2,
        "the solved BHP is {}, expected about 180",
        solved.bhp_bar
    );
}

#[test]
fn comp_well_a_well_without_completions_is_rejected() {
    let spec = pinned::ternary().unwrap();
    let well = CompositionalWell {
        id: "EMPTY".to_string(),
        completions: Vec::new(),
        control: WellControl::Bhp { target_bar: 150.0 },
        injection: None,
    };
    assert!(matches!(
        well_source(&spec, &relperm(), &well, &three_cells(200.0)),
        Err(WellError::NoCompletions { .. })
    ));
}

// ---------------------------------------------------------------------------------------------
// The rate equation (C14, #48)
// ---------------------------------------------------------------------------------------------

/// The rate row and its BHP column against finite differences, for both a molar and a surface
/// target. This is the derivative the Newton system uses to eliminate the BHP unknown; an
/// approximate one would converge, but this is exact and is checked as such.
#[test]
fn comp_well_rate_constraint_jacobian_matches_finite_differences() {
    let spec = spec_with_surface();
    let base_cell = cell(200.0, &[0.2, 0.5]);
    let well = producer(180.0);
    let n = spec.component_count();

    let mut worst = (0.0f64, String::new());
    for (name, measure) in [
        ("molar", RateMeasure::Molar),
        ("surface vapour", RateMeasure::Surface(SurfacePhase::Vapour)),
        ("surface total", RateMeasure::Surface(SurfacePhase::Total)),
    ] {
        let probe = rate_constraint_at_bhp(
            &spec,
            &relperm(),
            &well,
            &one(base_cell.clone()),
            180.0,
            0.0,
            measure,
        )
        .unwrap();
        let target = probe.achieved;
        let base = rate_constraint_at_bhp(
            &spec,
            &relperm(),
            &well,
            &one(base_cell.clone()),
            180.0,
            target,
            measure,
        )
        .unwrap();
        assert!(
            base.residual.abs() < 1e-9,
            "{name}: the probe is not its own target"
        );

        let hb = 1e-4;
        let up = rate_constraint_at_bhp(
            &spec,
            &relperm(),
            &well,
            &one(base_cell.clone()),
            180.0 + hb,
            target,
            measure,
        )
        .unwrap();
        let down = rate_constraint_at_bhp(
            &spec,
            &relperm(),
            &well,
            &one(base_cell.clone()),
            180.0 - hb,
            target,
            measure,
        )
        .unwrap();
        let fd = (up.residual - down.residual) / (2.0 * hb);
        let error = (base.bhp_derivative - fd).abs() / fd.abs().max(1e-6);
        if error > worst.0 {
            worst = (error, format!("{name}/dbhp"));
        }

        let hp = 1e-4;
        let up = rate_constraint_at_bhp(
            &spec,
            &relperm(),
            &well,
            &one(cell(200.0 + hp, &[0.2, 0.5])),
            180.0,
            target,
            measure,
        )
        .unwrap();
        let down = rate_constraint_at_bhp(
            &spec,
            &relperm(),
            &well,
            &one(cell(200.0 - hp, &[0.2, 0.5])),
            180.0,
            target,
            measure,
        )
        .unwrap();
        let fd = (up.residual - down.residual) / (2.0 * hp);
        let analytic = base.cell_jacobian[0].1[0];
        let error = (analytic - fd).abs() / fd.abs().max(1e-6);
        if error > worst.0 {
            worst = (error, format!("{name}/dp"));
        }

        for k in 0..(n - 1) {
            let hz = 1e-6;
            let mut zp = vec![0.2, 0.5];
            let mut zm = vec![0.2, 0.5];
            zp[k] += hz;
            zm[k] -= hz;
            let up = rate_constraint_at_bhp(
                &spec,
                &relperm(),
                &well,
                &one(cell(200.0, &zp)),
                180.0,
                target,
                measure,
            )
            .unwrap();
            let down = rate_constraint_at_bhp(
                &spec,
                &relperm(),
                &well,
                &one(cell(200.0, &zm)),
                180.0,
                target,
                measure,
            )
            .unwrap();
            let fd = (up.residual - down.residual) / (2.0 * hz);
            let analytic = base.cell_jacobian[0].1[1 + k];
            let error = (analytic - fd).abs() / fd.abs().max(1e-6);
            if error > worst.0 {
                worst = (error, format!("{name}/dz{k}"));
            }
        }
    }

    assert!(
        worst.0 < 1e-5,
        "the rate-constraint Jacobian disagrees with FD: worst {:e} at {}",
        worst.0,
        worst.1
    );
}

/// **C14's acceptance.** A rate-controlled step now holds the target through the Newton system
/// rather than by a bisection inside assembly, and the accepted rate is the target.
#[test]
fn comp_well_rate_control_holds_its_target_through_the_newton_system() {
    let spec = pinned::ternary().unwrap();
    let layout = CompositionalLayout::new(3, 1, 1, 1).unwrap();
    let state = CompositionalState::new(&layout, vec![cell(220.0, &[0.2, 0.5])]).unwrap();
    let pore_volumes = vec![1000.0];
    let rock = RockView {
        pore_volume_ref_m3: &pore_volumes,
        reference_pressure_bar: 200.0,
        compressibility_per_bar: 4.0e-5,
    };

    // Scale the well index down so 0.25 d does not drain the 1000 m3 cell in one step: this test
    // is about holding a rate, not about a rate that the limit legitimately cannot sustain.
    let well_index = WELL_INDEX * 1e-3;
    let reference = well_source_at_bhp(
        &spec,
        &relperm(),
        &CompositionalWell::single("P1", 0, well_index, WellControl::Bhp { target_bar: 180.0 }),
        &one(cell(220.0, &[0.2, 0.5])),
        180.0,
    )
    .unwrap();
    let target = reference.total_moles_per_day();
    let well = CompositionalWell::single(
        "P1",
        0,
        well_index,
        WellControl::MolarRate {
            target_mol_per_day: target,
            bhp_limit_bar: 50.0,
        },
    );

    let mut run = CompositionalRun::new(state);
    let sources = vec![vec![0.0; 3]];
    for step in 0..3 {
        let report = run.step(
            &spec,
            &layout,
            &rock,
            &relperm(),
            &[],
            std::slice::from_ref(&well),
            &sources,
            0.25,
            TimestepOptions::default(),
        );
        assert!(report.succeeded(), "step {step}: {report:?}");
        let newton = &report.attempts.last().unwrap().newton;
        let achieved: f64 = newton.accepted_well_rates[0].iter().sum();
        assert!(
            rel(achieved, target) < 1e-7,
            "step {step}: accepted rate {achieved} against target {target}"
        );
        assert!(
            newton.accepted_well_bhp[0] > 50.0,
            "step {step}: BHP {} hit the limit, so the target was not the operative control",
            newton.accepted_well_bhp[0]
        );
    }
    assert!(run.state().cell(0).pressure_bar < 220.0);
    assert_eq!(run.well_bhp_bar().len(), 1);
}

/// The switching margin is 5% of the target at every scale, for both directions (#208). Until
/// #208 it was floored at one rate unit, so the −0.001 target below stayed on a limit delivering
/// −0.034 (the issue's replay).
#[test]
fn comp_well_rate_limit_margin_is_five_percent_of_any_target() {
    for target in [-1e3, -1.0, -1e-3, -1e-6, 1e-6, 1e-3, 1.0, 1e3] {
        assert!(
            rate_limit_binds(1.03 * target, target),
            "{target}: a limit 3% beyond the target is inside the band"
        );
        assert!(
            !rate_limit_binds(1.10 * target, target),
            "{target}: a limit 10% beyond the target is outside the band"
        );
        assert!(
            rate_limit_binds(0.5 * target, target),
            "{target}: a limit short of the target binds"
        );
    }
    assert!(!rate_limit_binds(-0.034_060_345_660_107_114, -1e-3));
}

/// The well model refuses a zero or non-finite rate target itself, so a well built without the
/// configuration boundary cannot reach the BHP bracket with no direction.
#[test]
fn comp_well_a_zero_rate_target_is_refused_by_the_well_model() {
    let spec = spec_with_surface();
    let c = one(cell(200.0, &[0.2, 0.5]));
    for control in [
        WellControl::MolarRate {
            target_mol_per_day: 0.0,
            bhp_limit_bar: 150.0,
        },
        WellControl::MolarRate {
            target_mol_per_day: f64::NAN,
            bhp_limit_bar: 150.0,
        },
        WellControl::SurfaceRate {
            target_m3_per_day: -0.0,
            phase: SurfacePhase::Liquid,
            bhp_limit_bar: 150.0,
        },
    ] {
        let well = CompositionalWell::single("P1", 0, WELL_INDEX, control.clone());
        let refused = |result: Result<WellResult, WellError>| {
            assert!(
                matches!(result, Err(WellError::InvalidRateTarget { ref well, .. }) if well == "P1"),
                "{control:?}: {result:?}"
            );
        };
        refused(evaluate_well_control(&spec, &relperm(), &well, &c, 180.0).map(|e| e.result));
        refused(well_source(&spec, &relperm(), &well, &c));
    }
}

/// Hysteresis on a target below one mol/day, through the control evaluation: the same 3% and 10%
/// cases as the test below, on a well index scaled so the limit delivers half a mol/day.
#[test]
fn comp_well_small_rate_limit_switches_with_hysteresis() {
    let spec = pinned::ternary().unwrap();
    let c = one(cell(200.0, &[0.2, 0.5]));
    let full = well_source_at_bhp(&spec, &relperm(), &producer(150.0), &c, 150.0).unwrap();
    let well_index = WELL_INDEX * 0.5 / full.total_moles_per_day().abs();
    let small = |target_mol_per_day: f64| {
        CompositionalWell::single(
            "P1",
            0,
            well_index,
            WellControl::MolarRate {
                target_mol_per_day,
                bhp_limit_bar: 150.0,
            },
        )
    };
    let capacity = well_source_at_bhp(&spec, &relperm(), &small(-1.0), &c, 150.0)
        .unwrap()
        .total_moles_per_day();
    assert!((capacity + 0.5).abs() < 1e-9, "capacity {capacity}");

    let inside =
        evaluate_well_control(&spec, &relperm(), &small(capacity / 1.03), &c, 180.0).unwrap();
    assert!(inside.result.on_bhp_limit);
    assert!(inside.constraint.is_none());

    let outside =
        evaluate_well_control(&spec, &relperm(), &small(capacity / 1.10), &c, 180.0).unwrap();
    assert!(!outside.result.on_bhp_limit);
    assert!(outside.constraint.is_some());
}

/// Control selection uses the black-oil rule: a target within 5% of what the limit can deliver is
/// BHP-limited, and only outside that band does the rate equation take over. Without the margin a
/// well sitting exactly at capacity flips control mode every Newton iterate.
#[test]
fn comp_well_rate_limit_switches_with_hysteresis() {
    let spec = pinned::ternary().unwrap();
    let c = one(cell(200.0, &[0.2, 0.5]));
    let at_limit = well_source_at_bhp(&spec, &relperm(), &producer(150.0), &c, 150.0).unwrap();
    let capacity = at_limit.total_moles_per_day();
    assert!(capacity < 0.0);

    // 3% short of capacity: inside the 5% band, so the limit still controls.
    let inside = CompositionalWell::single(
        "P1",
        0,
        WELL_INDEX,
        WellControl::MolarRate {
            target_mol_per_day: capacity / 1.03,
            bhp_limit_bar: 150.0,
        },
    );
    let evaluation = evaluate_well_control(&spec, &relperm(), &inside, &c, 180.0).unwrap();
    assert!(evaluation.result.on_bhp_limit);
    assert_eq!(evaluation.result.bhp_bar, 150.0);
    assert!(evaluation.constraint.is_none());

    // 10% short: outside the band, so the rate equation is active again.
    let outside = CompositionalWell::single(
        "P1",
        0,
        WELL_INDEX,
        WellControl::MolarRate {
            target_mol_per_day: capacity / 1.10,
            bhp_limit_bar: 150.0,
        },
    );
    let evaluation = evaluate_well_control(&spec, &relperm(), &outside, &c, 180.0).unwrap();
    assert!(!evaluation.result.on_bhp_limit);
    assert!(evaluation.constraint.is_some());
}

/// The cost claim, as an assertion: an active rate control evaluates two well sources per
/// assembly — one at the limit to choose the control, one at the Newton BHP — not the ~41 of the
/// old bisection. A BHP-controlled well evaluates one.
#[test]
fn comp_well_rate_control_uses_two_source_evaluations_not_a_bisection() {
    let spec = pinned::ternary().unwrap();
    let layout = CompositionalLayout::new(3, 1, 1, 1).unwrap();
    let state = CompositionalState::new(&layout, vec![cell(220.0, &[0.2, 0.5])]).unwrap();
    let rock = RockView {
        pore_volume_ref_m3: &[1000.0],
        reference_pressure_bar: 200.0,
        compressibility_per_bar: 4.0e-5,
    };
    let previous = vec![
        super::accumulation::cell_inventory(&spec, &rock, 0, state.cell(0))
            .unwrap()
            .0
            .component_moles,
    ];
    let sources = vec![vec![0.0; 3]];

    let rate_well = CompositionalWell::single(
        "P1",
        0,
        WELL_INDEX,
        WellControl::MolarRate {
            target_mol_per_day: -1.0e3,
            bhp_limit_bar: 50.0,
        },
    );
    let _ = take_well_source_evaluations();
    let result = assemble(
        &spec,
        &layout,
        &rock,
        &relperm(),
        &state,
        &[],
        std::slice::from_ref(&rate_well),
        &previous,
        &sources,
        1.0,
    )
    .unwrap();
    assert_eq!(result.well_eliminations.len(), 1);
    assert_eq!(
        take_well_source_evaluations(),
        2,
        "rate control must cost one limit check and one rate evaluation per assembly"
    );

    let bhp_well = producer(180.0);
    let _ = assemble(
        &spec,
        &layout,
        &rock,
        &relperm(),
        &state,
        &[],
        std::slice::from_ref(&bhp_well),
        &previous,
        &sources,
        1.0,
    )
    .unwrap();
    assert_eq!(
        take_well_source_evaluations(),
        1,
        "a BHP-controlled well must evaluate once per assembly"
    );
}

/// The local Schur elimination is algebra, not an approximation: its reduced correction and
/// recovered BHP update equal the dense solution of the full cell-plus-well system.
#[test]
fn comp_well_rate_schur_correction_equals_the_full_dense_solve() {
    let spec = pinned::ternary().unwrap();
    let layout = CompositionalLayout::new(3, 1, 1, 1).unwrap();
    let state = CompositionalState::new(&layout, vec![cell(220.0, &[0.2, 0.5])]).unwrap();
    let rock = RockView {
        pore_volume_ref_m3: &[1000.0],
        reference_pressure_bar: 200.0,
        compressibility_per_bar: 4.0e-5,
    };
    let previous = vec![
        super::accumulation::cell_inventory(&spec, &rock, 0, state.cell(0))
            .unwrap()
            .0
            .component_moles,
    ];
    let well = CompositionalWell::single(
        "P1",
        0,
        WELL_INDEX * 1e-3,
        WellControl::MolarRate {
            target_mol_per_day: -1.0e3,
            bhp_limit_bar: 50.0,
        },
    );
    let assembled = assemble_with_well_bhp(
        &spec,
        &layout,
        &rock,
        &relperm(),
        &state,
        &[],
        std::slice::from_ref(&well),
        &previous,
        &[vec![0.0; 3]],
        1.0,
        &[180.0],
        None,
    )
    .unwrap();
    let elimination = &assembled.well_eliminations[0];
    let n = 3;

    let mut full = vec![vec![0.0; n + 1]; n + 1];
    for row in 0..n {
        for column in 0..n {
            full[row][column] = assembled.jacobian.get(row, column);
        }
        full[row][n] = elimination.cell_bhp_column[row];
    }
    for column in 0..n {
        full[n][column] = elimination.cell_jacobian[0].1[column];
    }
    full[n][n] = elimination.bhp_derivative;
    let mut full_rhs: Vec<f64> = assembled.residual.iter().map(|r| -r).collect();
    full_rhs.push(-elimination.residual);
    let mut full_correction = full_rhs.clone();
    solve_dense(&mut full, &mut full_correction);

    let (reduced, residual) = assembled.reduce_well_unknowns().unwrap();
    let reduced_rhs: Vec<f64> = residual.iter().map(|r| -r).collect();
    let mut reduced_correction = reduced_rhs.clone();
    solve_dense(&mut reduced.to_dense(), &mut reduced_correction);
    let bhp_correction = assembled.recover_well_updates(&reduced_correction).unwrap()[0];

    for i in 0..n {
        assert!(
            (full_correction[i] - reduced_correction[i]).abs() < 1e-10,
            "cell correction {i}: full {} vs reduced {}",
            full_correction[i],
            reduced_correction[i]
        );
    }
    assert!(
        (full_correction[n] - bhp_correction).abs() < 1e-10,
        "BHP correction: full {} vs recovered {bhp_correction}",
        full_correction[n]
    );
}

/// #157: the Schur elimination of a **multi-completion** rate well is still exact algebra.
///
/// `J_cw J_ww^-1 J_wc` is an outer product over every pair of the well's completion cells, so it
/// fills the cross blocks between them, not only each cell's diagonal block. Dropping the cross
/// blocks leaves Newton with an inexact Jacobian: SPE3's two-completion wells converged linearly
/// (contraction ~0.2-0.4 per iteration) until this was fixed. The completions here are cells 0
/// and 2 of a three-cell column, which share no face, so the Jacobian pattern must also carry the
/// coupling a well adds.
#[test]
fn comp_well_multi_completion_rate_schur_correction_equals_the_full_dense_solve() {
    let spec = pinned::ternary().unwrap();
    let cells = 3;
    let layout = CompositionalLayout::new(3, cells, 0, 0).unwrap();
    let state = CompositionalState::new(
        &layout,
        vec![
            cell(220.0, &[0.2, 0.5]),
            cell(215.0, &[0.25, 0.45]),
            cell(210.0, &[0.3, 0.4]),
        ],
    )
    .unwrap();
    let pore_volumes = vec![1000.0; cells];
    let rock = RockView {
        pore_volume_ref_m3: &pore_volumes,
        reference_pressure_bar: 200.0,
        compressibility_per_bar: 4.0e-5,
    };
    let faces: Vec<Face> = (0..cells - 1)
        .map(|i| Face {
            cell_i: i,
            cell_j: i + 1,
            geom_t: 8.526_988_8e-3 * 100.0 * (100.0 * 10.0) / 100.0,
            gravity: Gravity::OFF,
        })
        .collect();
    let previous: Vec<Vec<f64>> = (0..cells)
        .map(|c| {
            super::accumulation::cell_inventory(&spec, &rock, c, state.cell(c))
                .unwrap()
                .0
                .component_moles
        })
        .collect();
    let well = CompositionalWell {
        id: "P1".to_string(),
        completions: vec![
            Completion {
                cell: 0,
                well_index: WELL_INDEX * 1e-3,
                head_offset_bar: 0.0,
            },
            Completion {
                cell: 2,
                well_index: WELL_INDEX * 2e-3,
                head_offset_bar: 0.5,
            },
        ],
        control: WellControl::MolarRate {
            target_mol_per_day: -1.0e3,
            bhp_limit_bar: 50.0,
        },
        injection: None,
    };
    let assembled = assemble_with_well_bhp(
        &spec,
        &layout,
        &rock,
        &relperm(),
        &state,
        &faces,
        std::slice::from_ref(&well),
        &previous,
        &vec![vec![0.0; 3]; cells],
        1.0,
        &[180.0],
        None,
    )
    .unwrap();
    let elimination = &assembled.well_eliminations[0];
    let n = 3;
    let size = cells * n;

    // The bordered system, dense: cell rows and columns, then the BHP.
    let mut full = vec![vec![0.0; size + 1]; size + 1];
    for (row, line) in full.iter_mut().enumerate().take(size) {
        for (column, value) in line.iter_mut().enumerate().take(size) {
            *value = assembled.jacobian.get(row, column);
        }
        line[size] = elimination.cell_bhp_column[row];
    }
    assert_eq!(elimination.cell_jacobian.len(), 2);
    for (c, row) in &elimination.cell_jacobian {
        for v in 0..n {
            full[size][c * n + v] = row[v];
        }
    }
    full[size][size] = elimination.bhp_derivative;
    let mut full_correction: Vec<f64> = assembled.residual.iter().map(|r| -r).collect();
    full_correction.push(-elimination.residual);
    solve_dense(&mut full, &mut full_correction);

    let (reduced, residual) = assembled.reduce_well_unknowns().unwrap();
    let mut reduced_correction: Vec<f64> = residual.iter().map(|r| -r).collect();
    solve_dense(&mut reduced.to_dense(), &mut reduced_correction);
    let bhp_correction = assembled.recover_well_updates(&reduced_correction).unwrap()[0];

    for i in 0..size {
        let scale = full_correction[i].abs().max(1e-12);
        assert!(
            (full_correction[i] - reduced_correction[i]).abs() < 1e-9 * scale.max(1.0),
            "cell correction {i}: full {} vs reduced {}",
            full_correction[i],
            reduced_correction[i]
        );
    }
    assert!(
        (full_correction[size] - bhp_correction).abs()
            < 1e-9 * full_correction[size].abs().max(1.0),
        "BHP correction: full {} vs recovered {bhp_correction}",
        full_correction[size]
    );
}

/// #162 review: only a rate control adds completion-pair blocks to the Jacobian pattern. A
/// BHP-controlled or shut-in multi-completion well contributes no elimination, so its case keeps
/// the face graph's pattern exactly; a rate-controlled one gains the blocks between completions
/// that share no face.
#[test]
fn comp_well_completion_pair_blocks_are_added_only_for_rate_controls() {
    let spec = pinned::ternary().unwrap();
    let cells = 3;
    let layout = CompositionalLayout::new(3, cells, 0, 0).unwrap();
    let state = CompositionalState::new(
        &layout,
        (0..cells).map(|_| cell(220.0, &[0.2, 0.5])).collect(),
    )
    .unwrap();
    let pore_volumes = vec![1000.0; cells];
    let rock = RockView {
        pore_volume_ref_m3: &pore_volumes,
        reference_pressure_bar: 200.0,
        compressibility_per_bar: 4.0e-5,
    };
    let faces: Vec<Face> = (0..cells - 1)
        .map(|i| Face {
            cell_i: i,
            cell_j: i + 1,
            geom_t: 8.526_988_8e-3 * 100.0 * (100.0 * 10.0) / 100.0,
            gravity: Gravity::OFF,
        })
        .collect();
    let previous: Vec<Vec<f64>> = (0..cells)
        .map(|c| {
            super::accumulation::cell_inventory(&spec, &rock, c, state.cell(c))
                .unwrap()
                .0
                .component_moles
        })
        .collect();
    let blocks = |control: WellControl| {
        let well = CompositionalWell {
            id: "P1".to_string(),
            completions: [0, 2]
                .iter()
                .map(|&cell| Completion {
                    cell,
                    well_index: WELL_INDEX * 1e-3,
                    head_offset_bar: 0.0,
                })
                .collect(),
            control,
            injection: None,
        };
        assemble_with_well_bhp(
            &spec,
            &layout,
            &rock,
            &relperm(),
            &state,
            &faces,
            std::slice::from_ref(&well),
            &previous,
            &vec![vec![0.0; 3]; cells],
            1.0,
            &[180.0],
            None,
        )
        .unwrap()
        .jacobian
        .stored_blocks()
    };
    // Three diagonal blocks and two per face.
    let face_graph = 3 + 2 * faces.len();
    assert_eq!(blocks(WellControl::Bhp { target_bar: 180.0 }), face_graph);
    assert_eq!(blocks(WellControl::ShutIn), face_graph);
    assert_eq!(
        blocks(WellControl::MolarRate {
            target_mol_per_day: -1.0e3,
            bhp_limit_bar: 50.0,
        }),
        face_graph + 2
    );
}

/// #275: the solved start meets the target of every kind of rate well at frozen cells, inside its
/// limit. It leaves alone a well that has no rate equation to solve.
#[test]
fn comp_well_the_solved_start_meets_the_rate_target() {
    use super::accumulation::evaluate_cell;
    use super::wells::{initial_bhp_guesses, solved_bhp_guesses};
    let spec = spec_with_surface();
    let cells = vec![cell(150.0, &[0.2, 0.5]), cell(152.0, &[0.2, 0.5])];
    let evaluations: Vec<_> = cells
        .iter()
        .enumerate()
        .map(|(index, c)| evaluate_cell(&spec, index, c).unwrap())
        .collect();
    let rate_well = |control, injection: Option<Vec<f64>>| {
        let mut well = CompositionalWell::single("W", 0, WELL_INDEX, control);
        well.completions.push(Completion {
            cell: 1,
            well_index: WELL_INDEX,
            head_offset_bar: 1.0,
        });
        well.injection = injection.map(InjectedFluid::Hydrocarbon);
        well
    };
    let molar = |target_mol_per_day, bhp_limit_bar| WellControl::MolarRate {
        target_mol_per_day,
        bhp_limit_bar,
    };
    let surface = |target_m3_per_day, bhp_limit_bar| WellControl::SurfaceRate {
        target_m3_per_day,
        phase: SurfacePhase::Vapour,
        bhp_limit_bar,
    };
    let gas = || Some(vec![0.1, 0.9, 0.0]);
    let solve = |well: &CompositionalWell| {
        let wells = std::slice::from_ref(well);
        let guess = initial_bhp_guesses(wells, &cells)[0];
        let solved = solved_bhp_guesses(&spec, &relperm(), wells, &cells, &evaluations, 1e-8)[0];
        (guess, solved)
    };

    for (name, well) in [
        ("molar producer", rate_well(molar(-1e8, 20.0), None)),
        ("surface producer", rate_well(surface(-1e6, 20.0), None)),
        ("molar injector", rate_well(molar(1e8, 400.0), gas())),
        ("surface injector", rate_well(surface(1e6, 400.0), gas())),
    ] {
        let (guess, solved) = solve(&well);
        let at = |bhp| {
            super::wells::evaluate_well_control(&spec, &relperm(), &well, &evaluations, bhp)
                .unwrap()
                .constraint
                .unwrap_or_else(|| panic!("{name}: the target is beyond the limit"))
        };
        assert!(at(guess).residual.abs() > 0.1 * at(guess).scale, "{name}");
        let met = at(solved);
        assert!(met.residual.abs() <= 1e-8 * met.scale, "{name}: {met:?}");
    }

    for (name, well) in [
        ("on its limit", rate_well(molar(-1e12, 20.0), None)),
        ("BHP control", producer(120.0)),
    ] {
        let (guess, solved) = solve(&well);
        assert_eq!(guess, solved, "{name}");
    }
}
