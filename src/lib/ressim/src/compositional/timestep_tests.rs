//! C10 timestep-lifecycle contract tests (`comp_rollback_*`).

use super::accumulation::{cell_inventory, flash_cell};
use super::assembly::{AssemblyError, Face};
use super::flux::{FluxError, Gravity};
use super::layout::CompositionalLayout;
use super::newton::{NewtonError, NewtonOptions, WellBhpStart};
use super::relperm::RelativePermeabilityModel;
use super::state::{CompositionalCellState, CompositionalState, RockView};
use super::timestep::{CompositionalRun, FailureKind, TimestepOptions, classify};
use super::wells::{CompositionalWell, WellControl, WellError};
use crate::fluid::derivatives::DerivativeError;
use crate::fluid::flash::{
    FlashCounts, FlashError, FlashState, PhaseState, count_flashes_for_test,
    with_equilibrium_tolerance_for_test, with_forced_states_for_test,
};
use crate::fluid::pinned;
use crate::fluid::specification::FluidSpecification;
use crate::fluid::transport::TransportError;
use crate::fluid::units::bar_to_pa;

fn relperm() -> RelativePermeabilityModel {
    RelativePermeabilityModel::Linear
}
const GEOM_T: f64 = 8.526_988_8e-3 * 100.0 * (100.0 * 10.0) / 100.0;
/// Peaceman geometry without mobility: 100 mD, 10 m of pay, 200 m spacing, 0.1 m radius.
const WELL_INDEX: f64 = 8.526_988_8e-3 * 2.0 * std::f64::consts::PI * 100.0 * 10.0 / 5.3;
const PORE_VOLUMES: [f64; 3] = [1000.0, 1000.0, 1000.0];

fn rock() -> RockView<'static> {
    RockView {
        pore_volume_ref_m3: &PORE_VOLUMES,
        reference_pressure_bar: 200.0,
        compressibility_per_bar: 4.0e-5,
    }
}

fn setup(
    cells: usize,
    p: f64,
) -> (
    FluidSpecification,
    CompositionalLayout,
    Vec<Face>,
    CompositionalRun,
) {
    let spec = pinned::ternary().unwrap();
    let layout = CompositionalLayout::new(3, cells, 0, 0).unwrap();
    let state = CompositionalState::new(
        &layout,
        (0..cells)
            .map(|_| CompositionalCellState::new(p, vec![0.2, 0.5]).unwrap())
            .collect(),
    )
    .unwrap();
    let faces = (0..cells.saturating_sub(1))
        .map(|i| Face {
            cell_i: i,
            cell_j: i + 1,
            geom_t: GEOM_T,
            gravity: Gravity::OFF,
        })
        .collect();
    (spec, layout, faces, CompositionalRun::new(state))
}

fn zero_sources(cells: usize) -> Vec<Vec<f64>> {
    vec![vec![0.0; 3]; cells]
}

/// A successful step advances the clock, the state and the cumulative totals together.
#[test]
fn comp_rollback_a_successful_step_advances_everything_together() {
    let (spec, layout, faces, mut run) = setup(2, 200.0);
    let rock = rock();
    let previous = run.accepted_inventory(&spec, &rock).unwrap();
    let total: f64 = previous[0].iter().sum();

    let mut sources = zero_sources(2);
    sources[0] = vec![-total * 1e-3, -total * 1e-3, -total * 1e-3];

    let before_version = run.state().version();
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
    assert_eq!(report.accepted_dt_days, Some(1.0));
    assert_eq!(report.retries(), 0);
    assert_eq!(run.time_days(), 1.0);
    assert!(run.state().version() > before_version);

    for i in 0..3 {
        let expected = 1.0 * sources.iter().map(|s| s[i]).sum::<f64>();
        assert!((run.cumulative_source_moles()[i] - expected).abs() < 1e-9 * expected.abs());
    }
}

/// A rejected step changes nothing: not the state, not the clock, not the cumulative totals. A
/// rollback that is structural rather than careful.
#[test]
fn comp_rollback_a_rejected_step_changes_nothing() {
    let (spec, layout, faces, mut run) = setup(2, 200.0);
    let rock = rock();
    let previous = run.accepted_inventory(&spec, &rock).unwrap();
    let total: f64 = previous[0].iter().sum();

    // Far more production than the cell contains, at every timestep the ladder will try.
    let mut sources = zero_sources(2);
    sources[0] = vec![-total * 1e6, 0.0, 0.0];

    let state_before = run.state().clone();
    let time_before = run.time_days();
    let cumulative_before = run.cumulative_source_moles().to_vec();
    let wells_before = run.cumulative_well_moles().to_vec();

    let options = TimestepOptions {
        max_attempts: 3,
        newton: NewtonOptions {
            tolerance: 1e-8,
            max_iterations: 4,
            ..Default::default()
        },
        ..TimestepOptions::default()
    };
    let report = run.step(
        &spec,
        &layout,
        &rock,
        &relperm(),
        &faces,
        &[],
        &sources,
        1.0,
        options,
    );

    assert!(
        !report.succeeded(),
        "an impossible step must not be accepted"
    );
    assert_eq!(report.accepted_dt_days, None);
    assert_eq!(run.state(), &state_before, "the accepted state moved");
    assert_eq!(run.time_days(), time_before, "the clock moved");
    assert_eq!(
        run.cumulative_source_moles(),
        cumulative_before,
        "cumulatives moved"
    );
    assert_eq!(
        run.cumulative_well_moles(),
        wells_before,
        "the well ledger moved"
    );
}

/// The same rollback property, but with a well present and a ledger that already holds something.
///
/// The well-less case above cannot distinguish "the ledger was not written" from "there was
/// nothing to write": an empty ledger stays empty either way. Here a first step is accepted so the
/// ledger carries a real, non-zero entry, and the rejected step that follows must leave it exactly
/// as it was — not re-accumulated at the failed attempt's rate, and not resized by it.
#[test]
fn comp_rollback_a_rejected_step_leaves_a_non_empty_well_ledger_alone() {
    let (spec, layout, faces, mut run) = setup(2, 200.0);
    let rock = rock();
    let previous = run.accepted_inventory(&spec, &rock).unwrap();
    let total: f64 = previous[0].iter().sum();

    // A producer small enough that the first step is comfortably accepted.
    let well = CompositionalWell::single(
        "P1",
        0,
        WELL_INDEX * 1e-3,
        WellControl::Bhp { target_bar: 150.0 },
    );
    let wells = std::slice::from_ref(&well);

    let report = run.step(
        &spec,
        &layout,
        &rock,
        &relperm(),
        &faces,
        wells,
        &zero_sources(2),
        0.05,
        TimestepOptions::default(),
    );
    assert!(
        report.succeeded(),
        "the seeding step must be accepted: {report:?}"
    );

    let wells_before = run.cumulative_well_moles().to_vec();
    assert_eq!(
        wells_before.len(),
        1,
        "the accepted step must have opened a ledger row"
    );
    let produced: f64 = wells_before[0].iter().sum();
    assert!(
        produced < 0.0,
        "the seeding step must have produced something to hold onto: {wells_before:?}"
    );

    let state_before = run.state().clone();
    let time_before = run.time_days();

    // Now a step no cut in the ladder can take, with the same well still connected.
    let mut sources = zero_sources(2);
    sources[0] = vec![-total * 1e6, 0.0, 0.0];

    let options = TimestepOptions {
        max_attempts: 3,
        newton: NewtonOptions {
            tolerance: 1e-8,
            max_iterations: 4,
            ..Default::default()
        },
        ..TimestepOptions::default()
    };
    let report = run.step(
        &spec,
        &layout,
        &rock,
        &relperm(),
        &faces,
        wells,
        &sources,
        1.0,
        options,
    );

    assert!(
        !report.succeeded(),
        "an impossible step must not be accepted"
    );
    assert_eq!(
        run.cumulative_well_moles(),
        wells_before,
        "the well ledger moved on a rejected step"
    );
    assert_eq!(run.state(), &state_before, "the accepted state moved");
    assert_eq!(run.time_days(), time_before, "the clock moved");
}

/// One cell of the ternary at 100 bar with a molar-rate producer, stepped once by `dt_days`.
/// `target_fraction` is of the cell's moles, per day; the BHP limit is 10 bar.
fn step_rate_producer(
    target_fraction: f64,
    dt_days: f64,
    options: TimestepOptions,
) -> super::timestep::StepReport {
    let spec = pinned::ternary().unwrap();
    let layout = CompositionalLayout::new(3, 1, 0, 0).unwrap();
    let cell = CompositionalCellState::new(100.0, vec![0.0, 0.3]).unwrap();
    let mut run = CompositionalRun::new(CompositionalState::new(&layout, vec![cell]).unwrap());
    let rock = rock();
    let total: f64 = run.accepted_inventory(&spec, &rock).unwrap()[0]
        .iter()
        .sum();
    let control = WellControl::MolarRate {
        target_mol_per_day: -target_fraction * total,
        bhp_limit_bar: 10.0,
    };
    let well = CompositionalWell::single("P", 0, 1.0, control);
    run.step(
        &spec,
        &layout,
        &rock,
        &relperm(),
        &[],
        std::slice::from_ref(&well),
        &zero_sources(1),
        dt_days,
        options,
    )
}

/// #275: a solve that fails from the solved start is tried again at the same `dt` from the
/// control's guess, before the step is cut, and both are in the report.
#[test]
fn comp_rollback_a_failed_solved_start_is_retried_from_the_guess_at_the_same_dt() {
    let report = step_rate_producer(0.1, 1.0, TimestepOptions::default());
    assert_eq!(report.accepted_dt_days, Some(1.0));
    assert_eq!(report.attempts.len(), 2);
    let [first, second] = &report.attempts[..] else {
        unreachable!()
    };
    assert_eq!((first.dt_days, second.dt_days), (1.0, 1.0));
    assert!(first.failure.is_some());
    assert!(second.failure.is_none());
    // Half way from the 10 bar limit to the cell; the solved start is nearer the cell.
    assert_eq!(second.newton.starting_well_bhp, [55.0]);
    assert!(first.newton.starting_well_bhp[0] > 55.0);
}

/// #275: the second start does not use up the ladder. `max_attempts` bounds the timestep sizes, and
/// every size begins again from the solved start. A well whose two starts are the same, here one
/// on its limit, is not tried twice, and neither is one asked to start from the guess.
#[test]
fn comp_rollback_the_second_start_does_not_shorten_the_ladder() {
    let impossible = |well_bhp_start| TimestepOptions {
        max_attempts: 3,
        newton: NewtonOptions {
            max_iterations: 1,
            well_bhp_start,
            ..Default::default()
        },
        ..TimestepOptions::default()
    };
    let sizes = |target_fraction, start| {
        let report = step_rate_producer(target_fraction, 1.0, impossible(start));
        assert!(!report.succeeded());
        assert_eq!(report.failure.as_ref().unwrap().0, FailureKind::Budget);
        let attempts = report.attempts.iter();
        attempts
            .map(|a| (a.dt_days, a.newton.starting_well_bhp[0] == 55.0))
            .collect::<Vec<_>>()
    };
    assert_eq!(
        sizes(0.02, WellBhpStart::SolvedRate),
        [
            (1.0, false),
            (1.0, true),
            (0.5, false),
            (0.5, true),
            (0.25, false),
            (0.25, true)
        ]
    );
    let once = [(1.0, true), (0.5, true), (0.25, true)];
    assert_eq!(sizes(0.02, WellBhpStart::ControlGuess), once);
    // A target beyond what the limit delivers.
    assert_eq!(sizes(1e6, WellBhpStart::SolvedRate), once);
}

/// #275: a step too small for its cells to miss their balance is still taken. The solved start meets
/// the rate row before the first update, so such a step used to be accepted with the cell unchanged
/// while its production was booked (PR #309 review).
#[test]
fn comp_rollback_a_tiny_rate_controlled_step_leaves_the_cell_what_it_books() {
    const STEPS: usize = 200;
    for per_step in [5e-9, 1e-9] {
        let (spec, layout, faces, mut run) = setup(1, 100.0);
        let rock = rock();
        let inventory = |run: &CompositionalRun| -> f64 {
            let moles = run.accepted_inventory(&spec, &rock).unwrap();
            moles[0].iter().sum()
        };
        let start = inventory(&run);
        let control = WellControl::MolarRate {
            target_mol_per_day: -per_step * start,
            bhp_limit_bar: 10.0,
        };
        let well = CompositionalWell::single("P", 0, 1.0, control);
        for _ in 0..STEPS {
            let report = run.step(
                &spec,
                &layout,
                &rock,
                &relperm(),
                &faces,
                std::slice::from_ref(&well),
                &zero_sources(1),
                1.0,
                TimestepOptions::default(),
            );
            assert!(report.succeeded(), "{report:?}");
        }
        let booked = -run.cumulative_well_moles()[0].iter().sum::<f64>() / start;
        let left = (start - inventory(&run)) / start;
        let expected = per_step * STEPS as f64;
        assert!((booked / expected - 1.0).abs() < 1e-6, "booked {booked:e}");
        assert!(
            (left / booked - 1.0).abs() < 1e-3,
            "{left:e} against {booked:e}"
        );
    }
}

/// The retry ladder halves `dt` and records every attempt, so what was tried is inspectable
/// rather than inferred.
#[test]
fn comp_rollback_the_retry_ladder_halves_dt_and_records_every_attempt() {
    let (spec, layout, faces, mut run) = setup(2, 200.0);
    let rock = rock();
    let previous = run.accepted_inventory(&spec, &rock).unwrap();
    let total: f64 = previous[0].iter().sum();
    let mut sources = zero_sources(2);
    sources[0] = vec![-total * 1e6, 0.0, 0.0];

    let options = TimestepOptions {
        cut_factor: 0.5,
        max_attempts: 4,
        newton: NewtonOptions {
            tolerance: 1e-8,
            max_iterations: 3,
            ..Default::default()
        },
        ..TimestepOptions::default()
    };
    let report = run.step(
        &spec,
        &layout,
        &rock,
        &relperm(),
        &faces,
        &[],
        &sources,
        8.0,
        options,
    );

    assert!(!report.succeeded());
    assert_eq!(report.attempts.len(), 4);
    let dts: Vec<f64> = report.attempts.iter().map(|a| a.dt_days).collect();
    assert_eq!(dts, vec![8.0, 4.0, 2.0, 1.0]);
    for attempt in &report.attempts {
        assert!(
            attempt.failure.is_some(),
            "every attempt here should have failed"
        );
    }
    assert_eq!(report.retries(), 3);
}

/// A step too large at first succeeds after a cut, and the accepted `dt` is the one that worked —
/// not the one that was asked for.
#[test]
fn comp_rollback_a_cut_step_succeeds_and_reports_the_dt_that_worked() {
    let (spec, layout, faces, mut run) = setup(1, 200.0);
    let rock = rock();
    let previous = run.accepted_inventory(&spec, &rock).unwrap();
    let total: f64 = previous[0].iter().sum();

    // Sized so one day is too much and a fraction of a day is not.
    let sources = vec![vec![-total * 0.4, -total * 0.4, -total * 0.4]];

    let options = TimestepOptions {
        max_attempts: 8,
        newton: NewtonOptions {
            tolerance: 1e-8,
            max_iterations: 8,
            ..Default::default()
        },
        ..TimestepOptions::default()
    };
    let report = run.step(
        &spec,
        &layout,
        &rock,
        &relperm(),
        &faces,
        &[],
        &sources,
        1.0,
        options,
    );

    if report.succeeded() {
        let dt = report.accepted_dt_days.unwrap();
        assert_eq!(run.time_days(), dt);
        assert!(dt <= 1.0);
        // The clock advanced by exactly the accepted dt, not by the requested one.
        if report.retries() > 0 {
            assert!(dt < 1.0, "a retried step should have accepted a smaller dt");
        }
    } else {
        // Acceptable too, as long as it is classified and nothing moved.
        assert_eq!(run.time_days(), 0.0);
        assert!(report.failure.is_some());
    }
}

/// Failures are classified. "The step failed" is not actionable; a flash failure, a singular
/// Jacobian and a nonlinear stall have entirely different responses.
#[test]
fn comp_rollback_failures_are_classified() {
    let (spec, layout, faces, mut run) = setup(2, 200.0);
    let rock = rock();
    let previous = run.accepted_inventory(&spec, &rock).unwrap();
    let total: f64 = previous[0].iter().sum();
    let mut sources = zero_sources(2);
    sources[0] = vec![-total * 1e6, 0.0, 0.0];

    let options = TimestepOptions {
        max_attempts: 2,
        newton: NewtonOptions {
            tolerance: 1e-8,
            max_iterations: 3,
            ..Default::default()
        },
        ..TimestepOptions::default()
    };
    let report = run.step(
        &spec,
        &layout,
        &rock,
        &relperm(),
        &faces,
        &[],
        &sources,
        1.0,
        options,
    );

    let (kind, message) = report
        .failure
        .expect("a failed step must carry a classification");
    assert!(
        matches!(
            kind,
            FailureKind::Flash
                | FailureKind::Linear
                | FailureKind::Nonlinear
                | FailureKind::Admissibility
                | FailureKind::Budget
        ),
        "unclassified failure kind {kind:?}"
    );
    assert!(
        !message.is_empty(),
        "the classification must carry a message"
    );

    // Every attempt's own failure is classified too.
    for attempt in &report.attempts {
        assert!(attempt.failure.is_some());
    }
}

/// The kind picks the explanation the app shows, so a fluid-property failure must not come out as
/// an unphysical state, whether a face or a well hit it.
#[test]
fn comp_rollback_fluid_property_failures_share_one_kind() {
    let viscosity = || TransportError::NonPhysicalViscosity { value: -1.0 };
    let well = |source| {
        classify(&NewtonError::Assembly(AssemblyError::Well {
            well: "P1".to_string(),
            source,
        }))
        .0
    };
    let face = classify(&NewtonError::Assembly(AssemblyError::Flux {
        face: 0,
        source: FluxError::Transport {
            cell: 7,
            source: viscosity(),
        },
    }));
    assert_eq!(face.0, FailureKind::Flash);
    let flash = || FlashError::NotConverged {
        iterations: 1,
        equilibrium_residual: 1.0,
        beta: 0.5,
    };
    let derivative = DerivativeError::SingularEquilibriumJacobian { min_pivot: 0.0 };
    for source in [
        WellError::Transport(viscosity()),
        WellError::StreamDerivative(derivative),
        WellError::InjectionFlash(flash()),
        WellError::SurfaceFlash(flash()),
    ] {
        assert_eq!(well(source.clone()), FailureKind::Flash, "{source:?}");
    }
    // A well-control failure is not one.
    let crossflow = WellError::Crossflow {
        well: "P1".to_string(),
        completion: 0,
        cell: 7,
        potential_bar: -1.0,
    };
    assert_eq!(well(crossflow), FailureKind::Admissibility);
}

/// A budget exhaustion is reported as such, distinct from whatever the last attempt failed on —
/// the caller needs to know the ladder ran out, and also what it ran out against.
#[test]
fn comp_rollback_budget_exhaustion_is_its_own_classification() {
    let (spec, layout, faces, mut run) = setup(1, 200.0);
    let rock = rock();
    let previous = run.accepted_inventory(&spec, &rock).unwrap();
    let total: f64 = previous[0].iter().sum();
    let sources = vec![vec![-total * 1e8, 0.0, 0.0]];

    let options = TimestepOptions {
        max_attempts: 2,
        newton: NewtonOptions {
            tolerance: 1e-8,
            max_iterations: 2,
            ..Default::default()
        },
        ..TimestepOptions::default()
    };
    let report = run.step(
        &spec,
        &layout,
        &rock,
        &relperm(),
        &faces,
        &[],
        &sources,
        1.0,
        options,
    );

    let (kind, message) = report.failure.unwrap();
    assert_eq!(kind, FailureKind::Budget);
    assert!(
        message.contains("last failure was"),
        "the budget message must carry the underlying failure: {message}"
    );
}

/// Several successful steps accumulate correctly: time adds up, and the cumulative source totals
/// are the sum over accepted steps only.
#[test]
fn comp_rollback_accepted_steps_accumulate() {
    let (spec, layout, faces, mut run) = setup(2, 200.0);
    let rock = rock();
    let previous = run.accepted_inventory(&spec, &rock).unwrap();
    let total: f64 = previous[0].iter().sum();
    let mut sources = zero_sources(2);
    sources[0] = vec![-total * 1e-4, -total * 1e-4, -total * 1e-4];

    let mut accepted = 0;
    for _ in 0..4 {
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
        if report.succeeded() {
            accepted += 1;
        }
    }
    assert_eq!(accepted, 4, "these steps are small enough to all succeed");
    assert!((run.time_days() - 4.0).abs() < 1e-12);

    for i in 0..3 {
        let expected = 4.0 * sources.iter().map(|s| s[i]).sum::<f64>();
        assert!(
            (run.cumulative_source_moles()[i] - expected).abs() < 1e-9 * expected.abs(),
            "component {i} cumulative is {}, expected {expected}",
            run.cumulative_source_moles()[i]
        );
    }

    // Production must have lowered the pressure over four steps.
    assert!(run.state().cell(0).pressure_bar < 200.0);
}

/// Depletion over several steps conserves material: what left through the source equals what the
/// cells lost. The closure the plan asks for, measured across accepted steps rather than within
/// one.
#[test]
fn comp_rollback_multi_step_depletion_closes_the_inventory() {
    let (spec, layout, faces, mut run) = setup(3, 220.0);
    let rock = rock();

    let initial = run.accepted_inventory(&spec, &rock).unwrap();
    let initial_total: Vec<f64> = (0..3)
        .map(|i| initial.iter().map(|cell| cell[i]).sum::<f64>())
        .collect();

    let cell_total: f64 = initial[2].iter().sum();
    let mut sources = zero_sources(3);
    sources[2] = vec![-cell_total * 5e-4, -cell_total * 5e-4, -cell_total * 5e-4];

    for _ in 0..5 {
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
    }

    let final_inventory = run.accepted_inventory(&spec, &rock).unwrap();
    for i in 0..3 {
        let final_total: f64 = final_inventory.iter().map(|cell| cell[i]).sum();
        let lost = initial_total[i] - final_total;
        let produced = -run.cumulative_source_moles()[i];
        assert!(
            (lost - produced).abs() / produced.abs().max(1.0) < 1e-6,
            "component {i}: the grid lost {lost} moles but {produced} were produced"
        );
    }
}

/// The accepted state keeps the flashes of the solve that accepted it (#263). They are what a new
/// flash of that state gives, bit for bit; a rejected step leaves them alone; and reading them does
/// not flash again.
#[test]
fn comp_rollback_accepted_flashes_belong_to_the_accepted_state() {
    let (spec, layout, faces, mut run) = setup(2, 200.0);
    let rock = rock();
    let fresh = |run: &CompositionalRun| -> Vec<FlashState> {
        (0..2)
            .map(|c| flash_cell(&spec, c, run.state().cell(c)).unwrap())
            .collect()
    };
    let kept = |run: &CompositionalRun| -> Vec<FlashState> {
        (0..2)
            .map(|c| run.accepted_flash(&spec, c).unwrap().into_owned())
            .collect()
    };
    let before = kept(&run);
    assert_eq!(before, fresh(&run));

    let previous = run.accepted_inventory(&spec, &rock).unwrap();
    let total: f64 = previous[0].iter().sum();
    let step = |run: &mut CompositionalRun, fraction: f64, options| {
        let mut sources = zero_sources(2);
        sources[0] = vec![-total * fraction; 3];
        run.step(
            &spec,
            &layout,
            &rock,
            &relperm(),
            &faces,
            &[],
            &sources,
            1.0,
            options,
        )
    };

    assert!(step(&mut run, 1e-3, TimestepOptions::default()).succeeded());
    let after = kept(&run);
    assert_eq!(after, fresh(&run));
    assert_ne!(
        after, before,
        "the step moved nothing, so this proves nothing"
    );

    let one_attempt = TimestepOptions {
        max_attempts: 1,
        ..TimestepOptions::default()
    };
    // More of every component than the grid holds.
    assert!(!step(&mut run, 10.0, one_attempt).succeeded());
    assert_eq!(kept(&run), after);

    let (inventory, counts) =
        count_flashes_for_test(|| run.accepted_inventory(&spec, &rock).unwrap());
    assert_eq!(counts, FlashCounts::default());
    let expected: Vec<Vec<f64>> = (0..2)
        .map(|c| {
            cell_inventory(&spec, &rock, c, run.state().cell(c))
                .unwrap()
                .0
                .component_moles
        })
        .collect();
    assert_eq!(inventory, expected);
}

/// No attempt evaluates the accepted state's cells again (#284): not after an accepted step, not on
/// a retry, and not after a step that failed. A new run evaluates them once, for its previous
/// inventory and its first assembly together.
#[test]
fn comp_rollback_no_attempt_evaluates_the_accepted_state_again() {
    const CELLS: usize = 2;
    let (spec, layout, faces, mut run) = setup(CELLS, 200.0);
    let rock = rock();
    let previous = run.accepted_inventory(&spec, &rock).unwrap();
    let total: f64 = previous[0].iter().sum();
    let cutting = |max_attempts| TimestepOptions {
        max_attempts,
        newton: NewtonOptions {
            max_iterations: 8,
            ..NewtonOptions::default()
        },
        ..TimestepOptions::default()
    };
    // Every cell flash of a step, and the ones its assemblies need when none repeats the first.
    let step = |run: &mut CompositionalRun, fraction: f64, options| {
        let sources = vec![vec![-total * fraction; 3]; CELLS];
        let (report, counts) = count_flashes_for_test(|| {
            run.step(
                &spec,
                &layout,
                &rock,
                &relperm(),
                &faces,
                &[],
                &sources,
                1.0,
                options,
            )
        });
        let later_assemblies: usize = report
            .attempts
            .iter()
            .map(|attempt| attempt.newton.iterations - 1)
            .sum();
        (report, counts.cell, CELLS * later_assemblies)
    };

    // Accepted at its first assembly: nothing to solve, but the evaluations are handed on.
    let (report, flashes, later) = step(&mut run, 0.0, TimestepOptions::default());
    assert!(report.succeeded());
    assert_eq!((flashes, later), (CELLS, 0));
    let (report, flashes, later) = step(&mut run, 0.0, TimestepOptions::default());
    assert!(report.succeeded());
    assert_eq!((flashes, later), (0, 0));

    let (report, flashes, later) = step(&mut run, 1e-3, TimestepOptions::default());
    assert!(report.succeeded());
    assert!(later > 0);
    assert_eq!(flashes, later);

    // Fails outright, then the same step cut until it succeeds.
    let (report, flashes, later) = step(&mut run, 0.4, cutting(1));
    assert!(!report.succeeded());
    assert_eq!(flashes, later);
    let (report, flashes, later) = step(&mut run, 0.4, cutting(8));
    assert!(report.succeeded() && report.retries() > 0, "{report:?}");
    assert_eq!(flashes, later);
}

/// A run whose starting state flashes but cannot be differentiated fails in its attempts, not
/// before them, and a state that does not flash fails before any attempt. Evaluating the starting
/// state up front (#284) keeps both.
#[test]
fn comp_rollback_a_starting_state_that_cannot_be_evaluated_keeps_its_failure() {
    let (spec, layout, faces, run) = setup(2, 150.0);
    let state = run.state().clone();
    let rock = rock();
    let options = TimestepOptions {
        max_attempts: 3,
        ..TimestepOptions::default()
    };
    let step = || {
        CompositionalRun::new(state.clone()).step(
            &spec,
            &layout,
            &rock,
            &relperm(),
            &faces,
            &[],
            &zero_sources(2),
            1.0,
            options,
        )
    };

    // A split that is not at equilibrium: it has an inventory, but no derivatives.
    let cell = state.cell(0);
    let mut unconverged = flash_cell(&spec, 0, cell).unwrap();
    assert_eq!(unconverged.phase_state, PhaseState::TwoPhase);
    unconverged.beta *= 0.9;
    let forced = [(
        bar_to_pa(cell.pressure_bar),
        spec.reservoir_temperature_k(),
        cell.overall_composition(),
        unconverged,
    )];
    let report = with_forced_states_for_test(&forced, step);
    assert_eq!(report.attempts.len(), 3);
    for attempt in &report.attempts {
        assert_eq!(attempt.newton.iterations, 1);
        let (kind, message) = attempt.failure.as_ref().unwrap();
        assert_eq!(*kind, FailureKind::Flash);
        assert!(message.contains("derivatives failed"), "{message}");
    }
    assert_eq!(report.failure.unwrap().0, FailureKind::Budget);

    // No flash meets a negative equilibrium tolerance.
    let report = with_equilibrium_tolerance_for_test(-1.0, step);
    assert!(report.attempts.is_empty());
    let (kind, message) = report.failure.unwrap();
    assert_eq!(kind, FailureKind::Flash);
    assert!(
        message.starts_with("previous inventory: flash failed"),
        "{message}"
    );
}

/// Restart: a checkpoint taken mid-run restores the exact state, and stepping from the restored
/// state gives the same result as stepping from the original.
#[test]
fn comp_rollback_a_checkpoint_restores_a_steppable_state() {
    let (spec, layout, faces, mut run) = setup(2, 200.0);
    let rock = rock();
    let previous = run.accepted_inventory(&spec, &rock).unwrap();
    let total: f64 = previous[0].iter().sum();
    let mut sources = zero_sources(2);
    sources[0] = vec![-total * 1e-4, -total * 1e-4, -total * 1e-4];

    assert!(
        run.step(
            &spec,
            &layout,
            &rock,
            &relperm(),
            &faces,
            &[],
            &sources,
            1.0,
            TimestepOptions::default()
        )
        .succeeded()
    );

    let checkpoint = run.state().checkpoint();
    let restored = CompositionalState::from_checkpoint(&layout, checkpoint).unwrap();
    assert_eq!(&restored, run.state());

    // Step both and compare. The checkpoint does not carry the accepted state's evaluations, so the
    // restored run makes them again, once (#284).
    let mut restored_run = CompositionalRun::new(restored);
    let step = |run: &mut CompositionalRun| {
        count_flashes_for_test(|| {
            run.step(
                &spec,
                &layout,
                &rock,
                &relperm(),
                &faces,
                &[],
                &sources,
                1.0,
                TimestepOptions::default(),
            )
        })
    };
    let (a, continued) = step(&mut run);
    let (b, after_restore) = step(&mut restored_run);
    assert_eq!(
        after_restore.cell,
        continued.cell + 2,
        "one more flash per cell"
    );
    assert_eq!(after_restore.stream, continued.stream);
    assert_eq!(a.succeeded(), b.succeeded());
    assert_eq!(run.state().cells(), restored_run.state().cells());
}
