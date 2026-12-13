//! Rate targets near zero (#208, `comp_well_*`).
//!
//! The fixture is the issue's: SPE5 Case 1's payload cut to one cell holding its producer, with
//! the producer's own surface-liquid control and 68.9476 bar limit. Before #208 a zero target ran
//! the well at full capacity on its limit, and a feasible −0.001 m³/day target delivered about 34
//! times that, because the control hysteresis was floored at one rate unit. The policy now: a zero
//! target is refused at the configuration and schedule boundary with the instruction to use the
//! explicit `shut-in` control (`docs/COMPOSITIONAL_WELL_DESIGN.md`, *Control switching and
//! hysteresis*), and any nonzero feasible target is met within the rate equation's tolerance.

use super::api::{
    ActiveWellControl, CaseConfig, CompletionConfig, CompositionalCase, ConfigError, Snapshot,
    StepOutcome, SurfacePhaseConfig, WellChangeConfig, WellConfig, WellControlConfig,
    WellEventConfig,
};
use super::newton::NewtonOptions;

/// The SPE5 producer's BHP limit [bar].
const LIMIT_BAR: f64 = 68.9476;
/// The issue's step [day].
const DT: f64 = 0.01;
/// The issue's small well index: the limit delivers a few hundredths of a m³/day.
const SMALL_WELL_INDEX: f64 = 5e-5;
/// The Newton tolerance on a rate row, `|achieved − target| / max(|target|, 1)`
/// (`newton::NewtonOptions::default().tolerance`).
const RATE_TOLERANCE: f64 = 1e-8;

fn spe5() -> CaseConfig {
    serde_json::from_str(include_str!(
        "../../../../../opm/compositional/spe5/case.json"
    ))
    .unwrap()
}

/// SPE5's producer alone in one cell, under `control`.
fn single_cell(control: WellControlConfig, well_index: f64) -> CaseConfig {
    let mut config = spe5();
    config.grid.cells = 1;
    config.grid.box_grid = None;
    config.initial_pressure_gradient_bar_per_m = None;
    config.schedule.clear();
    let mut producer: WellConfig = config.wells[0].clone();
    assert_eq!(producer.id, "PROD");
    producer.control = control;
    producer.completions = vec![CompletionConfig {
        cell: 0,
        well_index,
        head_offset_bar: 0.0,
    }];
    config.wells = vec![producer];
    config
}

fn liquid(target_m3_per_day: f64) -> WellControlConfig {
    WellControlConfig::SurfaceRate {
        target_m3_per_day,
        phase: SurfacePhaseConfig::Liquid,
        bhp_limit_bar: LIMIT_BAR,
    }
}

fn molar(target_moles_per_day: f64) -> WellControlConfig {
    WellControlConfig::MolarRate {
        target_moles_per_day,
        bhp_limit_bar: LIMIT_BAR,
    }
}

fn event(time_days: f64, control: WellControlConfig) -> WellEventConfig {
    WellEventConfig {
        time_days,
        well: "PROD".to_string(),
        change: WellChangeConfig {
            control: Some(control),
            injection: None,
        },
    }
}

/// The producer's separator-liquid volume so far [m³], signed (negative produces).
fn liquid_volume(snapshot: &Snapshot) -> f64 {
    snapshot.cumulative_well_surface_volumes.as_ref().unwrap()[0].liquid_m3
}

/// The producer's total molar throughput so far [mol], water included, signed.
fn total_moles(snapshot: &Snapshot) -> f64 {
    snapshot.cumulative_well_moles[0].iter().sum()
}

/// Run one accepted `DT` step and return its public outcome and the snapshots on either side.
fn one_step(config: CaseConfig) -> (StepOutcome, Snapshot, Snapshot) {
    let mut case = CompositionalCase::new(config).unwrap();
    let before = case.snapshot();
    let outcome = case.step(DT);
    assert_eq!(outcome.accepted_dt_days, Some(DT), "{outcome:?}");
    assert_eq!(outcome.well_controls.len(), 1, "{outcome:?}");
    let after = case.snapshot();
    (outcome, before, after)
}

/// The same single cell shrunk to a 0.3 m cube, 0.0081 m³ of pore volume.
///
/// The closure check can only be as tight as the Newton solve promises: each component's balance
/// to `tolerance` (1e-8) of what the cell holds. A small rate in SPE5's 42 000 m³ cell moves less
/// than that, so the check could not tell a correct step from one that never updated the grid
/// (PR #214 review). In this cell the same rates move over a hundred times the bound.
fn tiny(mut config: CaseConfig) -> CaseConfig {
    config.grid.dx_m = 0.3;
    config.grid.dy_m = 0.3;
    config.grid.dz_m = 0.3;
    config
}

/// What the limit delivers over `DT` with the well on BHP control there, per day: the liquid
/// rate [m³/day] and the total molar rate [mol/day]. `case` builds the fixture for a control.
fn capacity(case: impl Fn(WellControlConfig) -> CaseConfig) -> (f64, f64) {
    let (_, _, after) = one_step(case(WellControlConfig::Bhp {
        target_bar: LIMIT_BAR,
    }));
    (liquid_volume(&after) / DT, total_moles(&after) / DT)
}

/// The hydrocarbon and water inventory the grid holds, per component [mol].
fn grid_moles(snapshot: &Snapshot) -> Vec<f64> {
    let mut moles = snapshot.inventory.clone();
    if let Some(water) = &snapshot.water {
        moles.push(water.inventory_moles);
    }
    moles
}

/// What the Newton solve guarantees for one component's balance over `steps` accepted steps
/// [mol]: its scaled residual is below `tolerance`, and a row is scaled by the component's
/// previous inventory (`newton::NewtonOptions`). The well ledger is the accepted rate times `dt`,
/// not a difference of inventories, so the grid and the ledger agree to this and no better.
fn closure_bound(start: f64, steps: usize) -> f64 {
    steps as f64 * NewtonOptions::default().tolerance * start.abs()
}

/// Every component the well moved is the grid's change, within what the solve guarantees.
fn assert_closes(before: &Snapshot, after: &Snapshot, steps: usize) {
    let (start, end) = (grid_moles(before), grid_moles(after));
    let well = &after.cumulative_well_moles[0];
    assert_eq!(well.len(), start.len());
    for i in 0..start.len() {
        let expected = start[i] + well[i];
        assert!(
            (end[i] - expected).abs() <= closure_bound(start[i], steps),
            "component {i}: grid {} against {expected}",
            end[i]
        );
    }
}

/// The closure check above would fail if the grid had not changed: every hydrocarbon component
/// moved at least a hundred times its bound. Water is left out; it is immobile in this cell.
fn assert_closure_detects_a_missing_update(before: &Snapshot, after: &Snapshot, steps: usize) {
    let well = &after.cumulative_well_moles[0];
    for (i, start) in before.inventory.iter().enumerate() {
        assert!(
            well[i].abs() >= 100.0 * closure_bound(*start, steps),
            "component {i} moved {} against a closure bound of {}",
            well[i],
            closure_bound(*start, steps)
        );
    }
}

/// **The first fixture.** An exactly zero target — either sign of zero, surface or molar, base
/// or scheduled — is refused, and the reason names the control that does close a well.
#[test]
fn comp_well_a_zero_rate_target_is_refused_with_the_shut_in_instruction() {
    let refused = |config: CaseConfig, field: &str| match CompositionalCase::new(config) {
        Err(ConfigError::OutOfRange {
            field: got,
            value,
            reason,
        }) => {
            assert_eq!(got, field);
            assert_eq!(value, 0.0);
            assert!(reason.contains("shut-in"), "{reason}");
        }
        other => panic!("{field}: expected a refusal, got {:?}", other.map(|_| ())),
    };
    for (control, unit) in [
        (liquid(0.0), "target_m3_per_day"),
        (liquid(-0.0), "target_m3_per_day"),
        (molar(0.0), "target_moles_per_day"),
        (molar(-0.0), "target_moles_per_day"),
    ] {
        refused(
            single_cell(control.clone(), 1.0),
            &format!("wells[PROD].control.{unit}"),
        );
        let mut scheduled = single_cell(liquid(-1.0), 1.0);
        scheduled.schedule = vec![event(DT, control)];
        refused(scheduled, &format!("schedule[0].control.{unit}"));
    }
}

/// Small targets of either sign pass the same boundary, base and scheduled.
#[test]
fn comp_well_small_rate_targets_of_either_sign_are_accepted() {
    for control in [liquid(-1e-3), liquid(1e-3), molar(-1e-3), molar(1e-3)] {
        let mut config = single_cell(control.clone(), 1.0);
        config.wells[0].injection_composition = Some(vec![0.77, 0.2, 0.03, 0.0, 0.0, 0.0]);
        assert!(config.validate().is_ok(), "{control:?}");
        config.schedule = vec![event(DT, control.clone())];
        assert!(config.validate().is_ok(), "scheduled {control:?}");
    }
}

/// **The second fixture.** A −0.001 m³/day liquid target that the limit can deliver many times
/// over runs on its rate equation, meets the target within the rate tolerance, and integrates to
/// target × dt. The well's component ledger closes against the grid.
#[test]
fn comp_well_a_small_feasible_surface_target_is_met_not_overdelivered() {
    let target = -1e-3;
    let case = |control| tiny(single_cell(control, SMALL_WELL_INDEX));
    let (capacity_liquid, _) = capacity(case);
    // Feasible outside the 5% band, and inside the band the old one-unit floor made: before #208
    // this target was run on its limit and delivered `capacity_liquid`.
    assert!(
        capacity_liquid < 1.05 * target,
        "capacity {capacity_liquid}"
    );
    assert!(
        capacity_liquid > target - 0.05,
        "capacity {capacity_liquid}"
    );

    let (outcome, before, after) = one_step(case(liquid(target)));
    let control = outcome.well_controls[0];
    assert_eq!(control.active, ActiveWellControl::Rate);
    assert!(control.bhp_bar > LIMIT_BAR, "BHP {}", control.bhp_bar);
    assert_eq!(after.well_bhp_bar, vec![control.bhp_bar]);

    let rate = after.well_surface_rates.as_ref().unwrap()[0].liquid_m3_per_day;
    assert!(
        (rate - target).abs() <= RATE_TOLERANCE,
        "liquid rate {rate} against {target}"
    );
    assert!(
        (liquid_volume(&after) - target * DT).abs() <= RATE_TOLERANCE * DT,
        "liquid volume {} against {}",
        liquid_volume(&after),
        target * DT
    );
    assert_closes(&before, &after, 1);
    assert_closure_detects_a_missing_update(&before, &after, 1);
}

/// The same for a molar target below one mol/day, a third of what the limit delivers.
#[test]
fn comp_well_a_small_feasible_molar_target_is_met_not_overdelivered() {
    // Small enough that the limit's capacity is a fraction of one mol/day.
    let well_index = SMALL_WELL_INDEX * 1e-4;
    let case = |control| tiny(single_cell(control, well_index));
    let (_, capacity_moles) = capacity(case);
    let target = capacity_moles / 3.0;
    assert!(
        capacity_moles > target - 0.05,
        "the fixture no longer exercises the old floor: capacity {capacity_moles}"
    );

    let (outcome, before, after) = one_step(case(molar(target)));
    let control = outcome.well_controls[0];
    assert_eq!(control.active, ActiveWellControl::Rate);
    assert!(control.bhp_bar > LIMIT_BAR, "BHP {}", control.bhp_bar);
    let achieved = total_moles(&after) / DT;
    assert!(
        (achieved - target).abs() <= RATE_TOLERANCE,
        "molar rate {achieved} against {target}"
    );
    assert_closes(&before, &after, 1);
    assert_closure_detects_a_missing_update(&before, &after, 1);
}

/// A target beyond what the limit can deliver runs on the limit and reports the rate the limit
/// achieved, not the target, with `bhp-limit` as its active control in the public step outcome
/// that the WASM binding returns.
#[test]
fn comp_well_a_capacity_limited_target_reports_the_limit_and_its_achieved_rate() {
    let (capacity_liquid, _) = capacity(|control| single_cell(control, SMALL_WELL_INDEX));
    let target = 10.0 * capacity_liquid;
    let (outcome, before, after) = one_step(single_cell(liquid(target), SMALL_WELL_INDEX));
    let control = outcome.well_controls[0];
    assert_eq!(control.active, ActiveWellControl::BhpLimit, "{outcome:?}");
    assert_eq!(control.bhp_bar, LIMIT_BAR);
    assert_eq!(after.well_bhp_bar, vec![LIMIT_BAR]);

    let rate = after.well_surface_rates.as_ref().unwrap()[0].liquid_m3_per_day;
    assert!(
        (rate - capacity_liquid).abs() <= 1e-9 * capacity_liquid.abs(),
        "reported {rate}, the limit delivers {capacity_liquid}"
    );
    assert!(rate > target);
    assert_closes(&before, &after, 1);
}

/// Shut in by a scheduled event and reopened onto the same small target: no flow while shut,
/// and the target again once open.
#[test]
fn comp_well_a_small_target_survives_a_shut_in_and_reopen() {
    let target = -1e-3;
    let mut config = single_cell(liquid(target), SMALL_WELL_INDEX);
    config.schedule = vec![
        event(DT, WellControlConfig::ShutIn),
        event(2.0 * DT, liquid(target)),
    ];
    let mut case = CompositionalCase::new(config).unwrap();
    let start = case.snapshot();

    let mut volumes = Vec::new();
    for step in 0..3 {
        let outcome = case.step(DT);
        assert_eq!(
            outcome.accepted_dt_days,
            Some(DT),
            "step {step}: {outcome:?}"
        );
        volumes.push(liquid_volume(&case.snapshot()));
        let control = outcome.well_controls[0];
        if step == 1 {
            // Shut in over the whole step: nothing moves.
            assert_eq!(volumes[1], volumes[0], "a shut-in well produced");
            assert_eq!(control.active, ActiveWellControl::ShutIn);
            assert_eq!(control.bhp_bar, 0.0);
        } else {
            let produced = volumes[step] - if step == 0 { 0.0 } else { volumes[1] };
            assert!(
                (produced - target * DT).abs() <= RATE_TOLERANCE * DT,
                "step {step}: produced {produced} against {}",
                target * DT
            );
            // Step 0 ends on the shut-in event, which does not rewrite what the step ran.
            assert_eq!(control.active, ActiveWellControl::Rate, "step {step}");
            assert!(
                control.bhp_bar > LIMIT_BAR,
                "step {step}: BHP {}",
                control.bhp_bar
            );
        }
    }
    let end = case.snapshot();
    assert_eq!(
        end.well_bhp_bar[0],
        case.accepted_well_controls()[0].bhp_bar
    );
    assert_closes(&start, &end, 3);
}

/// A small target on a two-completion producer whose connection pressures straddle the control's
/// first BHP guess (PR #214 review). The cells start at SPE5's 274.54 bar, the second completion
/// is 5 bar deeper, and the limit is 269 bar: the guess, halfway between the limit and the mean
/// connection pressure, is 270.52 bar, above the deeper completion's 269.54. Started there the
/// deeper completion cross-flows and every retry fails, because a retry starts from the same
/// guess. The target is what a fixed 269.25 bar delivers over the same step, so the accepted
/// solve must land on 269.25 bar with both completions producing.
#[test]
fn comp_well_a_two_completion_small_target_starts_on_the_flowing_side() {
    let limit_bar = 269.0;
    let fixed_bar = 269.25;
    let two_completions = |control: WellControlConfig| {
        let mut config = single_cell(control, 1e-3);
        config.grid.cells = 2;
        config.wells[0].completions = vec![
            CompletionConfig {
                cell: 0,
                well_index: 1e-3,
                head_offset_bar: 0.0,
            },
            CompletionConfig {
                cell: 1,
                well_index: 1e-3,
                head_offset_bar: 5.0,
            },
        ];
        config
    };
    let (_, _, fixed) = one_step(two_completions(WellControlConfig::Bhp {
        target_bar: fixed_bar,
    }));
    let target = liquid_volume(&fixed) / DT;
    assert!(target < 0.0 && target > -1.0, "target {target}");
    // Both completions produce at the fixed BHP: `p_cell - (bhp + head)` is positive at each.
    for (cell, head) in [(0, 0.0), (1, 5.0)] {
        assert!(
            fixed.pressure[cell] - (fixed_bar + head) > 0.0,
            "cell {cell}"
        );
    }

    let (outcome, before, after) = one_step(two_completions(WellControlConfig::SurfaceRate {
        target_m3_per_day: target,
        phase: SurfacePhaseConfig::Liquid,
        bhp_limit_bar: limit_bar,
    }));
    let control = outcome.well_controls[0];
    assert_eq!(control.active, ActiveWellControl::Rate);
    assert!(
        (control.bhp_bar - fixed_bar).abs() < 1e-4,
        "BHP {} against the fixed run's {fixed_bar}",
        control.bhp_bar
    );
    let rate = after.well_surface_rates.as_ref().unwrap()[0].liquid_m3_per_day;
    assert!(
        (rate - target).abs() <= RATE_TOLERANCE,
        "liquid rate {rate} against {target}"
    );
    assert_closes(&before, &after, 1);
}

/// A checkpoint whose embedded configuration still holds a zero target, as one written before
/// #208 could, is refused on restore even when a later event replaced that control. The documented
/// remedy, `shut-in` in its place, restores (`docs/COMPOSITIONAL_WELL_DESIGN.md`, *Checkpoint
/// compatibility*).
#[test]
fn comp_well_a_checkpoint_holding_a_zero_target_is_refused_until_it_says_shut_in() {
    let mut config = single_cell(liquid(-1e-3), SMALL_WELL_INDEX);
    config.schedule = vec![
        event(DT, liquid(-2e-3)),
        event(2.0 * DT, WellControlConfig::ShutIn),
    ];
    let mut case = CompositionalCase::new(config).unwrap();
    for _ in 0..3 {
        assert!(case.step(DT).succeeded());
    }
    let mut legacy = case.checkpoint();
    legacy.config.schedule[0] = event(DT, liquid(0.0));
    match CompositionalCase::restore(&legacy) {
        Err(ConfigError::OutOfRange { field, .. }) => {
            assert_eq!(field, "schedule[0].control.target_m3_per_day")
        }
        other => panic!("expected a refusal, got {:?}", other.map(|_| ())),
    }
    legacy.config.schedule[0] = event(DT, WellControlConfig::ShutIn);
    let restored = CompositionalCase::restore(&legacy).unwrap();
    assert_eq!(restored.time_days(), case.time_days());
    assert_eq!(restored.snapshot().well_bhp_bar, vec![0.0]);
    assert_eq!(
        restored.snapshot().cumulative_well_moles,
        case.snapshot().cumulative_well_moles
    );
}

/// The same remedy when the zero target was the control **in force** at the checkpoint (PR #214
/// review). Before #208 such a well ran on its limit, so its checkpoint carries the limit as its
/// flowing BHP. Once the control says `shut-in`, the restored snapshot reports no flowing BHP,
/// as a well shut in by an event does, while the production the well already made stays in its
/// ledger, and the next step moves nothing.
#[test]
fn comp_well_a_checkpoint_with_a_zero_target_in_force_restores_shut_in_without_flowing_bhp() {
    // A pre-#208 zero target ran at the limit: a capacity-limited target reproduces that state.
    let mut case = CompositionalCase::new(single_cell(liquid(-1e3), SMALL_WELL_INDEX)).unwrap();
    for _ in 0..2 {
        let outcome = case.step(DT);
        assert_eq!(outcome.well_controls[0].active, ActiveWellControl::BhpLimit);
    }
    let mut legacy = case.checkpoint();
    assert_eq!(legacy.well_bhp_bar, vec![LIMIT_BAR]);
    legacy.config.wells[0].control = liquid(0.0);
    assert!(CompositionalCase::restore(&legacy).is_err());

    legacy.config.wells[0].control = WellControlConfig::ShutIn;
    let mut restored = CompositionalCase::restore(&legacy).unwrap();
    let snapshot = restored.snapshot();
    assert_eq!(
        snapshot.well_bhp_bar,
        vec![0.0],
        "a shut-in well reports a flowing BHP"
    );
    let produced = case.snapshot();
    assert_eq!(
        snapshot.cumulative_well_moles,
        produced.cumulative_well_moles
    );
    assert_eq!(
        snapshot.cumulative_well_surface_volumes,
        produced.cumulative_well_surface_volumes
    );
    assert!(total_moles(&snapshot) < 0.0);

    let outcome = restored.step(DT);
    assert_eq!(outcome.well_controls[0].active, ActiveWellControl::ShutIn);
    let after = restored.snapshot();
    assert_eq!(after.cumulative_well_moles, produced.cumulative_well_moles);
    assert_eq!(after.well_bhp_bar, vec![0.0]);
}
