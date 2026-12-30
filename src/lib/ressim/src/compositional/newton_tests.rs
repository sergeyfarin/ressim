//! C10 Newton contract tests (`comp_newton_*`).

use super::accumulation::{CellEvaluation, cell_inventory, evaluate_cell};
use super::assembly::{AssemblyError, Face};
use super::flux::Gravity;
use super::layout::CompositionalLayout;
use super::newton::{
    NewtonError, NewtonOptions, NewtonProblem, solve_newton, solve_newton_observed,
};
use super::relperm::RelativePermeabilityModel;
use super::state::{CompositionalCellState, CompositionalState, RockView};
use crate::fluid::flash::count_flashes_for_test;
use crate::fluid::pinned;
use crate::fluid::specification::FluidSpecification;

fn relperm() -> RelativePermeabilityModel {
    RelativePermeabilityModel::Linear
}
const GEOM_T: f64 = 8.526_988_8e-3 * 100.0 * (100.0 * 10.0) / 100.0;

struct Case {
    spec: FluidSpecification,
    layout: CompositionalLayout,
    pore_volumes: Vec<f64>,
    faces: Vec<Face>,
    state: CompositionalState,
}

impl Case {
    fn rock(&self) -> RockView<'_> {
        RockView {
            pore_volume_ref_m3: &self.pore_volumes,
            reference_pressure_bar: 200.0,
            compressibility_per_bar: 4.0e-5,
        }
    }
    fn previous(&self) -> Vec<Vec<f64>> {
        let rock = self.rock();
        (0..self.layout.cell_count())
            .map(|c| {
                cell_inventory(&self.spec, &rock, c, self.state.cell(c))
                    .unwrap()
                    .0
                    .component_moles
            })
            .collect()
    }
    fn zero_sources(&self) -> Vec<Vec<f64>> {
        vec![vec![0.0; self.layout.component_count()]; self.layout.cell_count()]
    }
}

fn column(spec: FluidSpecification, cells: usize, p: f64, z: &[f64]) -> Case {
    let layout = CompositionalLayout::new(spec.component_count(), cells, 0, 0).unwrap();
    let state = CompositionalState::new(
        &layout,
        (0..cells)
            .map(|_| CompositionalCellState::new(p, z.to_vec()).unwrap())
            .collect(),
    )
    .unwrap();
    Case {
        spec,
        layout,
        pore_volumes: vec![1000.0; cells],
        faces: (0..cells.saturating_sub(1))
            .map(|i| Face {
                cell_i: i,
                cell_j: i + 1,
                geom_t: GEOM_T,
                gravity: Gravity::OFF,
            })
            .collect(),
        state,
    }
}

/// A state that is already the solution converges in one assembly, without taking a step.
#[test]
fn comp_newton_converges_immediately_on_a_stationary_state() {
    for (spec, z) in [
        (pinned::binary().unwrap(), vec![0.6]),
        (pinned::ternary().unwrap(), vec![0.2, 0.5]),
    ] {
        let case = column(spec, 3, 150.0, &z);
        let rock = case.rock();
        let previous = case.previous();
        let sources = case.zero_sources();
        let problem = NewtonProblem {
            spec: &case.spec,
            layout: &case.layout,
            rock,
            relperm: &relperm(),
            faces: &case.faces,
            wells: &[],
            previous_moles: &previous,
            sources: &sources,
            dt_days: 1.0,
            accepted_well_bhp: None,
        };

        let (outcome, report) = solve_newton(&problem, &case.state, NewtonOptions::default());
        let accepted = outcome.expect("a stationary state must converge");
        assert_eq!(report.iterations, 1);
        assert_eq!(report.residual_history, vec![0.0]);
        assert!(
            report.step_scale_history.is_empty(),
            "no step should have been taken"
        );
        assert_eq!(accepted.cells(), case.state.cells());
    }
}

/// A one-cell depletion: produce from a closed cell and the pressure must fall, the inventory must
/// drop by exactly what was produced, and the composition must shift toward the heavy component as
/// the light one is preferentially produced.
#[test]
fn comp_newton_one_cell_depletion_conserves_and_depletes() {
    let case = column(pinned::ternary().unwrap(), 1, 200.0, &[0.2, 0.5]);
    let rock = case.rock();
    let previous = case.previous();
    let dt = 1.0;

    // Produce roughly a thousandth of the cell's inventory per day, in the cell's own proportions.
    let total: f64 = previous[0].iter().sum();
    let sources = vec![
        previous[0]
            .iter()
            .map(|m| -1e-3 * m / total * total)
            .collect::<Vec<_>>(),
    ];

    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &[],
        previous_moles: &previous,
        sources: &sources,
        dt_days: dt,
        accepted_well_bhp: None,
    };
    let (outcome, report) = solve_newton(&problem, &case.state, NewtonOptions::default());
    let accepted = outcome.unwrap_or_else(|e| panic!("depletion failed: {e} ({report:?})"));

    assert!(
        accepted.cell(0).pressure_bar < 200.0,
        "production must lower the pressure: {}",
        accepted.cell(0).pressure_bar
    );

    // Inventory closure: what is left equals what was there minus what was produced.
    let after = cell_inventory(&case.spec, &rock, 0, accepted.cell(0))
        .unwrap()
        .0;
    for i in 0..3 {
        let expected = previous[0][i] + dt * sources[0][i];
        assert!(
            (after.component_moles[i] - expected).abs() / expected.abs().max(1.0) < 1e-8,
            "component {i}: {} moles left, expected {expected}",
            after.component_moles[i]
        );
    }

    // Residual history must actually decrease — a solve that "converged" without reducing the
    // residual would have started at the answer.
    assert!(report.residual_history.len() >= 2, "{report:?}");
    assert!(report.residual_history[0] > report.residual_history[1]);
}

/// A 1D displacement: inject a light component at one end and produce at the other. Material must
/// move downstream and the injected component must show up where it was not before.
#[test]
fn comp_newton_1d_displacement_moves_the_injected_component_downstream() {
    let case = column(pinned::ternary().unwrap(), 4, 150.0, &[0.05, 0.25]);
    let rock = case.rock();
    let previous = case.previous();

    let rate = previous[0].iter().sum::<f64>() * 1e-3;
    let mut sources = case.zero_sources();
    sources[0] = vec![rate, 0.0, 0.0]; // inject pure CO2 into the first cell
    sources[3] = vec![-rate * 0.2, -rate * 0.5, -rate * 0.3]; // produce a mix from the last

    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &[],
        previous_moles: &previous,
        sources: &sources,
        dt_days: 1.0,
        accepted_well_bhp: None,
    };
    let (outcome, report) = solve_newton(&problem, &case.state, NewtonOptions::default());
    let accepted = outcome.unwrap_or_else(|e| panic!("displacement failed: {e} ({report:?})"));

    // CO2 accumulates at the injection end.
    assert!(
        accepted.cell(0).independent_z()[0] > case.state.cell(0).independent_z()[0],
        "CO2 did not build up where it was injected"
    );
    // And the injection end is at higher pressure than the production end.
    assert!(
        accepted.cell(0).pressure_bar > accepted.cell(3).pressure_bar,
        "the pressure gradient points the wrong way: {:?}",
        accepted
            .cells()
            .iter()
            .map(|c| c.pressure_bar)
            .collect::<Vec<_>>()
    );
    // Pressure must be monotone along the column, since the only sources are at the ends.
    for i in 0..3 {
        assert!(
            accepted.cell(i).pressure_bar >= accepted.cell(i + 1).pressure_bar,
            "pressure is not monotone along the column"
        );
    }
}

/// The fraction-to-boundary bound must keep the composition on the simplex including its
/// **dependent** coordinate. A step that leaves every independent coordinate non-negative can
/// still drive the dependent one below zero, and that is the case this checks.
#[test]
fn comp_newton_step_bound_protects_the_dependent_composition() {
    let case = column(pinned::ternary().unwrap(), 1, 150.0, &[0.45, 0.45]);
    let rock = case.rock();
    let previous = case.previous();

    // Inject heavily into both independent components, which pushes the dependent one toward zero.
    let total: f64 = previous[0].iter().sum();
    let sources = vec![vec![total * 0.02, total * 0.02, 0.0]];

    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &[],
        previous_moles: &previous,
        sources: &sources,
        dt_days: 1.0,
        accepted_well_bhp: None,
    };
    let (outcome, report) = solve_newton(&problem, &case.state, NewtonOptions::default());

    // Whether or not it converges, every state it passed through stayed admissible — which is
    // what `commit` enforces, so a success here is itself the assertion.
    match outcome {
        Ok(accepted) => {
            let c = accepted.cell(0);
            assert!(
                c.dependent_z() >= 0.0,
                "the dependent composition went negative: {}",
                c.dependent_z()
            );
            assert!((c.overall_composition().iter().sum::<f64>() - 1.0).abs() < 1e-12);
        }
        // A trial `commit` rejected is exactly the failure the bound exists to prevent.
        Err(NewtonError::State(e)) => panic!("the step bound let a trial leave the simplex: {e}"),
        // Any other failure must be a typed one, not a panic or a NaN.
        Err(_) => assert!(!report.residual_history.is_empty()),
    }
}

/// A component at exactly zero must be able to become present: injecting it is the whole point of
/// the policy, and a step bound that froze the coordinate at zero would make that impossible.
#[test]
fn comp_newton_an_absent_component_can_be_injected_into_existence() {
    let case = column(pinned::ternary().unwrap(), 1, 150.0, &[0.0, 0.6]);
    assert_eq!(case.state.cell(0).independent_z()[0], 0.0);

    let rock = case.rock();
    let previous = case.previous();
    let total: f64 = previous[0].iter().sum();
    let sources = vec![vec![total * 1e-3, 0.0, 0.0]];

    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &[],
        previous_moles: &previous,
        sources: &sources,
        dt_days: 1.0,
        accepted_well_bhp: None,
    };
    let (outcome, report) = solve_newton(&problem, &case.state, NewtonOptions::default());
    let accepted =
        outcome.unwrap_or_else(|e| panic!("injection into an empty component: {e} ({report:?})"));

    assert!(
        accepted.cell(0).independent_z()[0] > 0.0,
        "the injected component is still at exactly zero"
    );
}

/// Removing material from a component that has none is reported, not clamped. It means the
/// residual for that component was not what it should have been, and silently zeroing the
/// direction would hide that.
#[test]
fn comp_newton_reports_a_negative_direction_on_an_absent_component() {
    use super::newton::ZERO_COMPONENT_DIRECTION_TOLERANCE;
    // The named tolerance exists so a numerically-zero direction on an empty component is not
    // mistaken for an attempt to remove material.
    assert!(ZERO_COMPONENT_DIRECTION_TOLERANCE > 0.0);

    let case = column(pinned::ternary().unwrap(), 1, 150.0, &[0.0, 0.6]);
    let rock = case.rock();
    let previous = case.previous();
    // Produce a component the cell does not have.
    let sources = vec![vec![-previous[0].iter().sum::<f64>() * 1e-3, 0.0, 0.0]];

    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &[],
        previous_moles: &previous,
        sources: &sources,
        dt_days: 1.0,
        accepted_well_bhp: None,
    };
    let (outcome, _) = solve_newton(&problem, &case.state, NewtonOptions::default());
    match outcome {
        Err(NewtonError::NegativeDirectionOnAbsentComponent { component, .. }) => {
            assert_eq!(component, 0)
        }
        other => panic!("expected a named absent-component failure, got {other:?}"),
    }
}

/// Solve one ternary cell with `sources` given as fractions of its inventory per day.
fn solve_one_cell(
    z: &[f64],
    source_fractions: [f64; 3],
) -> (
    CompositionalState,
    Result<CompositionalState, NewtonError>,
    super::newton::NewtonReport,
) {
    let case = column(pinned::ternary().unwrap(), 1, 150.0, z);
    let rock = case.rock();
    let previous = case.previous();
    let total: f64 = previous[0].iter().sum();
    let sources = vec![source_fractions.iter().map(|f| f * total).collect()];
    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &[],
        previous_moles: &previous,
        sources: &sources,
        dt_days: 1.0,
        accepted_well_bhp: None,
    };
    let (outcome, report) = solve_newton(&problem, &case.state, NewtonOptions::default());
    (case.state, outcome, report)
}

/// #170: a direction on an exactly-zero independent coordinate that is negative but below
/// `ZERO_COMPONENT_DIRECTION_TOLERANCE` is numerically zero. The step bound already treats it so;
/// the step must too, or the trial lands at `tau * d < 0` and `commit` rejects it.
///
/// Producing a `1e-17` share of an absent component gives that direction from a residual the
/// convergence test already reads as zero (the row is scaled by `TRACE_COMPONENT_FLOOR = 1e-8` of
/// the cell's moles, so it is `1e-9`), while producing a material share of another component makes
/// Newton take a step. Before #170 this failed with `State(NonPhysicalPrimary)`.
#[test]
fn comp_newton_a_sub_tolerance_negative_direction_on_an_absent_component_commits() {
    let (_, outcome, report) = solve_one_cell(&[0.0, 0.6], [-1e-17, -1e-3, 0.0]);
    let accepted =
        outcome.unwrap_or_else(|e| panic!("sub-tolerance direction failed: {e} ({report:?})"));
    assert!(report.iterations > 1, "the case must take a step");
    assert_eq!(
        accepted.cell(0).independent_z()[0],
        0.0,
        "the absent component must stay exactly absent"
    );
}

/// #170, the dependent coordinate, through a whole solve: with the independent coordinates summing
/// to exactly one, a sub-tolerance negative dependent direction must not drive `1 - sum(z)` below
/// zero. Before #170 this failed with `State(DependentCompositionNegative)`.
///
/// The direction needs to be larger than the #159 roundoff band (about `4e-16` here) to reach the
/// rejection at all, and a source that large on an absent component is above the convergence test
/// (see the independent case). So the source is one Newton cannot satisfy, and the right outcome is
/// that it runs out of iterations at that residual, with every trial committed, rather than failing
/// at `commit`. The white-box test below checks the trial itself.
#[test]
fn comp_newton_a_sub_tolerance_negative_direction_on_an_absent_dependent_component_commits() {
    let z = [0.4, 0.6];
    assert_eq!(
        z[0] + z[1],
        1.0,
        "the dependent component must be exactly absent"
    );
    let (start, outcome, _) = solve_one_cell(&z, [-1e-3, 0.0, -1e-14]);
    assert_eq!(start.cell(0).dependent_z(), 0.0);
    match outcome {
        Err(NewtonError::NotConverged {
            iterations,
            scaled_residual,
        }) => {
            assert_eq!(iterations, NewtonOptions::default().max_iterations);
            // The unsatisfiable `1e-14` source, less the `2 eps` of the cell's moles that rounding
            // may leave in this row (#273), over its `1e-8` floored row scale.
            assert!(
                (scaled_residual - (1e-14 - 2.0 * f64::EPSILON) / 1e-8).abs() < 1e-9,
                "the floor residual is the unsatisfiable source: {scaled_residual}"
            );
        }
        other => panic!("expected every trial to commit and the budget to run out: {other:?}"),
    }
}

/// #170, white-box: [`step_direction`] zeroes a numerically zero negative direction on each kind
/// of zero coordinate, leaves every other entry bit for bit, and the bounded trial along it commits
/// with each coordinate still exactly zero. Along the solved direction the same trial is rejected.
/// A material negative direction on each is still reported, with the component it belongs to.
///
/// Cell 0 has `z_0 = 0`, cell 1 has its dependent component at zero, cell 2 has `Sw = 0`.
#[test]
fn comp_newton_step_direction_zeroes_a_numerically_zero_direction_on_each_zero_coordinate() {
    use super::layout::CellPrimary;
    use super::newton::{
        ZERO_COMPONENT_DIRECTION_TOLERANCE as TOL, apply_step, fraction_to_boundary, step_direction,
    };
    let layout = CompositionalLayout::new(3, 3, 0, 0).unwrap().with_water();
    let state = CompositionalState::new(
        &layout,
        vec![
            CompositionalCellState::with_water(150.0, vec![0.0, 0.6], 0.2).unwrap(),
            CompositionalCellState::with_water(150.0, vec![0.4, 0.6], 0.2).unwrap(),
            CompositionalCellState::with_water(150.0, vec![0.2, 0.5], 0.0).unwrap(),
        ],
    )
    .unwrap();
    assert_eq!(state.cell(1).dependent_z(), 0.0);
    let col = |cell: usize, primary: CellPrimary| layout.cell_unknown(cell, primary).unwrap();
    let (p, z0, z1, sw) = (
        CellPrimary::Pressure,
        CellPrimary::Composition(0),
        CellPrimary::Composition(1),
        CellPrimary::WaterSaturation,
    );
    let directions = |scale: f64| {
        let mut d = vec![0.0; layout.total_unknowns()];
        for cell in 0..3 {
            d[col(cell, p)] = -1.0;
        }
        d[col(0, z0)] = -scale * TOL;
        d[col(0, z1)] = 1e-3;
        d[col(0, sw)] = 1e-3;
        d[col(1, z0)] = -1e-3;
        d[col(1, z1)] = 1e-3 + scale * TOL;
        d[col(1, sw)] = -1e-3;
        d[col(2, z0)] = 1e-3;
        d[col(2, z1)] = -1e-3;
        d[col(2, sw)] = -scale * TOL;
        d
    };

    let solved = directions(0.5);
    let stepped = step_direction(&layout, &state, &solved).unwrap();
    assert_eq!(stepped[col(0, z0)], 0.0);
    assert_eq!(stepped[col(2, sw)], 0.0);
    // The dependent direction is now zero to roundoff, taken from the positive entry only.
    assert_eq!(stepped[col(1, z0)], solved[col(1, z0)]);
    assert!(stepped[col(1, z1)] < solved[col(1, z1)]);
    assert!((stepped[col(1, z0)] + stepped[col(1, z1)]).abs() <= 1e-3 * f64::EPSILON);
    let changed = [col(0, z0), col(1, z1), col(2, sw)];
    for (index, (a, b)) in stepped.iter().zip(&solved).enumerate() {
        if !changed.contains(&index) {
            assert_eq!(a.to_bits(), b.to_bits(), "entry {index} must be untouched");
        }
    }

    let tau = fraction_to_boundary(&layout, &state, &stepped).unwrap().tau;
    assert!(
        tau > 0.5,
        "the zeroed entries must not shorten the step: {tau}"
    );
    let accepted = apply_step(&layout, &state, &stepped, tau)
        .commit()
        .expect("the trial along the stepped direction commits");
    assert_eq!(accepted.cell(0).independent_z()[0], 0.0);
    assert_eq!(accepted.cell(1).dependent_z(), 0.0);
    assert_eq!(accepted.cell(2).water_saturation, 0.0);
    assert!(
        apply_step(&layout, &state, &solved, tau).commit().is_err(),
        "along the solved direction the same trial is rejected"
    );

    // A material negative direction on each zero coordinate is still reported.
    let material = directions(2.0);
    for (cell, entry, component) in [(0, col(0, z0), 0), (1, col(1, z1), 2), (2, col(2, sw), 3)] {
        let mut d = directions(0.0);
        d[entry] = material[entry];
        match step_direction(&layout, &state, &d) {
            Err(NewtonError::NegativeDirectionOnAbsentComponent {
                cell: c,
                component: k,
                ..
            }) => assert_eq!((c, k), (cell, component)),
            other => panic!("cell {cell}: expected a named absent-component failure: {other:?}"),
        }
    }
}

/// Newton reports rather than panics when it runs out of iterations, and the report carries the
/// history a diagnosis needs.
#[test]
fn comp_newton_reports_a_budget_exhaustion_with_its_history() {
    let case = column(pinned::ternary().unwrap(), 2, 150.0, &[0.2, 0.5]);
    let rock = case.rock();
    let previous = case.previous();
    let total: f64 = previous[0].iter().sum();
    // A source far too large for one day.
    let sources = vec![vec![total * 5.0, 0.0, 0.0], vec![0.0; 3]];

    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &[],
        previous_moles: &previous,
        sources: &sources,
        dt_days: 1.0,
        accepted_well_bhp: None,
    };
    let options = NewtonOptions {
        tolerance: 1e-8,
        max_iterations: 3,
        ..Default::default()
    };
    let (outcome, report) = solve_newton(&problem, &case.state, options);

    assert!(outcome.is_err(), "an impossible step should not converge");
    assert!(
        !report.residual_history.is_empty(),
        "the report must carry a history"
    );
    assert!(report.iterations <= 3);
}

/// A failed solve leaves the caller's state exactly as it was. The solve works on a clone, so this
/// is structural — and it is what the timestep lifecycle depends on.
#[test]
fn comp_newton_a_failed_solve_does_not_touch_the_input_state() {
    let case = column(pinned::ternary().unwrap(), 2, 150.0, &[0.2, 0.5]);
    let before = case.state.clone();
    let rock = case.rock();
    let previous = case.previous();
    let total: f64 = previous[0].iter().sum();
    let sources = vec![vec![total * 5.0, 0.0, 0.0], vec![0.0; 3]];

    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &[],
        previous_moles: &previous,
        sources: &sources,
        dt_days: 1.0,
        accepted_well_bhp: None,
    };
    let options = NewtonOptions {
        tolerance: 1e-10,
        max_iterations: 2,
        ..Default::default()
    };
    let (outcome, _) = solve_newton(&problem, &case.state, options);
    assert!(outcome.is_err());
    assert_eq!(case.state, before);
}

/// Convergence must be quadratic near the solution — the signature of a correct Jacobian. A
/// Jacobian that is merely close gives linear convergence, which still terminates and still looks
/// fine on a pass/fail test.
#[test]
fn comp_newton_converges_quadratically_near_the_solution() {
    let case = column(pinned::ternary().unwrap(), 2, 150.0, &[0.2, 0.5]);
    let rock = case.rock();
    let previous = case.previous();
    let total: f64 = previous[0].iter().sum();
    let mut sources = case.zero_sources();
    sources[0] = vec![-total * 2e-3, -total * 2e-3, -total * 2e-3];

    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &[],
        previous_moles: &previous,
        sources: &sources,
        dt_days: 1.0,
        accepted_well_bhp: None,
    };
    let options = NewtonOptions {
        tolerance: 1e-12,
        max_iterations: 15,
        ..Default::default()
    };
    let (outcome, report) = solve_newton(&problem, &case.state, options);
    outcome.unwrap_or_else(|e| panic!("{e} ({report:?})"));

    let history = &report.residual_history;
    assert!(
        history.len() >= 3,
        "too few iterations to see the rate: {history:?}"
    );

    // Once the step scale stops binding, each residual should be at most the square of the
    // previous one times a modest constant.
    let mut saw_quadratic = false;
    for w in history.windows(2) {
        if w[0] < 1e-3 && w[0] > 0.0 && w[1] > 0.0 && w[1] <= w[0] * w[0] * 1e4 {
            saw_quadratic = true;
        }
    }
    assert!(
        saw_quadratic,
        "no quadratic reduction anywhere in {history:?}; the Jacobian is probably approximate"
    );
}

/// The step scale is one number for the whole system, not one per cell. A per-cell factor would
/// change the Newton direction rather than its length, and the Jacobian was computed for the
/// direction.
#[test]
fn comp_newton_uses_one_step_scale_for_the_whole_system() {
    let case = column(pinned::ternary().unwrap(), 3, 150.0, &[0.2, 0.5]);
    let rock = case.rock();
    let previous = case.previous();
    let total: f64 = previous[0].iter().sum();
    let mut sources = case.zero_sources();
    // A source only in the first cell, so an unbounded step would be much larger there.
    sources[0] = vec![-total * 5e-2, 0.0, 0.0];

    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &[],
        previous_moles: &previous,
        sources: &sources,
        dt_days: 1.0,
        accepted_well_bhp: None,
    };
    let (_, report) = solve_newton(&problem, &case.state, NewtonOptions::default());
    for tau in &report.step_scale_history {
        assert!(
            *tau > 0.0 && *tau <= 1.0,
            "step scale {tau} is outside (0, 1]; it is a single global factor"
        );
    }
}

/// A one-cell depletion whose Newton step crosses the near-critical phase switch.
///
/// At 225.0379688 bar the cell is single-phase; removing `1e-6` of its inventory in one day drops
/// the pressure into the two-phase branch. Before the stability-test correction the phase switch
/// jumped the inventory across a `6.2e-7` relative discontinuity and the iteration alternated
/// between residuals of roughly `4.8e-7` and `8.9e-7`; it now converges in three iterations.
#[test]
fn comp_newton_one_cell_near_critical_depletion_crosses_the_switch() {
    let spec = pinned::spe5().expect("SPE5 specification");
    let z5 = [
        0.676_257_702_181_890_7,
        0.224_125_387_841_791_12,
        0.056_109_871_643_677_74,
        0.016_735_726_469_492_933,
        0.019_747_981_370_113_514,
    ];
    let p0 = 225.037_968_8;
    let case = column(spec, 1, p0, &z5);
    let rock = case.rock();
    let previous = case.previous();
    let sources = vec![previous[0].iter().map(|m| -1.0e-6 * m).collect::<Vec<_>>()];

    let initial = crate::fluid::flash::flash(
        &case.spec,
        p0 * 1e5,
        case.spec.reservoir_temperature_k(),
        &case.state.cell(0).overall_composition(),
        None,
    )
    .expect("initial flash");
    assert_eq!(
        initial.phase_state,
        crate::fluid::flash::PhaseState::SingleLiquid
    );

    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &[],
        previous_moles: &previous,
        sources: &sources,
        dt_days: 1.0,
        accepted_well_bhp: None,
    };
    let (outcome, report) = solve_newton(&problem, &case.state, NewtonOptions::default());
    let accepted =
        outcome.unwrap_or_else(|e| panic!("near-critical depletion failed: {e} ({report:?})"));

    assert!(
        report.iterations <= 5,
        "the cross-switch step took {} iterations: {:?}",
        report.iterations,
        report.residual_history
    );
    let last = *report.residual_history.last().expect("residual history");
    assert!(last < 1e-8, "final scaled residual {last:e}");
    assert!(
        accepted.cell(0).pressure_bar < p0,
        "production must lower the pressure"
    );

    let final_state = crate::fluid::flash::flash(
        &case.spec,
        accepted.cell(0).pressure_bar * 1e5,
        case.spec.reservoir_temperature_k(),
        &accepted.cell(0).overall_composition(),
        None,
    )
    .expect("final flash");
    assert_eq!(
        final_state.phase_state,
        crate::fluid::flash::PhaseState::TwoPhase,
        "the depletion did not cross into the two-phase branch"
    );
    println!(
        "near-critical depletion: p {p0:.9} -> {:.9} bar, {:?} -> {:?}, iterations={}, residuals={:?}",
        accepted.cell(0).pressure_bar,
        initial.phase_state,
        final_state.phase_state,
        report.iterations,
        report.residual_history
    );
}

/// The test-only line search must reduce the assembled residual at every step it takes, and it must
/// actually backtrack when the full Newton step crosses the near-critical switch.
#[test]
fn comp_newton_line_search_backtracks_across_the_switch() {
    use super::newton::with_line_search_for_test;

    let spec = pinned::spe5().expect("SPE5 specification");
    let z5 = [
        0.676_257_702_181_890_7,
        0.224_125_387_841_791_12,
        0.056_109_871_643_677_74,
        0.016_735_726_469_492_933,
        0.019_747_981_370_113_514,
    ];
    let p0 = 225.037_968_8;
    let case = column(spec, 1, p0, &z5);
    let rock = case.rock();
    let previous = case.previous();
    // A tenth of the inventory per day forces the full step to cross the switch; the line search
    // has to halve it once before the residual decreases.
    let sources = vec![previous[0].iter().map(|m| -1.0e-1 * m).collect::<Vec<_>>()];
    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &[],
        previous_moles: &previous,
        sources: &sources,
        dt_days: 1.0,
        accepted_well_bhp: None,
    };
    let (outcome, report) = with_line_search_for_test(true, || {
        solve_newton(&problem, &case.state, NewtonOptions::default())
    });
    let accepted_state =
        outcome.unwrap_or_else(|e| panic!("line-searched depletion failed: {e} ({report:?})"));
    let last = *report.residual_history.last().expect("residual history");
    assert!(last <= 1e-8, "final scaled residual {last:e}");
    assert!(
        report.line_search_history.len() == report.step_scale_history.len(),
        "every applied step must have a line-search trace"
    );
    for (iteration, (trials, &tau)) in report
        .line_search_history
        .iter()
        .zip(&report.step_scale_history)
        .enumerate()
    {
        let accepted = trials.last().expect("a step has at least one trial");
        assert!(
            accepted.accepted,
            "iteration {} did not accept",
            iteration + 1
        );
        assert_eq!(accepted.tau, tau, "the trace must name the applied step");
        let previous = report.residual_history[iteration];
        assert!(
            accepted
                .scaled_residual
                .is_some_and(|norm| norm <= previous),
            "iteration {} raised the residual from {previous:e} to {:?}",
            iteration + 1,
            accepted.scaled_residual
        );
    }
    assert!(
        report.step_scale_history.iter().any(|tau| *tau < 1.0),
        "the near-critical switch should force a backtrack: {:?}",
        report.step_scale_history
    );
    let initial = crate::fluid::flash::flash(
        &case.spec,
        p0 * 1e5,
        case.spec.reservoir_temperature_k(),
        &case.state.cell(0).overall_composition(),
        None,
    )
    .expect("initial flash");
    let final_state = crate::fluid::flash::flash(
        &case.spec,
        accepted_state.cell(0).pressure_bar * 1e5,
        case.spec.reservoir_temperature_k(),
        &accepted_state.cell(0).overall_composition(),
        None,
    )
    .expect("final flash");
    assert_eq!(
        initial.phase_state,
        crate::fluid::flash::PhaseState::SingleLiquid
    );
    assert_eq!(
        final_state.phase_state,
        crate::fluid::flash::PhaseState::TwoPhase,
        "the backed-off step must cross into the two-phase branch"
    );
    println!(
        "line-searched near-critical depletion: iterations={}, step scales={:?}",
        report.iterations, report.step_scale_history
    );
}

/// #170 review: when an independent coordinate and the dependent one are both at zero, each is
/// judged on the **solved** direction. Zeroing the independent entry first moves the dependent
/// direction, from `-7.5e-13` to `-1.5e-12` here, and judging that would report a direction the
/// solve never produced. Both are projected together instead, and the trial keeps both zeros. A
/// dependent direction that is material as solved is still reported, with the solved value.
#[test]
fn comp_newton_step_direction_judges_simultaneous_zero_coordinates_on_the_solved_direction() {
    use super::newton::{
        NewtonError, ZERO_COMPONENT_DIRECTION_TOLERANCE as TOL, apply_step, fraction_to_boundary,
        step_direction,
    };
    let layout = CompositionalLayout::new(3, 1, 0, 0).unwrap();
    let state = CompositionalState::new(
        &layout,
        vec![CompositionalCellState::new(150.0, vec![0.0, 1.0]).unwrap()],
    )
    .unwrap();
    assert_eq!(state.cell(0).dependent_z(), 0.0);

    // Solved: z_0 by -0.75 TOL, the dependent by -(-0.75 + 1.5) TOL = -0.75 TOL. Both
    // sub-tolerance.
    let solved = vec![-1.0, -0.75 * TOL, 1.5 * TOL];
    let stepped = step_direction(&layout, &state, &solved)
        .unwrap_or_else(|e| panic!("both directions are within the tolerance as solved: {e}"));
    assert_eq!(stepped, vec![-1.0, 0.0, 0.0]);
    let tau = fraction_to_boundary(&layout, &state, &stepped).unwrap().tau;
    let accepted = apply_step(&layout, &state, &stepped, tau)
        .commit()
        .expect("the projected trial commits");
    assert_eq!(accepted.cell(0).independent_z(), &[0.0, 1.0]);
    assert_eq!(accepted.cell(0).dependent_z(), 0.0);

    // Material as solved: the dependent direction is -1.1 TOL.
    let solved = vec![-1.0, -0.5 * TOL, 1.6 * TOL];
    match step_direction(&layout, &state, &solved) {
        Err(NewtonError::NegativeDirectionOnAbsentComponent {
            component,
            direction,
            ..
        }) => {
            assert_eq!(component, 2);
            assert_eq!(direction, -(solved[1] + solved[2]));
        }
        other => panic!("expected the solved dependent direction to be reported: {other:?}"),
    }
}

/// #170 review: a rate-controlled well's BHP correction is recovered from its constraint row,
/// `(-r - J_wc dx) / a`, so it must use the cell direction the step takes after `step_direction`,
/// not the solved one. Here the solved direction removes `0.5 TOL` from an absent component in the
/// producing cell; the step zeroes it, and the BHP correction must be the one that goes with the
/// zeroed direction.
#[test]
fn comp_newton_recovers_the_bhp_correction_from_the_projected_direction() {
    use super::assembly::assemble;
    use super::layout::CellPrimary;
    use super::newton::{ZERO_COMPONENT_DIRECTION_TOLERANCE as TOL, step_updates};
    use super::wells::{CompositionalWell, WellControl};
    let case = column(pinned::ternary().unwrap(), 1, 150.0, &[0.0, 0.6]);
    let rock = case.rock();
    let previous = case.previous();
    let total: f64 = previous[0].iter().sum();
    let wells = [CompositionalWell::single(
        "P",
        0,
        1.0,
        WellControl::MolarRate {
            target_mol_per_day: -1e-3 * total,
            bhp_limit_bar: 50.0,
        },
    )];
    let assembled = assemble(
        &case.spec,
        &case.layout,
        &rock,
        &relperm(),
        &case.state,
        &case.faces,
        &wells,
        &previous,
        &case.zero_sources(),
        1.0,
    )
    .unwrap();
    assert_eq!(
        assembled.well_eliminations.len(),
        1,
        "the well must be rate-controlled"
    );

    let col = |p| case.layout.cell_unknown(0, p).unwrap();
    let mut solved = vec![0.0; case.layout.cell_block_size()];
    solved[col(CellPrimary::Pressure)] = -1.0;
    solved[col(CellPrimary::Composition(0))] = -0.5 * TOL;
    solved[col(CellPrimary::Composition(1))] = 1e-3;

    let from_solved = assembled.recover_well_updates(&solved).unwrap();
    let (direction, bhp) = step_updates(&case.layout, &case.state, &assembled, &solved).unwrap();
    assert_eq!(direction[col(CellPrimary::Composition(0))], 0.0);
    assert_eq!(bhp, assembled.recover_well_updates(&direction).unwrap());
    assert_ne!(
        bhp, from_solved,
        "the absent component must enter the constraint row, or this test cannot tell the two apart"
    );
}

/// #172: the step bound reports the cell that set it. Cell 2 holds a subnormal `z_0`, and a
/// direction of `-1e10` on it underflows `-z / dz` to zero, so cell 2 — not cell 0 — collapses
/// the bound. With cell 2's direction removed, cell 1's pressure binds a positive bound instead.
#[test]
fn comp_newton_step_bound_names_the_cell_that_sets_it() {
    use super::layout::CellPrimary;
    use super::newton::{CollapsedBoundSite, StepBoundSite, fraction_to_boundary};
    let layout = CompositionalLayout::new(3, 3, 0, 0).unwrap();
    let tiny = f64::from_bits(1);
    let state = CompositionalState::new(
        &layout,
        vec![
            CompositionalCellState::new(150.0, vec![0.2, 0.5]).unwrap(),
            CompositionalCellState::new(150.0, vec![0.2, 0.5]).unwrap(),
            CompositionalCellState::new(150.0, vec![tiny, 0.5]).unwrap(),
        ],
    )
    .unwrap();
    let col = |cell, p| layout.cell_unknown(cell, p).unwrap();
    let mut direction = vec![0.0; layout.cell_count() * layout.cell_block_size()];
    direction[col(0, CellPrimary::Pressure)] = -1.0;
    direction[col(1, CellPrimary::Pressure)] = -300.0;
    direction[col(2, CellPrimary::Composition(0))] = -1e10;
    direction[col(2, CellPrimary::Composition(1))] = 1e10;

    let bound = fraction_to_boundary(&layout, &state, &direction).unwrap();
    assert_eq!(bound.tau, 0.0);
    assert_eq!(bound.site, Some(StepBoundSite::Cell(2)));
    let message = NewtonError::StepBoundCollapsed {
        site: Some(CollapsedBoundSite::Cell(2)),
    }
    .to_string();
    assert!(message.starts_with("cell 2: "), "{message}");

    direction[col(2, CellPrimary::Composition(0))] = 0.0;
    direction[col(2, CellPrimary::Composition(1))] = 0.0;
    let bound = fraction_to_boundary(&layout, &state, &direction).unwrap();
    assert_eq!(bound.tau, 0.99 * 0.5);
    assert_eq!(bound.site, Some(StepBoundSite::Cell(1)));
}

/// Handing the solve its starting state's evaluations saves one flash per cell and changes nothing
/// else in the answer or the report (#284). A set that does not cover the grid is refused.
#[test]
fn comp_newton_starting_evaluations_save_flashes_and_change_nothing() {
    const CELLS: usize = 3;
    let case = column(pinned::ternary().unwrap(), CELLS, 150.0, &[0.2, 0.5]);
    let previous = case.previous();
    let mut sources = case.zero_sources();
    sources[0] = previous[0].iter().map(|moles| -0.05 * moles).collect();
    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock: case.rock(),
        relperm: &relperm(),
        faces: &case.faces,
        wells: &[],
        previous_moles: &previous,
        sources: &sources,
        dt_days: 1.0,
        accepted_well_bhp: None,
    };
    let evaluations: Vec<CellEvaluation> = (0..CELLS)
        .map(|c| evaluate_cell(&case.spec, c, case.state.cell(c)).unwrap())
        .collect();
    let solve = |evaluations: Option<&[CellEvaluation]>| {
        count_flashes_for_test(|| {
            solve_newton_observed(
                &problem,
                &case.state,
                evaluations,
                NewtonOptions::default(),
                None,
            )
        })
    };

    let ((cold, cold_report), cold_counts) = solve(None);
    let ((warm, warm_report), warm_counts) = solve(Some(&evaluations));
    assert!(cold_report.iterations > 1, "nothing was solved");
    assert_eq!(warm.expect("converges"), cold.expect("converges"));
    assert_eq!(warm_report, cold_report);
    assert_eq!(cold_counts.cell, CELLS * cold_report.iterations);
    assert_eq!(warm_counts.cell, CELLS * (cold_report.iterations - 1));

    let ((short, _), _) = solve(Some(&evaluations[1..]));
    assert!(
        matches!(
            short,
            Err(NewtonError::Assembly(AssemblyError::ShapeMismatch {
                expected: CELLS,
                actual: 2,
                ..
            }))
        ),
        "{short:?}"
    );
}

/// One ternary cell at `p0` with a single rate-controlled producer of well index `well_index`,
/// targeting `target_fraction` of the cell's inventory per day against `bhp_limit_bar`.
fn solve_rate_producer(
    p0: f64,
    z: &[f64],
    well_index: f64,
    target_fraction: f64,
    bhp_limit_bar: f64,
    dt_days: f64,
    options: NewtonOptions,
    accepted_well_bhp: Option<&[f64]>,
) -> (
    Result<CompositionalState, NewtonError>,
    super::newton::NewtonReport,
) {
    use super::wells::{CompositionalWell, WellControl};
    let case = column(pinned::ternary().unwrap(), 1, p0, z);
    let rock = case.rock();
    let previous = case.previous();
    let sources = case.zero_sources();
    let total: f64 = previous[0].iter().sum();
    let wells = [CompositionalWell::single(
        "PROD",
        0,
        well_index,
        WellControl::MolarRate {
            target_mol_per_day: -target_fraction * total,
            bhp_limit_bar,
        },
    )];
    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &wells,
        previous_moles: &previous,
        sources: &sources,
        dt_days,
        accepted_well_bhp,
    };
    solve_newton(&problem, &case.state, options)
}

/// The default options with every rate-controlled well started at its control's plain guess, half
/// way to its limit. The defects of #163, #175 and #291 appear on the way from there; from the
/// solved start (#275) most of these solves never meet them, and their tests would pass untested.
fn from_control_guess() -> NewtonOptions {
    NewtonOptions {
        well_bhp_start: super::newton::WellBhpStart::ControlGuess,
        ..NewtonOptions::default()
    }
}

/// #175 (reproduction from the issue): a producer accepted on its 50 bar limit and restarted
/// rate-controlled at that limit under `WellBhpStart::LastAccepted` gets a first direction that
/// lowers its BHP below the limit. The BHP is held at the limit and the cells take their step,
/// instead of the well collapsing the whole step to zero.
#[test]
fn comp_newton_a_rate_producer_on_its_bhp_limit_still_steps() {
    use super::newton::WellBhpStart;
    let options = NewtonOptions {
        well_bhp_start: WellBhpStart::LastAccepted,
        ..NewtonOptions::default()
    };
    let ((outcome, report), counts) = count_flashes_for_test(|| {
        solve_rate_producer(
            100.0,
            &[0.0, 0.3],
            1.0,
            0.1,
            50.0,
            1.0,
            options,
            Some(&[50.0]),
        )
    });
    assert!(
        report
            .step_scale_history
            .first()
            .is_some_and(|tau| *tau > 0.0),
        "the first step must not collapse: {:?}",
        report.step_scale_history
    );
    assert!(
        report.linear_history.len() > report.iterations - 1,
        "the direction was solved again with the well held at its limit: {} solves, {} iterations",
        report.linear_history.len(),
        report.iterations
    );
    // Holding the well does not flash the cell again (#284): one flash for the previous inventory
    // and one per iteration.
    assert_eq!(counts.cell, 1 + report.iterations);
    outcome.expect("the solve converges");
    assert!(
        report.accepted_well_bhp[0] >= 50.0,
        "the accepted BHP respects the limit: {}",
        report.accepted_well_bhp[0]
    );
}

/// #275: the solved start leaves the first residual to the cells, and flashes no cell the first
/// assembly would not have flashed.
#[test]
fn comp_newton_the_solved_start_leaves_no_rate_residual_and_costs_no_cell_flash() {
    let solve = |options| {
        count_flashes_for_test(|| {
            solve_rate_producer(100.0, &[0.2, 0.5], 1.0, 0.02, 10.0, 1.0, options, None)
        })
    };
    let ((guessed, from_guess), _) = solve(from_control_guess());
    let ((solved, from_solved), counts) = solve(NewtonOptions::default());
    let (guessed, solved) = (guessed.expect("converges"), solved.expect("converges"));

    // The guess, 55 bar, delivers far more than the target; the solved BHP delivers the target.
    assert_eq!(from_guess.starting_well_bhp, [55.0]);
    assert!(from_solved.starting_well_bhp[0] > 90.0);
    // What is left is the cell's own balance for 2% of its moles. The guess starts at the rate row.
    assert!(from_guess.residual_history[0] > 1.0);
    assert!(from_solved.residual_history[0] < 0.1);
    // One flash for the previous inventory and one per iteration.
    assert_eq!(counts.cell, 1 + from_solved.iterations);
    let moved = (guessed.cell(0).pressure_bar - solved.cell(0).pressure_bar).abs();
    assert!(moved < 1e-5, "the two starts disagree by {moved} bar");
}

/// #175 (from the issue's first comment): a producer started at its control guess
/// used to creep onto its 25 bar limit, each step bound by the well to 1% of the remaining gap,
/// until the gap rounded to zero and the bound collapsed. The BHP no longer bounds the cell step.
#[test]
fn comp_newton_a_rate_producer_does_not_creep_onto_its_bhp_limit() {
    let (outcome, report) = solve_rate_producer(
        50.0,
        &[0.2, 0.5],
        10.0,
        0.5,
        25.0,
        1.0,
        from_control_guess(),
        None,
    );
    outcome.unwrap_or_else(|e| {
        panic!(
            "the solve converges: {e}; step scales {:?}",
            report.step_scale_history
        )
    });
    assert!(
        report.step_scale_history.iter().all(|tau| *tau > 0.5),
        "no step is held back by the well: {:?}",
        report.step_scale_history
    );
}

/// #163 (one-cell reproduction from the issue): a small-target producer's first full step put its
/// BHP above the cell pressure, where the connection carries no flow, and the next assembly failed
/// on a rate row with `d(rate)/d(bhp) = 0`. The stepped BHP stays below the connection pressure.
#[test]
fn comp_newton_a_rate_producer_bhp_update_stays_below_its_completion() {
    let (outcome, report) = solve_rate_producer(
        100.0,
        &[0.0, 0.3],
        1.0,
        0.02,
        10.0,
        1.0,
        from_control_guess(),
        None,
    );
    outcome.unwrap_or_else(|e| {
        panic!(
            "the solve converges: {e}; step scales {:?}",
            report.step_scale_history
        )
    });
}

/// A two-cell column at `p0` with one rate-controlled producer completed in both cells, the second
/// completion `head_bar` below the datum, targeting `target_fraction` of the column's inventory per
/// day against a limit of `0.1 * p0`.
fn solve_two_completion_producer(
    p0: f64,
    head_bar: f64,
    well_index: f64,
    target_fraction: f64,
    dt_days: f64,
) -> (
    Result<CompositionalState, NewtonError>,
    super::newton::NewtonReport,
) {
    use super::wells::{Completion, CompositionalWell, WellControl};
    let case = column(pinned::ternary().unwrap(), 2, p0, &[0.0, 0.3]);
    let rock = case.rock();
    let previous = case.previous();
    let sources = case.zero_sources();
    let total: f64 = previous.iter().flatten().sum();
    let wells = [CompositionalWell {
        id: "PROD".into(),
        completions: vec![
            Completion {
                cell: 0,
                well_index,
                head_offset_bar: 0.0,
            },
            Completion {
                cell: 1,
                well_index,
                head_offset_bar: head_bar,
            },
        ],
        control: WellControl::MolarRate {
            target_mol_per_day: -target_fraction * total,
            bhp_limit_bar: 0.1 * p0,
        },
        injection: None,
    }];
    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &wells,
        previous_moles: &previous,
        sources: &sources,
        dt_days,
        accepted_well_bhp: None,
    };
    solve_newton(&problem, &case.state, from_control_guess())
}

/// #163 with two completions, as SPE3's producer has: the first full step put the BHP above both
/// connection pressures, so neither completion flowed and the rate row was singular. The stepped
/// BHP stays below the lower connection pressure.
#[test]
fn comp_newton_a_two_completion_rate_producer_bhp_update_stays_below_both_completions() {
    let (outcome, report) = solve_two_completion_producer(100.0, 2.0, 10.0, 0.1, 1.0);
    outcome.unwrap_or_else(|e| {
        panic!(
            "the solve converges: {e}; step scales {:?}",
            report.step_scale_history
        )
    });
}

/// #163 with two completions, between the connection pressures: the first step put the BHP above
/// the second completion's connection pressure but below the first's, and the next assembly
/// rejected the second completion's crossflow. The stepped BHP stays below both.
#[test]
fn comp_newton_a_two_completion_rate_producer_bhp_update_does_not_cross_flow() {
    let (outcome, report) = solve_two_completion_producer(100.0, 2.0, 1.0, 0.01, 0.25);
    outcome.unwrap_or_else(|e| {
        panic!(
            "the solve converges: {e}; step scales {:?}",
            report.step_scale_history
        )
    });
}

/// #163/#175: where `admissible_rate_bhp` puts a stepped BHP. Inside the control's interval and
/// below every connection pressure it is the stepped value, bit for bit; past the limit it is the
/// limit; past the lowest connection pressure it is 99% of the way there from where it started,
/// or from the limit when it started past it too. An injector is the mirror image.
#[test]
fn comp_newton_admissible_rate_bhp_keeps_the_well_flowing() {
    use super::newton::admissible_rate_bhp;
    use super::wells::{Completion, CompositionalWell, WellControl};
    let cells = [
        CompositionalCellState::new(100.0, vec![0.2, 0.5]).unwrap(),
        CompositionalCellState::new(90.0, vec![0.2, 0.5]).unwrap(),
    ];
    let completions = vec![
        Completion {
            cell: 0,
            well_index: 1.0,
            head_offset_bar: 0.0,
        },
        Completion {
            cell: 1,
            well_index: 1.0,
            head_offset_bar: -2.0,
        },
    ];
    // Connection pressures 100 and 92 bar: a producer flows from both only below 92.
    let producer = CompositionalWell {
        id: "P".into(),
        completions: completions.clone(),
        control: WellControl::MolarRate {
            target_mol_per_day: -1.0,
            bhp_limit_bar: 40.0,
        },
        injection: None,
    };
    let stepped = 0.1 + 80.0;
    assert_eq!(
        admissible_rate_bhp(&producer, &cells, 60.0, stepped),
        stepped
    );
    assert_eq!(admissible_rate_bhp(&producer, &cells, 60.0, 30.0), 40.0);
    assert_eq!(
        admissible_rate_bhp(&producer, &cells, 60.0, 95.0),
        60.0 + 0.99 * (92.0 - 60.0)
    );
    assert_eq!(
        admissible_rate_bhp(&producer, &cells, 93.0, 95.0),
        40.0 + 0.99 * (92.0 - 40.0)
    );
    assert!(admissible_rate_bhp(&producer, &cells, 60.0, f64::NAN).is_nan());

    // An injector flows into both only above 100 bar, and its limit is a maximum.
    let injector = CompositionalWell {
        control: WellControl::MolarRate {
            target_mol_per_day: 1.0,
            bhp_limit_bar: 150.0,
        },
        ..producer.clone()
    };
    assert_eq!(admissible_rate_bhp(&injector, &cells, 120.0, 130.0), 130.0);
    assert_eq!(admissible_rate_bhp(&injector, &cells, 120.0, 170.0), 150.0);
    assert_eq!(
        admissible_rate_bhp(&injector, &cells, 120.0, 95.0),
        120.0 - 0.99 * (120.0 - 100.0)
    );
    assert_eq!(
        admissible_rate_bhp(&injector, &cells, 99.0, 95.0),
        150.0 - 0.99 * (150.0 - 100.0)
    );

    // A limit on the wrong side of the connections leaves only the limit, where the next
    // assembly decides the control. A BHP-controlled well is not touched.
    let starved = CompositionalWell {
        control: WellControl::MolarRate {
            target_mol_per_day: -1.0,
            bhp_limit_bar: 95.0,
        },
        ..producer.clone()
    };
    assert_eq!(admissible_rate_bhp(&starved, &cells, 95.0, 97.0), 95.0);
    let bhp_well = CompositionalWell {
        control: WellControl::Bhp { target_bar: 50.0 },
        ..producer
    };
    assert_eq!(admissible_rate_bhp(&bhp_well, &cells, 50.0, 500.0), 500.0);
}

/// #163 review: the clipped BHP is judged by the potential the source evaluates,
/// `p_cell - (bhp + head)`, not by `p_cell - head`. One ulp below a 92 bar edge (100 bar cell,
/// 8 bar head), `from + 0.99 (edge - from)` rounds back onto the edge, where the potential is zero
/// and so is `d(rate)/d(bhp)`. The clip must land on a BHP the source sees drawing.
#[test]
fn comp_newton_admissible_rate_bhp_flows_at_the_source_potential() {
    use super::newton::admissible_rate_bhp;
    use super::test_support::rate_constraint_at_bhp;
    use super::wells::{Completion, CompositionalWell, RateMeasure, WellControl};
    let spec = pinned::ternary().unwrap();
    let cells = [CompositionalCellState::new(100.0, vec![0.2, 0.5]).unwrap()];
    let well = CompositionalWell {
        id: "P".into(),
        completions: vec![Completion {
            cell: 0,
            well_index: 1.0,
            head_offset_bar: 8.0,
        }],
        control: WellControl::MolarRate {
            target_mol_per_day: -1.0,
            bhp_limit_bar: 40.0,
        },
        injection: None,
    };
    let from = 92.0f64.next_down();
    assert!(100.0 - (from + 8.0) > 0.0, "the start draws");
    let bhp = admissible_rate_bhp(&well, &cells, from, 93.0);
    assert!(
        100.0 - (bhp + 8.0) > 0.0,
        "the clipped BHP {bhp} must draw at the source's potential"
    );
    let constraint = rate_constraint_at_bhp(
        &spec,
        &relperm(),
        &well,
        &cells,
        bhp,
        -1.0,
        RateMeasure::Molar,
    )
    .unwrap();
    assert_ne!(constraint.bhp_derivative, 0.0);

    // The injector mirror: one ulp above a 92 bar edge, stepped to 91 bar.
    let injector = CompositionalWell {
        control: WellControl::MolarRate {
            target_mol_per_day: 1.0,
            bhp_limit_bar: 150.0,
        },
        ..well
    };
    let from = 92.0f64.next_up();
    let bhp = admissible_rate_bhp(&injector, &cells, from, 91.0);
    assert!(
        100.0 - (bhp + 8.0) < 0.0,
        "the clipped BHP {bhp} must inject at the source's potential"
    );
}

/// #163 review: whether a BHP flows is decided by the source potential alone, not by comparing it
/// with the rounded connection pressure `p_cell - head`. At 80.01 bar and a -18.9 bar head that
/// edge rounds to 98.91 bar, yet a producer at 98.91 bar still draws 1.4e-14 bar at the source: the
/// clip must keep it rather than pull the BHP down to the 99% point between the limit and the edge.
#[test]
fn comp_newton_admissible_rate_bhp_keeps_a_bhp_the_source_sees_flowing() {
    use super::newton::admissible_rate_bhp;
    use super::wells::{Completion, CompositionalWell, WellControl};
    let cells = [CompositionalCellState::new(80.01, vec![0.2, 0.5]).unwrap()];
    let well = CompositionalWell {
        id: "P".into(),
        completions: vec![Completion {
            cell: 0,
            well_index: 1.0,
            head_offset_bar: -18.9,
        }],
        control: WellControl::MolarRate {
            target_mol_per_day: -1.0,
            bhp_limit_bar: 40.0,
        },
        injection: None,
    };
    assert_eq!(80.01 - -18.9, 98.91, "the rounded edge");
    assert!(
        80.01 - (98.91 + -18.9) > 0.0,
        "98.91 bar draws at the source"
    );
    // A stepped BHP that draws is kept.
    assert_eq!(admissible_rate_bhp(&well, &cells, 98.0, 98.91), 98.91);
    // A starting BHP that draws anchors the clip; nothing between it and the step draws.
    assert_eq!(admissible_rate_bhp(&well, &cells, 98.91, 99.0), 98.91);
}

/// #163 review: the search for a flowing BHP is bounded. With a 2^40 bar cell and a 2^40 - 1 bar
/// head, `bhp + head` rounds to the cell pressure for every BHP in an injector's interval
/// `[1, 1 + 2^-14]` bar, so no BHP in it injects. A walk one ulp at a time from the 99% point to
/// the limit took 2.7e11 steps; the clip must see at once that the limit does not flow either and
/// return it.
#[test]
fn comp_newton_admissible_rate_bhp_search_is_bounded_when_nothing_flows() {
    use super::newton::admissible_rate_bhp;
    use super::wells::{Completion, CompositionalWell, WellControl};
    let p = 2.0f64.powi(40);
    let limit = 1.0 + 2.0f64.powi(-14);
    let cells = [CompositionalCellState::new(p, vec![0.2, 0.5]).unwrap()];
    let well = CompositionalWell {
        id: "I".into(),
        completions: vec![Completion {
            cell: 0,
            well_index: 1.0,
            head_offset_bar: p - 1.0,
        }],
        control: WellControl::MolarRate {
            target_mol_per_day: 1.0,
            bhp_limit_bar: limit,
        },
        injection: None,
    };
    assert_eq!(p - (limit + (p - 1.0)), 0.0, "the limit does not inject");
    assert_eq!(admissible_rate_bhp(&well, &cells, 1.0, 0.5), limit);
}

/// #175: a step that reaches a well's BHP limit is bounded there and lands on it, with no
/// `FRACTION_TO_BOUNDARY` margin; a BHP on its limit moving away from it is not bounded.
#[test]
fn comp_newton_limit_step_fraction_reaches_the_limit_exactly() {
    use super::newton::limit_step_fraction;
    use super::wells::{CompositionalWell, WellControl};
    let producer = CompositionalWell::single(
        "P",
        0,
        1.0,
        WellControl::MolarRate {
            target_mol_per_day: -1.0,
            bhp_limit_bar: 40.0,
        },
    );
    assert_eq!(limit_step_fraction(&producer, 60.0, -40.0), Some(0.5));
    assert_eq!(limit_step_fraction(&producer, 40.0, -1.0), Some(0.0));
    assert_eq!(limit_step_fraction(&producer, 39.0, -1.0), Some(0.0));
    assert_eq!(limit_step_fraction(&producer, 40.0, 1.0), None);
    assert_eq!(limit_step_fraction(&producer, 60.0, f64::NAN), None);
    let injector = CompositionalWell::single(
        "I",
        0,
        1.0,
        WellControl::MolarRate {
            target_mol_per_day: 1.0,
            bhp_limit_bar: 150.0,
        },
    );
    assert_eq!(limit_step_fraction(&injector, 100.0, 100.0), Some(0.5));
    assert_eq!(limit_step_fraction(&injector, 100.0, -1.0), None);
    let bhp_well = CompositionalWell::single("B", 0, 1.0, WellControl::Bhp { target_bar: 1.0 });
    assert_eq!(limit_step_fraction(&bhp_well, 100.0, -1.0), None);
}

/// #172: the test-only step damping collapses a positive bound that no site set, and names none.
#[test]
fn comp_newton_a_damped_collapse_names_no_site() {
    use super::newton::with_step_damping_for_test;
    let (outcome, _) = with_step_damping_for_test(0.0, || {
        solve_rate_producer(
            100.0,
            &[0.0, 0.3],
            1.0,
            0.1,
            50.0,
            1.0,
            NewtonOptions::default(),
            None,
        )
    });
    assert_eq!(
        outcome.err(),
        Some(NewtonError::StepBoundCollapsed { site: None })
    );
}

/// #313: inside the 5% switching margin a step has two answers, the well on its target or on its limit
/// delivering a little more. From either start the well ends on its target. These two ended on the
/// limit from the solved start, 4.4% and 4.0% above target (PR #309 review).
#[test]
fn comp_newton_a_rate_producer_near_its_limit_ends_on_its_target_from_either_start() {
    for (p0, z, bhp) in [(150.0, [0.2, 0.5], 58.30), (200.0, [0.5, 0.2], 75.74)] {
        let [guessed, solved] = [from_control_guess(), NewtonOptions::default()].map(|options| {
            let limit = 0.1 * p0;
            let (outcome, report) =
                solve_rate_producer(p0, &z, 1.0, 0.5, limit, 1.0, options, None);
            let state = outcome.unwrap_or_else(|e| panic!("{p0} bar: {e}"));
            assert_eq!(report.accepted_well_on_bhp_limit, [false], "{p0} bar");
            assert_eq!(report.accepted_limit_surplus, [0.0], "{p0} bar");
            (state.cell(0).pressure_bar, report)
        });
        assert!((guessed.0 - bhp).abs() < 0.01, "{p0} bar: {}", guessed.0);
        assert!((guessed.0 - solved.0).abs() < 1e-5, "{p0} bar");
        let (a, b) = (&guessed.1, &solved.1);
        assert!((a.accepted_well_bhp[0] - b.accepted_well_bhp[0]).abs() < 1e-4);
        let rate = |r: &super::newton::NewtonReport| r.accepted_well_rates[0].iter().sum::<f64>();
        assert!((rate(a) / rate(b) - 1.0).abs() < 1e-7, "{p0} bar");
    }
}

/// #313: around the capacity of its limit a producer meets every target the limit can deliver, up to
/// the capacity itself, and runs on the limit past it. It settles in a few iterations on both sides,
/// which is what the switching margin is for.
#[test]
fn comp_newton_a_rate_producer_at_its_capacity_does_not_switch_back_and_forth() {
    // The most the limit delivers: what a target far beyond it gets.
    let solve = |target: f64| {
        let (outcome, report) = solve_rate_producer(
            150.0,
            &[0.2, 0.5],
            1.0,
            target,
            100.0,
            0.25,
            NewtonOptions::default(),
            None,
        );
        outcome.unwrap_or_else(|e| panic!("target {target}: {e}"));
        report
    };
    let rate = |r: &super::newton::NewtonReport| r.accepted_well_rates[0].iter().sum::<f64>();
    let capped = solve(10.0);
    assert_eq!(capped.accepted_well_on_bhp_limit, [true]);
    let per_target = rate(&solve(0.01)) / 0.01;
    let capacity = rate(&capped) / per_target;
    assert!(capacity > 0.02 && capacity < 10.0, "{capacity}");

    for (share, on_limit) in [
        (0.90, false),
        (0.96, false),
        (0.99, false),
        (1.0 - 1e-6, false),
        (1.0 + 1e-6, true),
        (1.01, true),
        (1.10, true),
    ] {
        let report = solve(share * capacity);
        assert_eq!(report.accepted_well_on_bhp_limit, [on_limit], "{share}");
        let expected = share.min(1.0) * capacity * per_target;
        assert!((rate(&report) / expected - 1.0).abs() < 1e-6, "{share}");
        assert!(report.iterations <= 12, "{share}: {}", report.iterations);
    }
    // At the capacity itself the two controls are the same answer.
    let at = solve(capacity);
    assert!((rate(&at) / rate(&capped) - 1.0).abs() < 1e-6);
    assert!(at.iterations <= 12, "{}", at.iterations);
}

/// Solve a two-cell column at 100 bar with one well completed in both cells, the second `head_bar`
/// below the datum. The rate target is signed and in moles per day.
fn solve_near_limit(
    injection: Option<Vec<f64>>,
    head_bar: f64,
    target: f64,
    bhp_limit_bar: f64,
) -> super::newton::NewtonReport {
    use super::wells::{Completion, CompositionalWell, InjectedFluid, WellControl};
    let case = column(pinned::ternary().unwrap(), 2, 100.0, &[0.2, 0.5]);
    let previous = case.previous();
    let completion = |cell, head_offset_bar| Completion {
        cell,
        well_index: 1.0,
        head_offset_bar,
    };
    let wells = [CompositionalWell {
        id: "W".into(),
        completions: vec![completion(0, 0.0), completion(1, head_bar)],
        control: WellControl::MolarRate {
            target_mol_per_day: target,
            bhp_limit_bar,
        },
        injection: injection.map(InjectedFluid::Hydrocarbon),
    }];
    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock: case.rock(),
        relperm: &relperm(),
        faces: &case.faces,
        wells: &wells,
        previous_moles: &previous,
        sources: &case.zero_sources(),
        dt_days: 1e-3,
        accepted_well_bhp: None,
    };
    let (outcome, report) = solve_newton(&problem, &case.state, NewtonOptions::default());
    outcome.unwrap_or_else(|e| panic!("target {target}: {e}"));
    report
}

/// #313: an injector keeps its target inside the margin too.
#[test]
fn comp_newton_a_rate_injector_near_its_limit_ends_on_its_target() {
    let gas = || Some(vec![0.1, 0.9, 0.0]);
    let rate = |r: &super::newton::NewtonReport| r.accepted_well_rates[0].iter().sum::<f64>();
    let capped = solve_near_limit(gas(), 0.0, 1e12, 130.0);
    assert_eq!(capped.accepted_well_on_bhp_limit, [true]);
    let target = rate(&capped) / 1.03;
    let report = solve_near_limit(gas(), 0.0, target, 130.0);
    assert_eq!(report.accepted_well_on_bhp_limit, [false]);
    assert!((rate(&report) / target - 1.0).abs() < 1e-7);
    assert!(report.accepted_well_bhp[0] < 130.0);
}

/// #313: a target the well could meet only with one completion flowing backwards has no solution, so
/// the well stays on its limit, past its target, and the solve still converges. The limit is 0.01 bar
/// below the second completion's connection pressure of 98 bar.
#[test]
fn comp_newton_a_rate_producer_that_cannot_reach_its_target_stays_on_its_limit() {
    let rate = |r: &super::newton::NewtonReport| r.accepted_well_rates[0].iter().sum::<f64>();
    let capped = solve_near_limit(None, 2.0, -1e12, 97.99);
    let target = rate(&capped) / 1.03;
    let report = solve_near_limit(None, 2.0, target, 97.99);
    assert_eq!(report.accepted_well_on_bhp_limit, [true]);
    assert_eq!(report.accepted_well_bhp, [97.99]);
    assert!((rate(&report) / rate(&capped) - 1.0).abs() < 1e-7);
    assert!((report.accepted_limit_surplus[0] - 0.03).abs() < 1e-3);
    // The search for the target is in the report.
    assert!(report.iterations > capped.iterations);
}

/// Three 100 bar cells, the first two connected and the third on its own, with the producer of the
/// test above in the first two and a gas injector limited to 130 bar in the third. Targets are signed
/// and in moles per day.
fn solve_mixed_pair(
    producer_target: f64,
    injector_target: f64,
    observer: Option<&mut dyn FnMut(&super::newton::NewtonIterate<'_>)>,
) -> super::newton::NewtonReport {
    use super::wells::{Completion, CompositionalWell, InjectedFluid, WellControl};
    let case = column(pinned::ternary().unwrap(), 3, 100.0, &[0.2, 0.5]);
    let previous = case.previous();
    let rate = |target_mol_per_day, bhp_limit_bar| WellControl::MolarRate {
        target_mol_per_day,
        bhp_limit_bar,
    };
    // The producer has the lower ID, so it is the first one tried alone.
    let mut producer = CompositionalWell::single("A", 0, 1.0, rate(producer_target, 97.99));
    producer.completions.push(Completion {
        cell: 1,
        well_index: 1.0,
        head_offset_bar: 2.0,
    });
    let mut injector = CompositionalWell::single("B", 2, 1.0, rate(injector_target, 130.0));
    injector.injection = Some(InjectedFluid::Hydrocarbon(vec![0.1, 0.9, 0.0]));
    let wells = [producer, injector];
    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock: case.rock(),
        relperm: &relperm(),
        faces: &case.faces[..1],
        wells: &wells,
        previous_moles: &previous,
        sources: &case.zero_sources(),
        dt_days: 1e-3,
        accepted_well_bhp: None,
    };
    let options = NewtonOptions::default();
    let (outcome, report) = solve_newton_observed(&problem, &case.state, None, options, observer);
    outcome.unwrap_or_else(|e| panic!("{producer_target} and {injector_target}: {e}"));
    report
}

/// #313: a well that cannot reach its target does not keep another off its own. Held to their targets
/// together the two do not converge, so each is tried alone: the injector goes to its target and the
/// producer, which needs crossflow, stays on its limit (PR #317 review).
#[test]
fn comp_newton_one_unreachable_target_does_not_keep_another_well_off_its_own() {
    let rate = |r: &super::newton::NewtonReport, well: usize| {
        r.accepted_well_rates[well].iter().sum::<f64>()
    };
    let capped = solve_mixed_pair(-1e12, 1e12, None);
    let [producer, injector] = [rate(&capped, 0) / 1.03, rate(&capped, 1) / 1.03];
    let report = solve_mixed_pair(producer, injector, None);

    assert_eq!(report.accepted_well_on_bhp_limit, [true, false]);
    assert!((rate(&report, 0) / rate(&capped, 0) - 1.0).abs() < 1e-7);
    assert!((rate(&report, 1) / injector - 1.0).abs() < 1e-7);
    assert_eq!(report.accepted_well_bhp[0], 97.99);
    assert!((report.accepted_well_bhp[1] - 129.287).abs() < 0.01);
    let tried: Vec<_> = report
        .continuations
        .iter()
        .map(|c| (c.held_to_target.as_slice(), c.accepted))
        .collect();
    assert_eq!(
        tried,
        [
            (&[0, 1][..], false),
            (&[0][..], false),
            (&[1][..], true),
            // The producer again, now that the injector has moved the state.
            (&[0, 1][..], false),
        ]
    );
}

/// #313: a well refused its target is tried again once another continuation has changed the state, so
/// the answer does not depend on the order of the wells. A and B share a cell: A reaches its target
/// only after B has been put on its own. C needs crossflow for its target, which makes them all be
/// tried alone (PR #317 review).
#[test]
fn comp_newton_a_refused_target_is_tried_again_after_another_well_reaches_its_own() {
    use super::wells::{Completion, CompositionalWell, WellControl};
    let case = column(pinned::ternary().unwrap(), 4, 100.0, &[0.2, 0.5]);
    let previous = case.previous();
    let well = |id: &str, cells: &[(usize, f64)], well_index, target_mol_per_day, bhp_limit_bar| {
        CompositionalWell {
            id: id.into(),
            completions: cells
                .iter()
                .map(|&(cell, head_offset_bar)| Completion {
                    cell,
                    well_index,
                    head_offset_bar,
                })
                .collect(),
            control: WellControl::MolarRate {
                target_mol_per_day,
                bhp_limit_bar,
            },
            injection: None,
        }
    };
    let a_limit = 97.834_402_440_881_46;
    let a = well(
        "A",
        &[(0, 0.0), (1, 2.0)],
        0.05,
        -13_967.505_936_922,
        a_limit,
    );
    let b = well("B", &[(1, 0.0)], 1.0, -10_006_212.293_073_025, 20.0);
    let c = well("C", &[(2, 0.0), (3, 2.0)], 2.0, -504_852.380_913_196, 97.99);
    let sources = case.zero_sources();
    for wells in [
        [a.clone(), b.clone(), c.clone()],
        [b.clone(), a.clone(), c.clone()],
        [c.clone(), a.clone(), b.clone()],
        [c, b, a],
    ] {
        let order: String = wells.iter().map(|w| w.id.as_str()).collect();
        let problem = NewtonProblem {
            spec: &case.spec,
            layout: &case.layout,
            rock: case.rock(),
            relperm: &relperm(),
            faces: &[],
            wells: &wells,
            previous_moles: &previous,
            sources: &sources,
            dt_days: 5e-4,
            accepted_well_bhp: None,
        };
        let (outcome, report) = solve_newton(&problem, &case.state, NewtonOptions::default());
        outcome.unwrap_or_else(|e| panic!("{order}: {e}"));
        for (k, well) in wells.iter().enumerate() {
            let (target, _) = well.control.rate_target_and_limit().unwrap();
            let past = report.accepted_well_rates[k].iter().sum::<f64>() / target - 1.0;
            let on_limit = report.accepted_well_on_bhp_limit[k];
            if well.id == "C" {
                assert!(on_limit && past > 1e-3, "{order}: C {past:e}");
            } else {
                assert!(
                    !on_limit && past.abs() < 1e-7,
                    "{order}: {} {past:e}",
                    well.id
                );
            }
        }
        // Three wells: at most three rounds, each a joint try and one alone per well.
        assert!(report.continuations.len() <= 12, "{order}");
    }
}

/// #313: when only one of two wells can be on its target, the well ID decides which, not the order the
/// wells are listed in (PR #317 review). Holding either to its target leaves the other without a
/// solution on its own.
#[test]
fn comp_newton_wells_competing_for_their_targets_are_ranked_by_id() {
    use super::wells::{Completion, CompositionalWell, WellControl};
    let case = column(pinned::ternary().unwrap(), 2, 100.0, &[0.2, 0.5]);
    let previous = case.previous();
    let target_mol_per_day = -256_347.883_626_737_46;
    let well = |id: &str| CompositionalWell {
        id: id.into(),
        completions: [(0, 1.0, 0.0), (1, 0.1, 2.0)]
            .map(|(cell, well_index, head_offset_bar)| Completion {
                cell,
                well_index,
                head_offset_bar,
            })
            .to_vec(),
        control: WellControl::MolarRate {
            target_mol_per_day,
            bhp_limit_bar: 97.99,
        },
        injection: None,
    };
    let sources = case.zero_sources();
    for order in [["A", "B"], ["B", "A"]] {
        let wells = order.map(well);
        let problem = NewtonProblem {
            spec: &case.spec,
            layout: &case.layout,
            rock: case.rock(),
            relperm: &relperm(),
            faces: &[],
            wells: &wells,
            previous_moles: &previous,
            sources: &sources,
            dt_days: 1e-3,
            accepted_well_bhp: None,
        };
        let (outcome, report) = solve_newton(&problem, &case.state, NewtonOptions::default());
        outcome.unwrap_or_else(|e| panic!("{order:?}: {e}"));
        for (k, id) in order.iter().enumerate() {
            let past = report.accepted_well_rates[k].iter().sum::<f64>() / target_mol_per_day - 1.0;
            let on_limit = report.accepted_well_on_bhp_limit[k];
            if *id == "A" {
                assert!(!on_limit && past.abs() < 1e-7, "{order:?}: A {past:e}");
            } else {
                assert!(on_limit && past > 1e-3, "{order:?}: B {past:e}");
            }
        }
    }
}

/// #313: a rejected continuation is not read as the step's outcome. Its residuals stay in its own
/// report, its work counts in the step's, and an observer can tell its iterates apart (PR #317
/// review).
#[test]
fn comp_newton_a_rejected_continuation_is_reported_apart_from_the_accepted_solve() {
    let rate = |r: &super::newton::NewtonReport| r.accepted_well_rates[0].iter().sum::<f64>();
    let capped = solve_mixed_pair(-1e12, 1.0, None);
    let mut seen = Vec::new();
    let mut observe =
        |it: &super::newton::NewtonIterate<'_>| seen.push((it.iteration, it.continuation));
    let report = solve_mixed_pair(rate(&capped) / 1.03, 1.0, Some(&mut observe));

    let [rejected] = &report.continuations[..] else {
        panic!("one continuation: {:?}", report.continuations.len());
    };
    assert!(!rejected.accepted);
    let tolerance = NewtonOptions::default().tolerance;
    assert!(*report.residual_history.last().unwrap() <= tolerance);
    assert!(rejected.report.residual_history.last().copied() > Some(tolerance));
    let own = report.residual_history.len();
    assert_eq!(report.iterations, own + rejected.report.iterations);
    let numbers: Vec<usize> = seen.iter().map(|(iteration, _)| *iteration).collect();
    assert_eq!(numbers, (1..=seen.len()).collect::<Vec<_>>());
    assert!(seen[..own].iter().all(|(_, part)| part.is_none()));
    assert!(seen[own..].iter().all(|(_, part)| *part == Some(1)));
    assert!(seen.len() > own);
}

/// #313: whether a well delivers past its target is judged against the target. An injector asked for
/// 1e-7 mol/day is within the rate row's absolute 1e-8 of any answer in the margin, and stayed 3% past
/// its target (PR #317 review).
#[test]
fn comp_newton_a_tiny_rate_target_is_kept_inside_the_margin_too() {
    use super::wells::{CompositionalWell, InjectedFluid, WellControl};
    let case = column(pinned::ternary().unwrap(), 1, 100.0, &[0.2, 0.5]);
    let previous = case.previous();
    let solve = |well_index: f64, target_mol_per_day: f64, options| {
        let control = WellControl::MolarRate {
            target_mol_per_day,
            bhp_limit_bar: 130.0,
        };
        let mut well = CompositionalWell::single("I", 0, well_index, control);
        well.injection = Some(InjectedFluid::Hydrocarbon(vec![0.1, 0.9, 0.0]));
        let problem = NewtonProblem {
            spec: &case.spec,
            layout: &case.layout,
            rock: case.rock(),
            relperm: &relperm(),
            faces: &case.faces,
            wells: &[well],
            previous_moles: &previous,
            sources: &case.zero_sources(),
            dt_days: 1.0,
            accepted_well_bhp: None,
        };
        let (outcome, report) = solve_newton(&problem, &case.state, options);
        outcome.unwrap_or_else(|e| panic!("target {target_mol_per_day:e}: {e}"));
        report
    };
    let rate = |r: &super::newton::NewtonReport| r.accepted_well_rates[0].iter().sum::<f64>();
    let per_index = rate(&solve(1e-12, 1e12, NewtonOptions::default())) / 1e-12;
    let capacity = 1.006e-7;
    let target = capacity / 1.03;
    for options in [NewtonOptions::default(), from_control_guess()] {
        let report = solve(capacity / per_index, target, options);
        assert_eq!(report.accepted_well_on_bhp_limit, [false]);
        let miss = rate(&report) / target - 1.0;
        assert!(miss.abs() < 1e-3, "{:?}: {miss:e}", options.well_bhp_start);
        assert!((report.accepted_well_bhp[0] - 129.291).abs() < 0.01);
    }
}

/// #313 diagnostic: one-cell rate producers solved from both starts. Prints how many
/// pairs that converge end on different controls or pressures, how many wells stay on their limit past
/// their target, and the Newton iterations; asserts nothing.
#[test]
#[ignore = "diagnostic grid; prints counts"]
fn comp_newton_rate_well_two_start_grid() {
    let (mut both, mut controls, mut pressures, mut one) = (0, 0, 0, 0);
    let (mut surplus, mut iterations) = ([0; 2], [0; 2]);
    for p0 in [50.0, 100.0, 150.0, 200.0, 250.0] {
        for z in [[0.2, 0.5], [0.0, 0.3], [0.5, 0.2], [0.1, 0.8]] {
            for limit in [0.1, 0.25, 0.4, 0.5, 0.65, 0.8] {
                for well_index in [0.1, 0.3, 1.0, 3.0, 10.0] {
                    for target in [0.01, 0.02, 0.05, 0.1, 0.2, 0.3, 0.5] {
                        for dt in [1.0, 0.5, 0.25] {
                            let ends = [from_control_guess(), NewtonOptions::default()].map(|o| {
                                let limit = limit * p0;
                                solve_rate_producer(p0, &z, well_index, target, limit, dt, o, None)
                            });
                            for (k, (outcome, report)) in ends.iter().enumerate() {
                                iterations[k] += report.iterations;
                                let past = report.accepted_limit_surplus.first();
                                surplus[k] +=
                                    usize::from(outcome.is_ok() && past.is_some_and(|s| *s > 1e-8));
                            }
                            let [(a, ra), (b, rb)] = &ends;
                            match (a, b) {
                                (Ok(a), Ok(b)) => {
                                    both += 1;
                                    let moved = a.cell(0).pressure_bar - b.cell(0).pressure_bar;
                                    pressures += usize::from(moved.abs() > 1e-3);
                                    controls += usize::from(
                                        ra.accepted_well_on_bhp_limit
                                            != rb.accepted_well_on_bhp_limit,
                                    );
                                }
                                (Err(_), Err(_)) => {}
                                _ => one += 1,
                            }
                        }
                    }
                }
            }
        }
    }
    println!(
        "two-start grid: {both} converge from both starts, {one} from one; {controls} end on \
         different controls, {pressures} more than 1e-3 bar apart; on the limit past the target \
         {surplus:?}; iterations {iterations:?} (guess, solved)"
    );
}

/// #163/#175 diagnostic: one-cell rate-producer solves over a grid of pressures, compositions,
/// limits, well indices, targets and timesteps, counted by outcome. A solve that fails from the
/// solved start is tried again from the control's guess, as the timestep loop does (#275). Prints
/// the counts; asserts nothing. `cargo test --release --lib comp_newton_rate_producer_sweep -- --ignored --nocapture`
#[test]
#[ignore = "diagnostic sweep; prints outcome counts"]
fn comp_newton_rate_producer_sweep() {
    use super::newton::WellBhpStart;
    let mut counts: std::collections::BTreeMap<String, usize> = Default::default();
    let mut iterations = 0usize;
    let mut solves = 0usize;
    let mut second_starts = 0usize;
    for p0 in [50.0, 100.0, 200.0] {
        for z in [[0.2, 0.5], [0.0, 0.3], [0.5, 0.2]] {
            for limit_fraction in [0.1, 0.25, 0.5, 0.8] {
                for well_index in [0.1, 1.0, 10.0] {
                    for target in [0.01, 0.02, 0.05, 0.1, 0.2, 0.5] {
                        for dt in [1.0, 0.5, 0.25] {
                            let solve = |well_bhp_start| {
                                let options = NewtonOptions {
                                    well_bhp_start,
                                    ..NewtonOptions::default()
                                };
                                let limit = limit_fraction * p0;
                                solve_rate_producer(
                                    p0, &z, well_index, target, limit, dt, options, None,
                                )
                            };
                            let (mut outcome, mut report) = solve(WellBhpStart::SolvedRate);
                            if outcome.is_err() {
                                second_starts += 1;
                                (outcome, report) = solve(WellBhpStart::ControlGuess);
                            }
                            solves += 1;
                            let key = match outcome {
                                Ok(_) => {
                                    iterations += report.iterations;
                                    "converged".to_string()
                                }
                                Err(NewtonError::StepBoundCollapsed { .. }) => {
                                    "step bound collapsed".into()
                                }
                                Err(NewtonError::Assembly(e)) => {
                                    let text = e.to_string();
                                    if text.contains("cannot be eliminated") {
                                        "singular rate row".into()
                                    } else {
                                        format!("assembly: {text}")
                                    }
                                }
                                Err(NewtonError::NotConverged { .. }) => "not converged".into(),
                                Err(e) => format!("other: {e}"),
                            };
                            if key != "converged" {
                                println!(
                                    "  fail: p0 {p0} z {z:?} limit {limit_fraction} wi {well_index} \
                                     target {target} dt {dt}: {key}"
                                );
                            }
                            *counts.entry(key).or_default() += 1;
                        }
                    }
                }
            }
        }
    }
    println!("rate-producer sweep: {solves} solves, {second_starts} from the second start");
    for (key, count) in &counts {
        println!("  {count:5}  {key}");
    }
    let converged = counts.get("converged").copied().unwrap_or(0);
    println!(
        "  mean Newton iterations over converged solves: {:.3}",
        iterations as f64 / converged.max(1) as f64
    );
}

/// #200: a fraction-to-boundary step aimed at a lower face must leave a trial that `commit`
/// accepts when the step scale falls below the normal f64 range. There the quotient `x / |dx|` and
/// the 99% product round to a multiple of the smallest positive f64 `m`, an absolute error the 1%
/// margin does not cover, and the rounded scale can reach or cross the face. The sweep puts the
/// scale at one to six and a half `m` on each lower face: pressure, an independent `z` and `Sw` in
/// a ternary cell, and the dependent `z` in a binary one, where its roundoff band (#159) is
/// `eps sum(z)` and narrower than the overshoot. Every trial whose bound did not collapse to zero
/// must commit. An ordinary interior bound on each face keeps its value exactly. The bound is
/// built as the Newton loop builds it with no wells: `step_direction`, `fraction_to_boundary`,
/// `water_rounding_bound`, then `rounded_trial_bound`.
#[test]
fn comp_newton_lower_face_bounds_leave_an_admissible_trial_at_a_subnormal_scale() {
    use super::layout::CellPrimary;
    use super::newton::{
        apply_step, fraction_to_boundary, rounded_trial_bound, step_direction, water_rounding_bound,
    };
    use super::state::StateError;
    let ternary = CompositionalLayout::new(3, 1, 0, 0).unwrap().with_water();
    let binary = CompositionalLayout::new(2, 1, 0, 0).unwrap().with_water();
    let state_at = |layout: &CompositionalLayout, p: f64, z: &[f64], sw: f64| {
        CompositionalState::new(
            layout,
            vec![CompositionalCellState::with_water(p, z.to_vec(), sw).unwrap()],
        )
        .unwrap()
    };
    let bound_and_commit = |layout: &CompositionalLayout,
                            state: &CompositionalState,
                            entries: &[(CellPrimary, f64)]| {
        let mut raw = vec![0.0; layout.cell_count() * layout.cell_block_size()];
        for &(primary, value) in entries {
            raw[layout.cell_unknown(0, primary).unwrap()] = value;
        }
        let direction = step_direction(layout, state, &raw).unwrap();
        let bound = fraction_to_boundary(layout, state, &direction).unwrap();
        let bound = water_rounding_bound(layout, state, &direction, bound).unwrap();
        let bound = rounded_trial_bound(layout, state, &direction, bound).unwrap();
        let trial = apply_step(layout, state, &direction, bound.tau);
        (bound.tau, trial.commit())
    };
    let pressure = CellPrimary::Pressure;
    let z0 = CellPrimary::Composition(0);
    let z1 = CellPrimary::Composition(1);
    let sw = CellPrimary::WaterSaturation;

    // An ordinary interior bound on each face is 99% of the way to it, exactly as before.
    let ordinary = state_at(&ternary, 150.0, &[0.2, 0.5], 0.5);
    let ordinary_binary = state_at(&binary, 150.0, &[0.7], 0.5);
    let dependent = ordinary_binary.cell(0).dependent_z();
    for (layout, state, entries, expected) in [
        (
            &ternary,
            &ordinary,
            vec![(pressure, -300.0)],
            0.99 * (150.0 / 300.0),
        ),
        (&ternary, &ordinary, vec![(z0, -1.0), (z1, 1.0)], 0.99 * 0.2),
        (&ternary, &ordinary, vec![(sw, -1.0)], 0.99 * 0.5),
        (&binary, &ordinary_binary, vec![(z0, 1.0)], 0.99 * dependent),
    ] {
        let (tau, committed) = bound_and_commit(layout, state, &entries);
        assert_eq!(tau, expected, "{entries:?}");
        assert!(committed.is_ok(), "{entries:?}");
    }

    // A normal scale is kept even when its trial is not admissible for another reason (PR #202
    // review): halving it would change the Newton path. A pressure of the smallest positive f64,
    // stepped by its own value, has a normal bound of 0.99 whose product rounds onto zero; the
    // pass leaves that scale and `commit` reports it.
    let smallest = f64::from_bits(1);
    let at_smallest = state_at(&ternary, smallest, &[0.2, 0.5], 0.3);
    let (tau, committed) = bound_and_commit(&ternary, &at_smallest, &[(pressure, -smallest)]);
    assert_eq!(tau, 0.99);
    assert!(matches!(
        committed,
        Err(StateError::NonPositivePressure { cell: 0, .. })
    ));
    // The case this guard was first pinned on, an absent dependent component stored at the edge of
    // its roundoff band and stepped by updates that are analytically zero for it, now commits at
    // the full step: the step starts from the composition the cell reads as (#174).
    let band_edge = state_at(&ternary, 150.0, &[0.4, 0.600_000_000_000_000_5], 0.3);
    assert_eq!(band_edge.cell(0).dependent_z(), 0.0);
    let (tau, committed) = bound_and_commit(&ternary, &band_edge, &[(z0, -0.05), (z1, 0.05)]);
    assert_eq!(tau, 1.0);
    assert!(committed.is_ok());

    // A coordinate at `x` and a direction of `(x / f) / m` toward its face put the ratio at `f m`,
    // for `f` in `[1, 6.5]`. The dependent coordinate has no column; the binary cell's one
    // independent direction drives it. Its `x` is large enough for the overshoot to clear the
    // band, which leaves the smallest `f` with a direction past the largest f64; those are skipped.
    let m = f64::from_bits(1);
    let lower_dependent = state_at(&binary, 150.0, &[1.0 - 1.3e-15], 0.3);
    let x_dependent = lower_dependent.cell(0).dependent_z();
    let faces = [
        (
            "pressure",
            &ternary,
            state_at(&ternary, 1e-16, &[0.2, 0.5], 0.3),
            1e-16,
            pressure,
            -1.0,
        ),
        (
            "independent z",
            &ternary,
            state_at(&ternary, 150.0, &[1e-16, 0.5], 0.3),
            1e-16,
            z0,
            -1.0,
        ),
        (
            "Sw",
            &ternary,
            state_at(&ternary, 150.0, &[0.2, 0.5], 1e-16),
            1e-16,
            sw,
            -1.0,
        ),
        (
            "dependent z",
            &binary,
            lower_dependent,
            x_dependent,
            z0,
            1.0,
        ),
    ];
    for (name, layout, state, x, primary, sign) in faces {
        let mut committed_count = 0;
        for i in 0..400 {
            let f = 1.0 + 5.5 * f64::from(i) / 399.0;
            let d = (x / f) / m;
            if !d.is_finite() {
                continue;
            }
            let (tau, committed) = bound_and_commit(layout, &state, &[(primary, sign * d)]);
            if tau == 0.0 {
                continue;
            }
            assert!(
                tau < f64::MIN_POSITIVE,
                "{name}: f {f}, tau {tau:e} is normal"
            );
            committed.unwrap_or_else(|e| panic!("{name}: f {f}, tau {tau:e}: {e}"));
            committed_count += 1;
        }
        assert!(
            committed_count >= 300,
            "{name}: only {committed_count} trials committed"
        );
    }

    // A non-finite direction is not a rounding of an admissible trial: the check leaves its scale
    // alone, rather than halving it to a collapsed bound, and `commit` reports it as before.
    let (tau, committed) = bound_and_commit(&ternary, &ordinary, &[(pressure, f64::NAN)]);
    assert_eq!(tau, 1.0);
    assert!(matches!(
        committed,
        Err(StateError::NonPhysicalPrimary {
            cell: 0,
            what: "pressure_bar",
            ..
        })
    ));
}

/// One Newton step through the loop's own pipeline with no wells: `step_direction`,
/// `fraction_to_boundary`, `water_rounding_bound`, `rounded_trial_bound`, `apply_step`, `commit`.
fn step_and_commit(
    layout: &CompositionalLayout,
    state: &CompositionalState,
    entries: &[(super::layout::CellPrimary, f64)],
) -> (f64, Result<CompositionalState, super::state::StateError>) {
    use super::newton::{
        apply_step, fraction_to_boundary, rounded_trial_bound, step_direction, water_rounding_bound,
    };
    let mut raw = vec![0.0; layout.cell_count() * layout.cell_block_size()];
    for &(primary, value) in entries {
        raw[layout.cell_unknown(0, primary).unwrap()] = value;
    }
    let direction = step_direction(layout, state, &raw).unwrap();
    let bound = fraction_to_boundary(layout, state, &direction).unwrap();
    let bound = water_rounding_bound(layout, state, &direction, bound).unwrap();
    let bound = rounded_trial_bound(layout, state, &direction, bound).unwrap();
    let trial = apply_step(layout, state, &direction, bound.tau);
    (bound.tau, trial.commit())
}

/// `1 - sum(z)` of cell 0 as computed, in units of its #159 roundoff band `(N-1) eps sum|z|`.
fn dependent_in_bands(state: &CompositionalState) -> f64 {
    let z = state.cell(0).independent_z();
    let raw = 1.0 - z.iter().sum::<f64>();
    let band = z.len() as f64 * f64::EPSILON * z.iter().map(|v| v.abs()).sum::<f64>();
    raw / band
}

/// #174: an absent dependent component whose stored composition sits at the edge of its roundoff
/// band survives every step that is analytically zero for it. From `[0.4, 0.6000000000000005]`
/// (`1 - sum = -4.4e-16`, which reads as zero at the band's edge), `[-x, +x]` used to round past
/// the band on about a quarter of the steps and `commit` rejected them. The step now starts from
/// the composition the cell reads as, so every one commits, including those another face shortens,
/// and the dependent ends within half a band of zero.
#[test]
fn comp_newton_an_absent_dependent_component_survives_steps_that_are_zero_for_it() {
    use super::layout::CellPrimary;
    let layout = CompositionalLayout::new(3, 1, 0, 0).unwrap();
    let state = CompositionalState::new(
        &layout,
        vec![CompositionalCellState::new(150.0, vec![0.4, 0.600_000_000_000_000_5]).unwrap()],
    )
    .unwrap();
    assert_eq!(state.cell(0).dependent_z(), 0.0);
    assert!((dependent_in_bands(&state) + 1.0).abs() < 1e-12);
    let z0 = CellPrimary::Composition(0);
    let z1 = CellPrimary::Composition(1);
    let mut shortened = 0;
    for i in 1..=1999 {
        for scale in [2e-3, 1.0] {
            for sign in [1.0, -1.0] {
                let x = sign * scale * f64::from(i) / 1999.0;
                let (tau, committed) = step_and_commit(&layout, &state, &[(z0, -x), (z1, x)]);
                let accepted = committed.unwrap_or_else(|e| panic!("x {x:e}, tau {tau}: {e}"));
                let bands = dependent_in_bands(&accepted);
                assert!(bands.abs() <= 0.5, "x {x:e}, tau {tau}: {bands} bands");
                if tau < 1.0 {
                    shortened += 1;
                }
            }
        }
    }
    assert!(shortened > 1000, "only {shortened} steps were shortened");
}

/// #174: ten thousand successive steps that are analytically zero for an absent dependent
/// component keep the cell admissible, and `1 - sum(z)` stays within half its roundoff band
/// throughout, in a ternary and a six-component cell. Without re-anchoring, the rounding walks:
/// both cells reached the band's edge and had steps rejected.
#[test]
fn comp_newton_steps_that_are_zero_for_an_absent_dependent_component_do_not_walk() {
    use super::layout::CellPrimary;
    for (n, z) in [
        (3, vec![0.4, 0.600_000_000_000_000_5]),
        (6, vec![0.1, 0.2, 0.15, 0.25, 0.3]),
    ] {
        let layout = CompositionalLayout::new(n, 1, 0, 0).unwrap();
        let mut state = CompositionalState::new(
            &layout,
            vec![CompositionalCellState::new(150.0, z).unwrap()],
        )
        .unwrap();
        let mut seed: u64 = 0x9e37_79b9_7f4a_7c15;
        let mut uniform = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed >> 11) as f64 / (1_u64 << 53) as f64
        };
        for step in 0..10_000 {
            let from = (uniform() * (n - 1) as f64) as usize % (n - 1);
            let to = (from + 1 + (uniform() * (n - 2) as f64) as usize % (n - 2).max(1)) % (n - 1);
            let x = 2e-3 * uniform();
            let entries = [
                (CellPrimary::Composition(from), -x),
                (CellPrimary::Composition(to), x),
            ];
            let (tau, committed) = step_and_commit(&layout, &state, &entries);
            state = committed.unwrap_or_else(|e| panic!("N {n}, step {step}, tau {tau}: {e}"));
            let bands = dependent_in_bands(&state);
            assert!(bands.abs() <= 0.5, "N {n}, step {step}: {bands} bands");
        }
    }
}

/// #174: which steps re-anchor the dependent component, exactly. A dependent within its roundoff
/// band is roundoff, so a step that changes the composition starts from the composition that sums
/// to one: above one (an absent component) an exact step then lands exactly on one; below it (a
/// present one the band cannot resolve) a step whose rounding moves it starts from one, one that
/// leaves it where it was keeps it, and one depleted within its bound lands on an absent reading.
/// A dependent outside the band is untouched, bit for bit.
#[test]
fn comp_newton_a_step_starts_from_the_composition_the_cell_reads_as() {
    use super::layout::CellPrimary;
    let layout = CompositionalLayout::new(3, 1, 0, 0).unwrap();
    let cell = |z1: f64| {
        CompositionalState::new(
            &layout,
            vec![CompositionalCellState::new(150.0, vec![0.25, z1]).unwrap()],
        )
        .unwrap()
    };
    let z0 = CellPrimary::Composition(0);
    let z1 = CellPrimary::Composition(1);
    let exact = [(z0, -0.125), (z1, 0.125)];

    // Two ulps above 0.75 (one rounds the sum back to one, leaving nothing to anchor): an absent
    // dependent, which an exact step takes exactly onto one.
    let absent = 0.75_f64.next_up().next_up();
    assert!(1.0 - (0.25 + absent) < 0.0);
    let (tau, committed) = step_and_commit(&layout, &cell(absent), &exact);
    assert_eq!(tau, 1.0);
    assert_eq!(committed.unwrap().cell(0).independent_z(), &[0.125, 0.875]);

    // One ulp below it: a present dependent. The exact step leaves `1 - sum` where it was, so it
    // is kept; a step of 0.0004, whose rounding moves it to two ulps, starts from `[0.25, 0.75]`
    // instead.
    let present = 0.75_f64.next_down();
    let (_, committed) = step_and_commit(&layout, &cell(present), &exact);
    assert_eq!(
        committed.unwrap().cell(0).independent_z(),
        &[0.125, 0.875_f64.next_down()]
    );
    assert_ne!(
        1.0 - ((0.25 - 0.0004) + (present + 0.0004)),
        1.0 - (0.25 + present)
    );
    let (tau, committed) = step_and_commit(&layout, &cell(present), &[(z0, -0.0004), (z1, 0.0004)]);
    assert_eq!(tau, 1.0);
    assert_eq!(
        committed.unwrap().cell(0).independent_z(),
        &[0.25 - 0.0004, 0.75 + 0.0004]
    );

    // A present dependent of one or three ulps (a quarter or three quarters of its band),
    // depleted by a direction the bound holds to 99% of it: the trial from the composition that
    // sums to one stays within the band, so the step starts there and lands on an absent reading.
    for ulps in [1.0, 3.0] {
        let present = cell(0.75 - ulps * 2f64.powi(-53));
        let dependent = present.cell(0).dependent_z();
        assert_eq!(dependent, ulps * 2f64.powi(-53));
        let (tau, committed) = step_and_commit(&layout, &present, &[(z1, 1e-12)]);
        assert_eq!(tau, 0.99 * (dependent / 1e-12));
        let accepted = committed.unwrap();
        assert_eq!(
            accepted.cell(0).independent_z(),
            &[0.25, 0.75 + tau * 1e-12]
        );
        assert_eq!(accepted.cell(0).dependent_z(), 0.0, "{ulps} ulps");
    }

    // Outside the band nothing changes: an ordinary cell steps by exactly `tau * d`.
    let ordinary = cell(0.5);
    let (tau, committed) = step_and_commit(&layout, &ordinary, &[(z0, -0.125), (z1, 0.0625)]);
    assert_eq!(tau, 1.0);
    assert_eq!(committed.unwrap().cell(0).independent_z(), &[0.125, 0.5625]);
}

/// #174: a step whose entries cancel exactly for the dependent component, or nearly so, does not
/// walk it out of its band. From `[0.125, 0.125, 0.125, 0.5, 0.125]` (sum exactly one),
/// `[-x, -t, 0, x, t]` with `x = 2^-55` and `t = 2^-112` cancels exactly, but a running sum of the
/// entries leaves `-t`, which read as a depletion of a present dependent and kept its stored
/// rounding on every step: it reached 50 bands. A true depletion of `t`, which no step's rounding
/// can resolve, did the same. A present dependent now keeps its stored value only when the
/// trial from the composition that sums to one would fall below its band, which neither does.
#[test]
fn comp_newton_steps_that_barely_move_a_dependent_component_in_its_band_do_not_walk() {
    use super::layout::CellPrimary::Composition;
    let layout = CompositionalLayout::new(6, 1, 0, 0).unwrap();
    let x = 2f64.powi(-55);
    let t = 2f64.powi(-112);
    for (label, last) in [("cancelling", t), ("depleting by t", 2.0 * t)] {
        let entries = [
            (Composition(0), -x),
            (Composition(1), -t),
            (Composition(3), x),
            (Composition(4), last),
        ];
        let mut state = CompositionalState::new(
            &layout,
            vec![
                CompositionalCellState::new(150.0, vec![0.125, 0.125, 0.125, 0.5, 0.125]).unwrap(),
            ],
        )
        .unwrap();
        for step in 0..2000 {
            let (tau, committed) = step_and_commit(&layout, &state, &entries);
            state = committed.unwrap_or_else(|e| panic!("{label}, step {step}, tau {tau}: {e}"));
            let bands = dependent_in_bands(&state);
            assert!(bands.abs() <= 0.5, "{label}, step {step}: {bands} bands");
        }
    }
}

/// #174: a dependent trace that no step's rounding can have produced is kept, bit for bit. With
/// one independent coordinate, `1 - z` is exact, so a positive value is the composition: `2^-53`
/// survives a pressure-only step, and three growth steps of `2^-53` give `3 * 2^-53` (each used to
/// keep only the last). With more, a step that leaves the composition unchanged adds no rounding
/// to it: `[0.25, 0.75 - 2^-53]` keeps its dependent of `2^-53` across a pressure-only step, as it
/// did before #174.
#[test]
fn comp_newton_a_dependent_trace_no_step_has_rounded_is_kept() {
    use super::layout::CellPrimary;
    let trace = 2f64.powi(-53);
    let pressure_only = [(CellPrimary::Pressure, 1.0)];
    let cell = |layout: &CompositionalLayout, z: Vec<f64>| {
        CompositionalState::new(layout, vec![CompositionalCellState::new(150.0, z).unwrap()])
            .unwrap()
    };

    let binary = CompositionalLayout::new(2, 1, 0, 0).unwrap();
    let (_, committed) =
        step_and_commit(&binary, &cell(&binary, vec![1.0 - trace]), &pressure_only);
    assert_eq!(committed.unwrap().cell(0).dependent_z(), trace);
    let mut state = cell(&binary, vec![1.0]);
    for _ in 0..3 {
        state = step_and_commit(&binary, &state, &[(CellPrimary::Composition(0), -trace)])
            .1
            .unwrap();
    }
    assert_eq!(state.cell(0).dependent_z(), 3.0 * trace);

    let ternary = CompositionalLayout::new(3, 1, 0, 0).unwrap();
    let stored = cell(&ternary, vec![0.25, 0.75 - trace]);
    assert_eq!(stored.cell(0).dependent_z(), trace);
    let (_, committed) = step_and_commit(&ternary, &stored, &pressure_only);
    let accepted = committed.unwrap();
    assert_eq!(
        accepted.cell(0).independent_z(),
        stored.cell(0).independent_z()
    );
    assert_eq!(accepted.cell(0).pressure_bar, 151.0);

    // A step that changes the composition but leaves `1 - sum` where it was adds no rounding to
    // it either: a `2^-60` correction that rounds away, and an exact transfer.
    let z0 = CellPrimary::Composition(0);
    let z1 = CellPrimary::Composition(1);
    for (entries, expected) in [
        (
            vec![(CellPrimary::Pressure, 1.0), (z0, 2f64.powi(-60))],
            [0.25, 0.75 - trace],
        ),
        (vec![(z0, -0.125), (z1, 0.125)], [0.125, 0.875 - trace]),
    ] {
        let (tau, committed) = step_and_commit(&ternary, &stored, &entries);
        assert_eq!(tau, 1.0);
        let accepted = committed.unwrap();
        assert_eq!(accepted.cell(0).independent_z(), &expected);
        assert_eq!(accepted.cell(0).dependent_z(), trace);
    }
}

/// #174: an absent dependent grows from zero, the value the solver read, not from its stored
/// rounding. `[0.25, 0.75 + 4 * 2^-53]` reads as absent; a full step taking `3 * 2^-53` from the
/// second coordinate creates a dependent of exactly `3 * 2^-53` (it stayed at zero while a growth
/// larger than half the band skipped re-anchoring). Likewise a binary cell stored at `1 + 2^-52`.
#[test]
fn comp_newton_an_absent_dependent_grows_from_zero() {
    use super::layout::CellPrimary::Composition;
    let u = 2f64.powi(-53);
    for (n, z, k) in [
        (3, vec![0.25, 0.75 + 4.0 * u], 1),
        (2, vec![1.0 + 2.0 * u], 0),
    ] {
        let layout = CompositionalLayout::new(n, 1, 0, 0).unwrap();
        let state = CompositionalState::new(
            &layout,
            vec![CompositionalCellState::new(150.0, z).unwrap()],
        )
        .unwrap();
        assert_eq!(state.cell(0).dependent_z(), 0.0);
        let (tau, committed) = step_and_commit(&layout, &state, &[(Composition(k), -3.0 * u)]);
        assert_eq!(tau, 1.0);
        assert_eq!(committed.unwrap().cell(0).dependent_z(), 3.0 * u, "N {n}");
    }
}

/// #174: a present dependent whose re-anchored trial would fall below its band starts from its
/// stored value instead, and takes the trial it took before #174. With `u = 2^-53`, a
/// nine-component cell `[1 - 15u, 31u/64 x 7]` (dependent `743u/64`, band `16u`) stepped by
/// `[4u, 17u/32 x 7]` keeps a positive dependent from its stored value, but from the composition
/// that sums to one it rounds to `-18u`, and `commit` rejected it.
#[test]
fn comp_newton_a_present_dependent_starts_from_its_stored_value_when_re_anchoring_is_inadmissible()
{
    use super::layout::CellPrimary::Composition;
    let u = 2f64.powi(-53);
    let layout = CompositionalLayout::new(9, 1, 0, 0).unwrap();
    let mut z = vec![1.0 - 15.0 * u];
    z.extend([31.0 * u / 64.0; 7]);
    let state = CompositionalState::new(
        &layout,
        vec![CompositionalCellState::new(150.0, z.clone()).unwrap()],
    )
    .unwrap();
    assert!(state.cell(0).dependent_z() > 0.0);
    let mut d = vec![4.0 * u];
    d.extend([17.0 * u / 32.0; 7]);
    let entries: Vec<_> = d
        .iter()
        .enumerate()
        .map(|(k, &v)| (Composition(k), v))
        .collect();
    let (tau, committed) = step_and_commit(&layout, &state, &entries);
    assert_eq!(tau, 1.0);
    let accepted = committed.unwrap();
    let stepped: Vec<f64> = z.iter().zip(&d).map(|(z, d)| z + d).collect();
    assert_eq!(accepted.cell(0).independent_z(), stepped.as_slice());
    assert!(accepted.cell(0).dependent_z() >= 0.0);
}

/// Three cells of `z` holding `trace` of the dependent (heaviest) component, swept by `throughput`
/// cell volumes in one step of gas that has none of it, and produced from the far end. The face
/// transmissibility is raised so the sweep needs no large pressure gradient.
fn solve_trace_sweep(
    spec: &FluidSpecification,
    independent: &[f64],
    trace: f64,
    throughput: f64,
    check: impl FnOnce(&NewtonProblem<'_>, &CompositionalState),
) -> super::newton::NewtonReport {
    use super::wells::{CompositionalWell, WellControl};
    let sum: f64 = independent.iter().sum();
    let lean: Vec<f64> = independent.iter().map(|z| z / sum).collect();
    let z: Vec<f64> = lean.iter().map(|z| z * (1.0 - trace)).collect();
    let mut case = column(spec.clone(), 3, 200.0, &z);
    for face in &mut case.faces {
        face.geom_t *= 1000.0;
    }
    let rock = case.rock();
    let previous = case.previous();
    let total: f64 = previous[0].iter().sum();
    let dt_days = 30.0;
    let mut sources = case.zero_sources();
    for (source, z) in sources[0].iter_mut().zip(&lean) {
        *source = throughput * total / dt_days * z;
    }
    let wells = [CompositionalWell::single(
        "PROD",
        2,
        1.0e4,
        WellControl::Bhp { target_bar: 199.0 },
    )];
    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &wells,
        previous_moles: &previous,
        sources: &sources,
        dt_days,
        accepted_well_bhp: None,
    };
    let (outcome, report) = solve_newton(&problem, &case.state, NewtonOptions::default());
    let state = outcome.unwrap_or_else(|e| {
        panic!(
            "throughput {throughput}, trace {trace:e}: {e}; {:?}",
            report.residual_history
        )
    });
    check(&problem, &state);
    report
}

/// #273: a trace dependent component is converged once its balance is down to what `1 - sum(z)`
/// can hold. The test used to ask it for 1e-16 of the cell's moles, so the solve reached about
/// 1e-8 and hovered there until its budget ran out. The rounding grows with the throughput, so the
/// sweep covers 1 to 1000 cell volumes a step: an allowance fixed to the cell's moles fails the
/// larger ones.
#[test]
fn comp_newton_a_trace_dependent_component_does_not_hover_at_its_rounding_floor() {
    let ternary = pinned::ternary().unwrap();
    let spe3 = pinned::spe3().unwrap();
    let spe3_lean = &pinned::SPE3_COMPOSITION[..8];
    for shift in 0..3 {
        let c1 = 0.7 + 0.0137 * shift as f64;
        for throughput in [1.0, 10.0, 100.0, 1000.0] {
            for (spec, z) in [
                (&ternary, vec![1.0 - c1, c1]),
                (&spe3, {
                    let mut z = spe3_lean.to_vec();
                    z[2] = c1;
                    z
                }),
            ] {
                let report = solve_trace_sweep(spec, &z, 1e-9, throughput, |_, _| {});
                let history = &report.residual_history;
                let stalled = history.iter().filter(|r| **r > 1e-8 && **r < 1e-6).count();
                assert!(
                    stalled <= 1,
                    "throughput {throughput}, C1 {c1}: hovered above tolerance: {history:?}"
                );
            }
        }
    }
}

/// The allowance of #273 covers rounding and nothing else: moving ten times the allowance of the
/// dependent component into a converged cell, still under 1e-12 of its moles, is rejected.
#[test]
fn comp_newton_a_material_imbalance_in_a_trace_dependent_component_is_rejected() {
    use super::newton::assemble_for_test;
    let spec = pinned::ternary().unwrap();
    for throughput in [1.0, 100.0] {
        solve_trace_sweep(&spec, &[0.3, 0.7], 1e-9, throughput, |problem, state| {
            let bhp = vec![199.0];
            let tolerance = NewtonOptions::default().tolerance;
            let converged = assemble_for_test(problem, state, &bhp).unwrap();
            assert!(converged.scaled_residual_norm(problem.layout) <= tolerance);
            for cell in 0..3 {
                let allowance = converged.dependent_row_roundoff_moles(problem.layout, cell);
                let moles: f64 = problem.previous_moles[cell].iter().sum();
                assert!(
                    10.0 * allowance < 1e-12 * moles,
                    "{allowance:e} of {moles:e}"
                );

                let mut previous = problem.previous_moles.to_vec();
                previous[cell][2] -= 10.0 * allowance;
                let unbalanced = NewtonProblem {
                    previous_moles: &previous,
                    ..*problem
                };
                let norm = assemble_for_test(&unbalanced, state, &bhp)
                    .unwrap()
                    .scaled_residual_norm(problem.layout);
                assert!(norm > tolerance, "cell {cell}: {norm:e} was accepted");
            }
        });
    }
}

/// A dependent component that is not a trace is judged as before #273, and so is every other row.
#[test]
fn comp_newton_the_rounding_allowance_is_nothing_to_a_present_dependent_component() {
    use super::newton::assemble_for_test;
    let case = column(pinned::ternary().unwrap(), 2, 150.0, &[0.2, 0.5]);
    let rock = case.rock();
    let mut previous = case.previous();
    let sources = case.zero_sources();
    for row in 0..3 {
        let kept = previous[1][row];
        previous[1][row] *= 1.0 - 2e-8;
        let problem = NewtonProblem {
            spec: &case.spec,
            layout: &case.layout,
            rock,
            relperm: &relperm(),
            faces: &case.faces,
            wells: &[],
            previous_moles: &previous,
            sources: &sources,
            dt_days: 1.0,
            accepted_well_bhp: None,
        };
        let norm = assemble_for_test(&problem, &case.state, &[])
            .unwrap()
            .scaled_residual_norm(&case.layout);
        assert!((norm - 2e-8).abs() < 1e-13, "row {row}: {norm:e}");
        previous[1][row] = kept;
    }
}

/// #273: a row that is not a number, or whose rounding allowance is not finite, is unconverged. The
/// norm is a maximum and `f64::max` drops a NaN, so such a row used to count as zero.
#[test]
fn comp_newton_a_non_finite_row_never_reads_as_converged() {
    use super::newton::assemble_for_test;
    use super::wells::{CompositionalWell, WellControl};
    let case = column(pinned::ternary().unwrap(), 2, 150.0, &[0.2, 0.5]);
    let rock = case.rock();
    let previous = case.previous();
    let sources = case.zero_sources();
    let total: f64 = previous[0].iter().sum();
    let wells = [CompositionalWell::single(
        "PROD",
        1,
        10.0,
        WellControl::MolarRate {
            target_mol_per_day: -1e-6 * total,
            bhp_limit_bar: 50.0,
        },
    )];
    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock,
        relperm: &relperm(),
        faces: &case.faces,
        wells: &wells,
        previous_moles: &previous,
        sources: &sources,
        dt_days: 1.0,
        accepted_well_bhp: None,
    };
    let assembled = assemble_for_test(&problem, &case.state, &[149.0]).unwrap();
    assert_eq!(assembled.well_eliminations.len(), 1);
    assert!(assembled.scaled_residual_norm(&case.layout).is_finite());

    for row in 0..assembled.residual.len() {
        let mut broken = assembled.clone();
        broken.residual[row] = f64::NAN;
        let norm = broken.scaled_residual_norm(&case.layout);
        assert_eq!(norm, f64::INFINITY, "NaN residual in row {row}");
    }
    let n = case.layout.cell_block_size();
    let diagonal = assembled.jacobian.diagonal_position(0);
    for value in [f64::INFINITY, f64::NAN] {
        for column in 1..n {
            let mut broken = assembled.clone();
            broken.jacobian.block_mut(diagonal)[(n - 1) * n + column] = value;
            let norm = broken.scaled_residual_norm(&case.layout);
            assert_eq!(norm, f64::INFINITY, "{value} in column {column}");
        }
    }
    let mut broken = assembled.clone();
    broken.well_eliminations[0].residual = f64::NAN;
    assert_eq!(broken.scaled_residual_norm(&case.layout), f64::INFINITY);
}

/// A column starting at `p0` everywhere, produced by `wells` for `dt_days`, with its own fluid
/// injected into the first cell at `volumes_per_day` cell volumes (removed when negative).
fn solve_produced_column(
    spec: &FluidSpecification,
    cells: usize,
    p0: f64,
    z: &[f64],
    wells: &[super::wells::CompositionalWell],
    volumes_per_day: f64,
    dt_days: f64,
) -> (
    Result<CompositionalState, NewtonError>,
    super::newton::NewtonReport,
) {
    let mut volumes = vec![0.0; cells];
    volumes[0] = volumes_per_day;
    solve_sourced_column(spec, p0, z, wells, &volumes, dt_days)
}

/// [`solve_produced_column`] with a rate for each cell of the column.
fn solve_sourced_column(
    spec: &FluidSpecification,
    p0: f64,
    z: &[f64],
    wells: &[super::wells::CompositionalWell],
    volumes_per_day: &[f64],
    dt_days: f64,
) -> (
    Result<CompositionalState, NewtonError>,
    super::newton::NewtonReport,
) {
    let case = column(spec.clone(), volumes_per_day.len(), p0, z);
    let previous = case.previous();
    let mut sources = case.zero_sources();
    for ((source, moles), volumes) in sources.iter_mut().zip(&previous).zip(volumes_per_day) {
        for (source, moles) in source.iter_mut().zip(moles) {
            *source = volumes * moles;
        }
    }
    let problem = NewtonProblem {
        spec: &case.spec,
        layout: &case.layout,
        rock: case.rock(),
        relperm: &relperm(),
        faces: &case.faces,
        wells,
        previous_moles: &previous,
        sources: &sources,
        dt_days,
        accepted_well_bhp: None,
    };
    solve_newton(&problem, &case.state, NewtonOptions::default())
}

/// [`solve_produced_column`] with one producer in the last cell at a fixed BHP, and `cell_volumes`
/// injected over the step.
fn solve_bhp_producer(
    spec: &FluidSpecification,
    cells: usize,
    p0: f64,
    z: &[f64],
    (bhp_bar, well_index): (f64, f64),
    cell_volumes: f64,
    dt_days: f64,
) -> (
    Result<CompositionalState, NewtonError>,
    super::newton::NewtonReport,
) {
    let well = bhp_producer(bhp_bar, &[(cells - 1, well_index, 0.0)]);
    solve_produced_column(spec, cells, p0, z, &[well], cell_volumes / dt_days, dt_days)
}

/// A producer at a fixed BHP, with one completion per `(cell, well index, head offset)`.
fn bhp_producer(
    bhp_bar: f64,
    completions: &[(usize, f64, f64)],
) -> super::wells::CompositionalWell {
    use super::wells::{Completion, CompositionalWell, WellControl};
    CompositionalWell {
        completions: completions
            .iter()
            .map(|&(cell, well_index, head_offset_bar)| Completion {
                cell,
                well_index,
                head_offset_bar,
            })
            .collect(),
        ..CompositionalWell::single(
            "PROD",
            0,
            1.0,
            WellControl::Bhp {
                target_bar: bhp_bar,
            },
        )
    }
}

/// The SPE3 gas with a trace of its heaviest component, without its last fraction.
fn spe3_lean_gas() -> Vec<f64> {
    let lean = &pinned::SPE3_COMPOSITION[..8];
    let sum: f64 = lean.iter().sum();
    lean.iter().map(|z| z / sum * (1.0 - 1e-9)).collect()
}

/// #291: a producer that draws its cell down to its BHP within one step. Newton stepped to just
/// below the BHP, where the well is shut off and has no derivative, was sent back up by the
/// withdrawn gas, and alternated until its budget ran out. With a source it did so at every step
/// size, so no timestep cut could rescue it.
#[test]
fn comp_newton_a_producer_that_draws_its_cell_to_its_bhp_converges() {
    let spec = pinned::spe3().unwrap();
    let z = spe3_lean_gas();
    for (cells, bhp, well_index, cell_volumes, dt) in [
        (1, 150.0, 1.0e4, 0.0, 30.0),
        (3, 199.0, 1.0e5, 0.1, 30.0),
        (3, 199.0, 1.0e5, 1.0e-4, 0.03),
    ] {
        let label = format!("{cells} cells, {dt} d");
        let (outcome, report) =
            solve_bhp_producer(&spec, cells, 200.0, &z, (bhp, well_index), cell_volumes, dt);
        let state =
            outcome.unwrap_or_else(|e| panic!("{label}: {e}; {:?}", report.residual_history));
        assert!(
            report.iterations <= 12,
            "{label}: {:?}",
            report.residual_history
        );
        let drawdown = state.cell(cells - 1).pressure_bar - bhp;
        assert!(
            drawdown > 0.0 && drawdown < 1.0,
            "{label}: drawdown {drawdown}"
        );
        let produced: f64 = report.accepted_well_rates[0].iter().sum();
        assert!(produced < 0.0, "{label}: produced {produced}");
    }
}

/// #291: the issue's two tables, well index against step length and fluid against pressure. 22 of
/// their 48 entries used to run out of iterations.
#[test]
fn comp_newton_a_drawdown_to_the_bhp_converges_over_step_length_and_fluid() {
    let spe3 = pinned::spe3().unwrap();
    let lean = spe3_lean_gas();
    for well_index in [1.0, 10.0, 100.0, 1.0e4] {
        for dt in [30.0, 3.0, 0.3, 0.03, 0.003, 0.0003] {
            let (outcome, report) =
                solve_bhp_producer(&spe3, 1, 200.0, &lean, (150.0, well_index), 0.0, dt);
            outcome.unwrap_or_else(|e| {
                panic!(
                    "well index {well_index}, {dt} d: {e}; {:?}",
                    report.residual_history
                )
            });
        }
    }
    let trace = |z: &[f64]| z.iter().map(|z| z * (1.0 - 1e-9)).collect::<Vec<_>>();
    for (name, spec, z) in [
        ("ternary", pinned::ternary().unwrap(), trace(&[0.3, 0.7])),
        (
            "SPE5 light gas",
            pinned::spe5().unwrap(),
            trace(&[0.77, 0.20, 0.03, 0.0, 0.0]),
        ),
        ("SPE3 lean gas", spe3.clone(), lean.clone()),
        (
            "SPE3 gas",
            spe3.clone(),
            pinned::SPE3_COMPOSITION[..8].to_vec(),
        ),
    ] {
        for p0 in [100.0, 150.0, 200.0, 250.0, 300.0, 350.0] {
            let (outcome, report) =
                solve_bhp_producer(&spec, 1, p0, &z, (p0 - 50.0, 1.0e4), 0.0, 30.0);
            outcome.unwrap_or_else(|e| {
                panic!("{name} at {p0} bar: {e}; {:?}", report.residual_history)
            });
        }
    }
}

/// #291: the first time a step takes a cell back above its producer's BHP it is left alone. These
/// oil cells near their bubble point need that jump: stopped at the BHP on the first crossing, they
/// flip between liquid and two-phase until the budget runs out.
#[test]
fn comp_newton_the_first_crossing_back_above_the_bhp_is_not_stopped() {
    let spec = pinned::spe5().unwrap();
    let z = [0.4, 0.05, 0.1, 0.15, 0.2];
    for (well_index, dt) in [(1.0, 3.0), (1.0e4, 0.3)] {
        let (outcome, report) =
            solve_bhp_producer(&spec, 1, 120.0, &z, (40.0, well_index), 0.0, dt);
        outcome.unwrap_or_else(|e| {
            panic!(
                "well index {well_index}, {dt} d: {e}; {:?}",
                report.residual_history
            )
        });
        assert!(
            report.step_scale_history.iter().all(|tau| *tau == 1.0),
            "well index {well_index}, {dt} d: {:?}",
            report.step_scale_history
        );
    }
}

/// #291: stopping at the BHP does not hold a cell there. One whose sink takes it below the BHP ends
/// below it with the well shut off, whether it starts above the BHP, on it or below it.
#[test]
fn comp_newton_a_cell_that_belongs_below_the_bhp_still_shuts_its_producer_off() {
    let spec = pinned::spe3().unwrap();
    let z = spe3_lean_gas();
    for bhp in [150.0, 200.0, 210.0] {
        for well_index in [1.0, 1.0e4] {
            let (outcome, report) =
                solve_bhp_producer(&spec, 1, 200.0, &z, (bhp, well_index), -0.5, 30.0);
            let state = outcome.unwrap_or_else(|e| {
                panic!(
                    "BHP {bhp}, well index {well_index}: {e}; {:?}",
                    report.residual_history
                )
            });
            assert!(state.cell(0).pressure_bar < bhp);
            assert!(
                report.accepted_well_rates[0].iter().all(|q| *q == 0.0),
                "BHP {bhp}, well index {well_index}: {:?}",
                report.accepted_well_rates
            );
        }
    }
}

/// #291: a rate-controlled producer whose target its BHP limit cannot deliver runs at that limit,
/// and has the same shut-off there. These solves cycled between the two controls until their budget
/// ran out (#177); `comp_newton_rate_producer_sweep` found them.
#[test]
fn comp_newton_a_rate_producer_held_at_its_limit_does_not_cycle_across_its_shut_off() {
    for (p0, limit_fraction, target, dt) in [
        (100.0, 0.8, 0.2, 1.0),
        (100.0, 0.8, 0.5, 1.0),
        (200.0, 0.5, 0.1, 1.0),
        (200.0, 0.5, 0.2, 1.0),
        (200.0, 0.5, 0.2, 0.5),
        (200.0, 0.5, 0.5, 1.0),
        (200.0, 0.5, 0.5, 0.5),
        (200.0, 0.8, 0.05, 1.0),
        (200.0, 0.8, 0.1, 1.0),
        (200.0, 0.8, 0.2, 1.0),
        (200.0, 0.8, 0.2, 0.5),
        (200.0, 0.8, 0.5, 1.0),
        (200.0, 0.8, 0.5, 0.5),
    ] {
        let (outcome, report) = solve_rate_producer(
            p0,
            &[0.0, 0.3],
            10.0,
            target,
            limit_fraction * p0,
            dt,
            from_control_guess(),
            None,
        );
        let label = format!("{p0} bar, limit {limit_fraction}, target {target}, {dt} d");
        outcome.unwrap_or_else(|e| panic!("{label}: {e}; {:?}", report.residual_history));
        assert!(
            report.iterations <= 12,
            "{label}: {:?}",
            report.residual_history
        );
    }
}

/// #291: a producer with several completions reopens all of them at once. Stopped where the first
/// one reopens, the well flows from that completion with the others still shut off, which the well
/// model rejects as crossflow (PR #297 review).
#[test]
fn comp_newton_a_producer_with_several_completions_reopens_without_crossflow() {
    let spec = pinned::spe3().unwrap();
    let z = spe3_lean_gas();
    for (p0, bhp, well_index, cell_volumes) in [
        (196.26, 134.56, 17.1, 0.1),
        (196.26, 134.56, 17.1, 0.5),
        (200.0, 150.0, 100.0, 0.0),
        (200.0, 150.0, 100.0, 0.2),
    ] {
        for completions in [2, 3] {
            let open: Vec<_> = (0..completions).map(|k| (3 - k, well_index, 0.0)).collect();
            let well = bhp_producer(bhp, &open);
            let (outcome, report) =
                solve_produced_column(&spec, 4, p0, &z, &[well], cell_volumes / 30.0, 30.0);
            let state = outcome.unwrap_or_else(|e| {
                panic!(
                    "{completions} completions, BHP {bhp}, {cell_volumes} volumes: {e}; {:?}",
                    report.residual_history
                )
            });
            for (cell, _, _) in open {
                assert!(state.cell(cell).pressure_bar >= bhp);
            }
        }
    }
}

/// #291: stopping the step for one producer must not cut it where another has only partly reopened,
/// which is crossflow in that other well. Two producers of two completions each.
#[test]
fn comp_newton_stopping_for_one_producer_does_not_leave_another_in_crossflow() {
    let spec = pinned::ternary().unwrap();
    for (p0, far, near) in [
        (210.1, (200.4, 178.0), (185.2, 192.0)),
        (294.1, (223.1, 118.0), (272.5, 85.0)),
        (198.1, (176.0, 181.0), (169.4, 59.0)),
    ] {
        let wells = [(3, 2, far), (1, 0, near)].map(|(a, b, (bhp, well_index))| {
            bhp_producer(bhp, &[(a, well_index, 0.0), (b, well_index, 0.0)])
        });
        let (outcome, report) = solve_produced_column(&spec, 4, p0, &[0.3, 0.3], &wells, 0.0, 3.0);
        outcome.unwrap_or_else(|e| panic!("{p0} bar: {e}; {:?}", report.residual_history));
    }
}

/// #295: an injector whose BHP is below its cell pressure leaves the cell alone, over a step as in
/// one source evaluation. It used to draw the cell down to its BHP.
#[test]
fn comp_newton_an_injector_below_its_cell_pressure_changes_nothing() {
    let spec = pinned::ternary().unwrap();
    let z = [0.2, 0.5];
    for completions in [1, 2] {
        let open: Vec<_> = (0..completions).map(|k| (1 - k, 100.0, 0.0)).collect();
        let well = injecting(bhp_producer(140.0, &open), &z, 0.5);
        let (outcome, _) = solve_produced_column(&spec, 2, 150.0, &z, &[well], 0.0, 30.0);
        for cell in outcome.unwrap().cells() {
            assert_eq!(cell.pressure_bar, 150.0, "{completions} completions");
        }
    }
}

/// #295: an injector that fills its cell up to its BHP has a producer's corner. These steps
/// overshoot it, and each fails when the step is not stopped at the shut-off, or is stopped only
/// from the second reopening on, as a producer's is.
#[test]
fn comp_newton_an_injector_that_fills_its_cell_to_its_bhp_converges() {
    let ternary = pinned::ternary().unwrap();
    let spe5 = pinned::spe5().unwrap();
    let (light, oil) = (vec![0.3, 0.3], vec![0.4, 0.05, 0.1, 0.15, 0.2]);
    for (spec, z, cells, p0, bhp, well_index, lighter, withdrawn, dt) in [
        (&ternary, &light, 2, 120.0, 200.0, 1.0, 0.0, 0.2, 30.0),
        (&ternary, &light, 4, 120.0, 200.0, 30.0, 0.0, 0.05, 3.0),
        (&ternary, &light, 2, 120.0, 200.0, 1.0e3, 0.5, 0.0, 3.0),
        (&spe5, &oil, 2, 280.0, 360.0, 1.0, 0.5, 0.2, 30.0),
    ] {
        let well = injecting(
            bhp_producer(bhp, &[(cells - 1, well_index, 0.0)]),
            z,
            lighter,
        );
        let (outcome, report) =
            solve_produced_column(spec, cells, p0, z, &[well], -withdrawn / 30.0, dt);
        let label = format!("{cells} cells, {p0} bar, well index {well_index}, {dt} d");
        let state =
            outcome.unwrap_or_else(|e| panic!("{label}: {e}; {:?}", report.residual_history));
        let filled = state.cell(cells - 1).pressure_bar;
        assert!(filled > p0 && filled <= bhp, "{label}: {filled} bar");
    }
}

/// #295: injectors that open at different points of one step do not each cost an iteration, which
/// would use up the budget from about 17 of them on. One cell per injector, all withdrawn alike,
/// and each injector's BHP a little below the last one's.
#[test]
fn comp_newton_many_injectors_opening_in_one_step_converge() {
    let (spec, z) = (pinned::ternary().unwrap(), [0.3, 0.3]);
    for (count, gap, withdrawn, dt) in [
        (8, 0.05, 0.1, 30.0),
        (24, 0.05, 0.1, 30.0),
        (32, 0.05, 0.1, 30.0),
        (24, 0.2, 0.05, 3.0),
    ] {
        let (outcome, report) =
            solve_staggered_injectors(&spec, &z, count, gap, 1.0, withdrawn, dt);
        let label = format!("{count} injectors {gap} bar apart, {dt} d");
        let state = outcome.unwrap_or_else(|e| panic!("{label}: {e}"));
        assert!(report.iterations <= 10, "{label}: {}", report.iterations);
        for (cell, state) in state.cells().iter().enumerate() {
            let bhp = 199.0 - gap * cell as f64;
            assert!(
                state.pressure_bar < bhp,
                "{label}: injector {cell} is closed"
            );
        }
    }
}

/// #295: two injectors whose BHPs are far apart. The first stop of a solve has to be at the first
/// one to open: with it at the last, these run out of iterations.
#[test]
fn comp_newton_two_injectors_far_apart_converge() {
    let (spec, z) = (pinned::ternary().unwrap(), [0.3, 0.3]);
    for (first, second, well_index) in [(160.0, 230.0, 20.0), (230.0, 160.0, 100.0)] {
        let wells = [(0, second), (1, first)]
            .map(|(cell, bhp)| injecting(bhp_producer(bhp, &[(cell, well_index, 0.0)]), &z, 0.0));
        let (outcome, report) = solve_produced_column(&spec, 2, 150.0, &z, &wells, 0.0, 30.0);
        outcome.unwrap_or_else(|e| panic!("{first} and {second} bar: {e}"));
        assert!(report.iterations <= 10, "{}", report.iterations);
    }
}

/// `count` injectors of the cells' own fluid, one per cell of a column at 200 bar, with BHPs from
/// 199 bar down in steps of `gap`. `withdrawn` cell volumes leave every cell over the step.
fn solve_staggered_injectors(
    spec: &FluidSpecification,
    z: &[f64],
    count: usize,
    gap: f64,
    well_index: f64,
    withdrawn: f64,
    dt: f64,
) -> (
    Result<CompositionalState, NewtonError>,
    super::newton::NewtonReport,
) {
    let wells: Vec<_> = (0..count)
        .map(|cell| {
            let well = bhp_producer(199.0 - gap * cell as f64, &[(cell, well_index, 0.0)]);
            injecting(well, z, 0.0)
        })
        .collect();
    solve_sourced_column(spec, 200.0, z, &wells, &vec![-withdrawn / dt; count], dt)
}

/// #295: a rate producer that carries an injection stream still produces when it is held at its
/// limit, where BHP control would read the stream as the direction.
#[test]
fn comp_newton_a_well_held_at_its_limit_keeps_its_direction() {
    use super::newton::wells_held_at_limit;
    use super::wells::WellControl;
    let mut producer = injecting(bhp_producer(100.0, &[(0, 1.0, 0.0)]), &[0.2, 0.5], 0.0);
    let mut injector = producer.clone();
    for (well, target_mol_per_day) in [(&mut producer, -1.0), (&mut injector, 1.0)] {
        well.control = WellControl::MolarRate {
            target_mol_per_day,
            bhp_limit_bar: 90.0,
        };
    }
    let held = wells_held_at_limit(&[producer, injector], &[true, true]);
    for (well, injects) in held.iter().zip([false, true]) {
        assert_eq!(well.control, WellControl::Bhp { target_bar: 90.0 });
        assert_eq!(well.injects(), injects);
    }
}

/// Counts for [`comp_newton_producer_shut_off_survey`]: single solves by outcome, and what the
/// timestep ladder makes of the same steps.
#[derive(Default)]
struct ShutOffSurvey {
    outcomes: std::collections::BTreeMap<&'static str, usize>,
    steps: usize,
    exhausted: usize,
    ladder_iterations: usize,
}

impl ShutOffSurvey {
    /// Solve one step of `dt`, and again at half the step while it fails, up to ten attempts.
    fn add(
        &mut self,
        dt: f64,
        solve: impl Fn(
            f64,
        ) -> (
            Result<CompositionalState, NewtonError>,
            super::newton::NewtonReport,
        ),
    ) {
        self.steps += 1;
        for attempt in 0..10 {
            let (outcome, report) =
                super::linear::shadow::without(|| solve(dt / f64::powi(2.0, attempt)));
            self.ladder_iterations += report.iterations;
            let key = match &outcome {
                Ok(_) => "converged",
                Err(NewtonError::NotConverged { .. }) => "not converged",
                Err(NewtonError::Assembly(e)) if e.to_string().contains("cross-flow") => {
                    "crossflow"
                }
                Err(_) => "other",
            };
            if attempt == 0 {
                *self.outcomes.entry(key).or_default() += 1;
            }
            if let Ok(state) = &outcome {
                if attempt == 0 && std::env::var_os("SHUT_OFF_STATES").is_some() {
                    let pressures: Vec<f64> =
                        state.cells().iter().map(|c| c.pressure_bar).collect();
                    println!("state {} {pressures:?}", self.steps);
                }
                return;
            }
        }
        self.exhausted += 1;
    }

    fn print(&self, name: &str) {
        println!(
            "{name}: {} steps, first attempts {:?}, {} exhaust the ladder, {} iterations",
            self.steps, self.outcomes, self.exhausted, self.ladder_iterations
        );
    }
}

/// #291: how often a producer that draws its cells towards its BHP fails, over a grid of
/// single-completion producers and over seeded random wells of several shapes. Prints counts and
/// asserts nothing. With `SHUT_OFF_STATES` set it also prints the cell pressures of every first
/// attempt that converged, to compare two revisions. The record in
/// `docs/COMPOSITIONAL_VALIDATION.md` (*C10 / #291*) says how to run it on the code before #291.
#[test]
#[ignore]
fn comp_newton_producer_shut_off_survey() {
    survey_shut_offs(1.0, [1.0, 100.0, 1.0e4], 1.0, |_, well| well);
}

/// #295: the same for injectors that fill their cells up to their BHP while the cells' own fluid is
/// withdrawn. Each case is solved with that fluid as the stream, and with an even mix of it and the
/// first component. *C10 / #295* in `docs/COMPOSITIONAL_VALIDATION.md` has the record.
#[test]
#[ignore]
fn comp_newton_injector_shut_off_survey() {
    for lighter in [0.0, 0.5] {
        println!("stream: the cells' fluid with {lighter} of the first component mixed in");
        survey_shut_offs(-1.0, [1.0, 30.0, 1.0e3], 0.1, |z, well| {
            injecting(well, z, lighter)
        });
    }
}

/// #295: the same counts for many injectors that open at different points of one step
/// ([`solve_staggered_injectors`]).
#[test]
#[ignore]
fn comp_newton_staggered_injector_survey() {
    let ternary = (pinned::ternary().unwrap(), vec![0.3, 0.3]);
    let spe5 = (pinned::spe5().unwrap(), vec![0.4, 0.05, 0.1, 0.15, 0.2]);
    for count in [2, 4, 8, 16, 24, 32] {
        let mut survey = ShutOffSurvey::default();
        for (spec, z) in [&ternary, &spe5] {
            for gap in [0.01, 0.05, 0.2, 1.0] {
                for well_index in [1.0, 30.0, 1.0e3] {
                    for volumes in [0.02, 0.05, 0.1, 0.2] {
                        for dt in [30.0, 3.0, 0.3] {
                            survey.add(dt, |step| {
                                let volumes = volumes * step / dt;
                                solve_staggered_injectors(
                                    spec, z, count, gap, well_index, volumes, step,
                                )
                            });
                        }
                    }
                }
            }
        }
        survey.print(&format!("{count} staggered injectors"));
    }
}

/// `well` injecting the full composition of the independent fractions `z`, with a share `lighter`
/// of the first component mixed in.
fn injecting(
    well: super::wells::CompositionalWell,
    z: &[f64],
    lighter: f64,
) -> super::wells::CompositionalWell {
    let mut stream = z.to_vec();
    stream.push(1.0 - z.iter().sum::<f64>());
    stream.iter_mut().for_each(|x| *x *= 1.0 - lighter);
    stream[0] += lighter;
    super::wells::CompositionalWell {
        injection: Some(super::wells::InjectedFluid::Hydrocarbon(stream)),
        ..well
    }
}

/// The survey behind the two tests above. `side` is `1` for producers and `-1` for injectors: it
/// turns every drawdown and every volume put into the first cell around. `volumes_scale` scales
/// those volumes, and `dress` makes the surveyed well of a [`bhp_producer`].
fn survey_shut_offs(
    side: f64,
    well_indices: [f64; 3],
    volumes_scale: f64,
    dress: impl Fn(&[f64], super::wells::CompositionalWell) -> super::wells::CompositionalWell,
) {
    let fluids = [
        (pinned::ternary().unwrap(), vec![0.3, 0.3]),
        (pinned::ternary().unwrap(), vec![0.1, 0.8]),
        (pinned::spe5().unwrap(), vec![0.73, 0.19, 0.03, 0.02, 0.02]),
        (pinned::spe5().unwrap(), vec![0.4, 0.05, 0.1, 0.15, 0.2]),
        (pinned::spe3().unwrap(), spe3_lean_gas()),
    ];
    let solve = |spec: &FluidSpecification,
                 cells: usize,
                 p0: f64,
                 z: &[f64],
                 wells: &[super::wells::CompositionalWell],
                 volumes: f64,
                 dt: f64| {
        let volumes_per_day = side * volumes_scale * volumes / 30.0;
        solve_produced_column(spec, cells, p0, z, wells, volumes_per_day, dt)
    };

    let mut grid = ShutOffSurvey::default();
    for cells in [1, 2, 4] {
        for (spec, z) in &fluids {
            for p0 in [120.0, 200.0, 280.0] {
                for drawdown in [-5.0, 1.0, 20.0, 80.0] {
                    for well_index in well_indices {
                        for volumes in [0.0, 0.2, 2.0] {
                            for dt in [30.0, 3.0, 0.3] {
                                let bhp = p0 - side * drawdown;
                                let well =
                                    dress(z, bhp_producer(bhp, &[(cells - 1, well_index, 0.0)]));
                                let wells = std::slice::from_ref(&well);
                                grid.add(dt, |dt| solve(spec, cells, p0, z, wells, volumes, dt));
                            }
                        }
                    }
                }
            }
        }
    }
    grid.print("one completion, grid");

    // A fixed linear congruential sequence, and `crate::math` for the exponential: the same cases
    // on every machine and revision.
    let mut seed = 291_u64;
    let mut uniform = |lo: f64, hi: f64| {
        seed = seed
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        lo + (hi - lo) * ((seed >> 11) as f64 / (1_u64 << 53) as f64)
    };
    for (name, cells, wells, completions, head) in [
        ("two wells", 4, 2, 1, 0.0),
        ("two completions", 4, 1, 2, 0.0),
        ("three completions", 4, 1, 3, 0.0),
        ("three completions, head", 4, 1, 3, 0.1),
        ("two wells, two completions", 4, 2, 2, 0.0),
    ] {
        let mut survey = ShutOffSurvey::default();
        for case in 0..400 {
            let (spec, z) = &fluids[case % fluids.len()];
            let p0 = uniform(100.0, 300.0);
            let wells: Vec<_> = (0..wells)
                .map(|well| {
                    let well_index = 10.0 * crate::math::exp(uniform(0.0, 3.0));
                    let bhp = p0 - side * uniform(1.0, 0.5 * p0);
                    let completions: Vec<_> = (0..completions)
                        .map(|k: usize| {
                            (
                                cells - 1 - completions * well - k,
                                well_index,
                                -head * k as f64,
                            )
                        })
                        .collect();
                    dress(z, bhp_producer(bhp, &completions))
                })
                .collect();
            let volumes = if case % 2 == 0 {
                0.0
            } else {
                uniform(0.0, 2.0)
            };
            let dt = if uniform(0.0, 1.0) < 0.5 { 30.0 } else { 3.0 };
            survey.add(dt, |dt| solve(spec, cells, p0, z, &wells, volumes, dt));
        }
        survey.print(name);
    }
}
