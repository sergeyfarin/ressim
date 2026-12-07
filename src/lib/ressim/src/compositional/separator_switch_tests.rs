//! #96: a case's separator train switches once, when its datum pressure falls below a declared
//! limit (`comp_spe3_separator_switch_*`).
//!
//! The case is the authored SPE3 payload (`opm/compositional/spe3/case.json`) cut down to a
//! 2 x 1 x 2 box: the same fluid, rock tables, water, initial datum condition and gradient, with
//! one surface-gas-rate producer and no injector. The switch is SPE3's own (Kenyon–Behie Table 3:
//! the 815 psia primary goes to 315 psia), but the limit sits a few bar below the initial datum
//! pressure so a debug build crosses it in a few one-day steps.
//!
//! The oracle is the fluid module's own `surface_separation` on each train, applied to the
//! component stream the engine accepted for each step: every reported rate must match the train
//! that was in force for that step, and not the other one.

use super::api::*;
use crate::fluid::pinned;
use crate::fluid::specification::{FluidSpecification, SurfaceConditions};
use crate::fluid::transport::surface_separation;
use crate::fluid::units::bar_to_pa;
use std::path::PathBuf;

const PSI_TO_BAR: f64 = 0.0689475729318;
const FT_TO_M: f64 = 0.3048;
/// The separator rule's datum, 7500 ft.
const DATUM_DEPTH_M: f64 = 7500.0 * FT_TO_M;
/// How far below the initial datum pressure the test puts the limit [bar]. The producer draws the
/// datum down about 4 bar a day, so the second step crosses it.
const LIMIT_BELOW_INITIAL_BAR: f64 = 6.0;
/// The producer's separator-gas target [m³/day], negative because it produces.
const GAS_TARGET_M3_PER_DAY: f64 = -60_000.0;

fn fahrenheit_to_kelvin(f: f64) -> f64 {
    (f + 459.67) * 5.0 / 9.0
}

/// SPE3's low-pressure primary and its second stage, above the stock tank.
fn low_pressure_stages() -> Vec<SeparatorStageConfig> {
    [(315.0, 80.0), (65.0, 80.0)]
        .iter()
        .map(|&(psia, f)| SeparatorStageConfig {
            pressure_bar: psia * PSI_TO_BAR,
            temperature_k: fahrenheit_to_kelvin(f),
        })
        .collect()
}

/// The specification the engine must switch to, built the way the payload describes it.
fn low_pressure_spec() -> FluidSpecification {
    let base = pinned::spe3().expect("SPE3 specification");
    let mut stages: Vec<SurfaceConditions> = low_pressure_stages()
        .iter()
        .map(|stage| SurfaceConditions {
            pressure_pa: bar_to_pa(stage.pressure_bar),
            temperature_k: stage.temperature_k,
        })
        .collect();
    stages.push(base.surface().expect("SPE3 pins surface conditions"));
    base.with_separator_stages(stages)
        .expect("the low-pressure train is admissible")
}

fn spe3_payload() -> CaseConfig {
    let path =
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../opm/compositional/spe3/case.json");
    let text = std::fs::read_to_string(path).expect("read opm/compositional/spe3/case.json");
    serde_json::from_str(&text).expect("parse the SPE3 case payload")
}

/// The SPE3 payload on a 2 x 1 x 2 box built from its layers 2 and 3 (30 ft and 50 ft thick, so
/// the two layers' pore volumes differ and the datum average is weighted), its producer completed
/// in one top cell, and no switch yet.
fn small_spe3_case() -> CaseConfig {
    let mut config = spe3_payload();
    config.schema = SEPARATOR_SWITCH_CASE_SCHEMA.to_string();
    config.schedule.clear();
    // The authored payload declares the published 2500 psia switch (#186); each test sets its own.
    config.separator_switch = None;
    // Its recycle (#97) names the injector this box drops.
    config.gas_recycle.clear();
    let box_grid = config.grid.box_grid.as_mut().expect("SPE3 is a box grid");
    box_grid.nx = 2;
    box_grid.ny = 1;
    box_grid.nz = 2;
    for layers in [
        &mut box_grid.layer_dz_m,
        &mut box_grid.layer_kx_md,
        &mut box_grid.layer_ky_md,
        &mut box_grid.layer_kz_md,
    ] {
        *layers = layers[1..3].to_vec();
    }
    assert_ne!(box_grid.layer_dz_m[0], box_grid.layer_dz_m[1]);
    config.grid.cells = 4;
    config.wells.retain(|well| well.id == "PROD");
    let producer = &mut config.wells[0];
    producer.completions = vec![CompletionConfig {
        cell: 0,
        well_index: 20.0,
        head_offset_bar: 0.0,
    }];
    producer.control = WellControlConfig::SurfaceRate {
        target_m3_per_day: GAS_TARGET_M3_PER_DAY,
        phase: SurfacePhaseConfig::Vapour,
        bhp_limit_bar: 34.4738,
    };
    config
}

/// Every cell referred to 7500 ft at the case's own initial gradient.
fn initial_datum_pressure_bar(config: &CaseConfig) -> f64 {
    let top = config.grid.box_grid.as_ref().expect("box grid").top_depth_m;
    config.initial_pressure_bar
        + config
            .initial_pressure_gradient_bar_per_m
            .expect("SPE3 carries a gradient")
            * (DATUM_DEPTH_M - top)
}

fn switch_at(limit_bar: f64, config: &CaseConfig) -> SeparatorSwitchConfig {
    SeparatorSwitchConfig {
        datum_depth_m: DATUM_DEPTH_M,
        datum_gradient_bar_per_m: config
            .initial_pressure_gradient_bar_per_m
            .expect("SPE3 carries a gradient"),
        below_datum_pressure_bar: limit_bar,
        stages: low_pressure_stages(),
    }
}

fn switching_case() -> (CaseConfig, f64) {
    let mut config = small_spe3_case();
    let limit = initial_datum_pressure_bar(&config) - LIMIT_BELOW_INITIAL_BAR;
    config.separator_switch = Some(switch_at(limit, &config));
    (config, limit)
}

/// The datum pressure computed from the payload alone: every cell's pressure referred to the datum
/// with the switch's gradient, weighted by `dx dy dz porosity`, together with the unweighted mean
/// so a test can show the two differ.
fn independent_datum_bar(config: &CaseConfig, pressure: &[f64]) -> (f64, f64) {
    let grid = &config.grid;
    let box_grid = grid.box_grid.as_ref().expect("box grid");
    let switch = config.separator_switch.as_ref().expect("switch");
    let mut referred = Vec::new();
    let mut weights = Vec::new();
    let mut top = box_grid.top_depth_m;
    for &dz in &box_grid.layer_dz_m {
        let depth = top + 0.5 * dz;
        for _ in 0..box_grid.nx * box_grid.ny {
            let p = pressure[referred.len()];
            referred.push(p + switch.datum_gradient_bar_per_m * (switch.datum_depth_m - depth));
            weights.push(grid.dx_m * grid.dy_m * dz * grid.porosity);
        }
        top += dz;
    }
    let weighted = referred
        .iter()
        .zip(&weights)
        .map(|(p, w)| p * w)
        .sum::<f64>()
        / weights.iter().sum::<f64>();
    let mean = referred.iter().sum::<f64>() / referred.len() as f64;
    (weighted, mean)
}

fn switch(config: &mut CaseConfig) -> &mut SeparatorSwitchConfig {
    config.separator_switch.as_mut().expect("switch")
}

fn relative(a: f64, b: f64) -> f64 {
    (a - b).abs() / b.abs().max(1e-30)
}

/// One accepted step as the oracle needs it.
struct Step {
    dt_days: f64,
    /// Whether the switched train was in force while the step ran.
    switched_during: bool,
    datum_after_bar: f64,
    /// [`independent_datum_bar`] on the same state: weighted, then unweighted.
    independent_datum_after_bar: (f64, f64),
    /// The producer's hydrocarbon stream over the step [mol/day], positive.
    produced_moles_per_day: Vec<f64>,
    reported_liquid_m3_per_day: f64,
    reported_vapour_m3_per_day: f64,
}

fn run_across_the_switch(
    case: &mut CompositionalCase,
    config: &CaseConfig,
    steps_after_switch: usize,
) -> Vec<Step> {
    let mut steps = Vec::new();
    let mut remaining_after = steps_after_switch;
    for _ in 0..8 {
        let before = case.snapshot();
        let switched_during = case.separator_switched_at_days().is_some();
        let outcome = case.step(1.0);
        assert!(outcome.succeeded(), "{:?}", outcome.failure);
        let dt_days = outcome.accepted_dt_days.expect("accepted");
        let after = case.snapshot();
        let rate = &after.well_surface_rates.as_ref().expect("surface rates")[0];
        steps.push(Step {
            dt_days,
            switched_during,
            datum_after_bar: case
                .separator_datum_pressure_bar()
                .expect("a switch is declared"),
            independent_datum_after_bar: independent_datum_bar(config, &after.pressure),
            produced_moles_per_day: before.cumulative_well_moles[0][..9]
                .iter()
                .zip(&after.cumulative_well_moles[0][..9])
                .map(|(a, b)| (a - b) / dt_days)
                .collect(),
            reported_liquid_m3_per_day: rate.liquid_m3_per_day,
            reported_vapour_m3_per_day: rate.vapour_m3_per_day,
        });
        if switched_during {
            remaining_after -= 1;
            if remaining_after == 0 {
                return steps;
            }
        }
    }
    panic!("the datum pressure never fell below the limit in 8 days");
}

/// The switch applies at the first accepted state below the limit, and each step is metered on
/// the train that was in force while it ran: the high-pressure train up to the crossing, the
/// declared low-pressure train after it. The surface-gas target is met on both, and the
/// cumulative surface volumes are exactly the sum of what each step reported.
#[test]
fn comp_spe3_separator_switch_meters_each_step_on_the_train_in_force() {
    let (config, limit) = switching_case();
    let mut case = CompositionalCase::new(config.clone()).expect("admissible");
    let initial_datum = case
        .separator_datum_pressure_bar()
        .expect("a switch is declared");
    assert!(
        relative(initial_datum, initial_datum_pressure_bar(&config)) < 1e-12,
        "initial datum {initial_datum} bar, expected {}",
        initial_datum_pressure_bar(&config)
    );
    assert_eq!(case.separator_switched_at_days(), None);

    let steps = run_across_the_switch(&mut case, &config, 2);

    // The trigger quantity is the pore-volume-weighted datum pressure, computed here from the
    // payload alone, and the drawdown makes it differ from a plain mean of the same cells.
    for (index, step) in steps.iter().enumerate() {
        let (weighted, mean) = step.independent_datum_after_bar;
        assert!(
            relative(step.datum_after_bar, weighted) < 1e-13,
            "step {index}: engine datum {} bar, independent {weighted} bar",
            step.datum_after_bar
        );
        assert!(
            (weighted - mean).abs() > 1e-3,
            "step {index}: weighted {weighted} and unweighted {mean} bar agree; the check above \
             cannot tell them apart"
        );
    }
    let high = pinned::spe3().expect("SPE3 specification");
    let low = low_pressure_spec();

    // The switch time is the end of the first step whose datum pressure is below the limit.
    let crossing = steps
        .iter()
        .position(|step| step.datum_after_bar < limit)
        .expect("a crossing");
    let crossing_time: f64 = steps[..=crossing].iter().map(|step| step.dt_days).sum();
    assert!(
        crossing > 0,
        "the limit must be crossed by a step, not at t = 0"
    );
    assert_eq!(case.separator_switched_at_days(), Some(crossing_time));
    for (index, step) in steps.iter().enumerate() {
        assert_eq!(step.switched_during, index > crossing, "step {index}");
    }

    for (index, step) in steps.iter().enumerate() {
        let (in_force, other) = if step.switched_during {
            (&low, &high)
        } else {
            (&high, &low)
        };
        let expected = surface_separation(in_force, &step.produced_moles_per_day).unwrap();
        let alternative = surface_separation(other, &step.produced_moles_per_day).unwrap();
        let reported_gas = -step.reported_vapour_m3_per_day;
        let reported_liquid = -step.reported_liquid_m3_per_day;
        println!(
            "step {index}: datum {:.4} bar, switched {}, gas {reported_gas:.3} m3/d (in force \
             {:.3}, other {:.3}), liquid {reported_liquid:.6} m3/d (in force {:.6}, other {:.6})",
            step.datum_after_bar,
            step.switched_during,
            expected.vapour_volume,
            alternative.vapour_volume,
            expected.liquid_volume,
            alternative.liquid_volume,
        );
        assert!(
            relative(reported_gas, expected.vapour_volume) < 1e-8,
            "step {index}: gas {reported_gas} vs the train in force {}",
            expected.vapour_volume
        );
        assert!(
            relative(reported_liquid, expected.liquid_volume) < 1e-8,
            "step {index}: liquid {reported_liquid} vs the train in force {}",
            expected.liquid_volume
        );
        // The two trains must be distinguishable on this stream, or the check above proves
        // nothing about which train metered it.
        assert!(
            relative(alternative.liquid_volume, expected.liquid_volume) > 1e-3,
            "step {index}: the trains agree on liquid to {}",
            relative(alternative.liquid_volume, expected.liquid_volume)
        );
        // The surface-gas control is metered through the same train.
        assert!(
            relative(step.reported_vapour_m3_per_day, GAS_TARGET_M3_PER_DAY) < 1e-6,
            "step {index}: gas rate {} against the target {GAS_TARGET_M3_PER_DAY}",
            step.reported_vapour_m3_per_day
        );
    }

    // The ledger closes across the switch: history is never re-metered on the new train.
    let snapshot = case.snapshot();
    let cumulative = &snapshot
        .cumulative_well_surface_volumes
        .as_ref()
        .expect("surface volumes")[0];
    let gross = &snapshot
        .cumulative_well_surface_production_volumes
        .as_ref()
        .expect("surface production")[0];
    let liquid: f64 = steps
        .iter()
        .map(|step| step.reported_liquid_m3_per_day * step.dt_days)
        .sum();
    let vapour: f64 = steps
        .iter()
        .map(|step| step.reported_vapour_m3_per_day * step.dt_days)
        .sum();
    assert!(relative(cumulative.liquid_m3, liquid) < 1e-12);
    assert!(relative(cumulative.vapour_m3, vapour) < 1e-12);
    assert!(relative(gross.liquid_m3, -liquid) < 1e-12);
    assert!(relative(gross.vapour_m3, -vapour) < 1e-12);
}

/// A checkpoint carries whether the switch has applied, and a restored run continues on the same
/// trajectory and the same train, before and after the crossing.
#[test]
fn comp_spe3_separator_switch_survives_checkpoint_and_restore() {
    let (config, _) = switching_case();
    let mut original = CompositionalCase::new(config).expect("admissible");

    // Before the switch: the record says pending, and the restored run switches at the same time.
    let before = original.checkpoint();
    assert_eq!(
        before.separator_switch,
        Some(SeparatorSwitchRecord::Pending)
    );
    let json = serde_json::to_string(&before).unwrap();
    assert!(
        json.contains("\"separator_switch\":{\"state\":\"pending\"}"),
        "{json}"
    );
    assert!(json.contains(SEPARATOR_SWITCH_CASE_SCHEMA), "{json}");
    assert!(json.contains("\"below_datum_pressure_bar\""), "{json}");
    let mut restored =
        CompositionalCase::restore(&serde_json::from_str(&json).unwrap()).expect("restores");
    while original.separator_switched_at_days().is_none() {
        assert!(original.step(1.0).succeeded());
        assert!(restored.step(1.0).succeeded());
        assert!(original.time_days() < 8.0, "never switched");
    }
    assert_eq!(
        restored.separator_switched_at_days(),
        original.separator_switched_at_days()
    );
    assert_eq!(restored.snapshot(), original.snapshot());

    // After the switch: the record carries the time, and both runs stay on the switched train.
    let switched_at = original.separator_switched_at_days().expect("switched");
    let after = original.checkpoint();
    assert_eq!(
        after.separator_switch,
        Some(SeparatorSwitchRecord::Switched {
            at_days: switched_at
        })
    );
    let json = serde_json::to_string(&after).unwrap();
    assert!(
        json.contains("\"separator_switch\":{\"state\":\"switched\",\"at_days\":"),
        "{json}"
    );
    let parsed: Checkpoint = serde_json::from_str(&json).unwrap();
    let mut resumed = CompositionalCase::restore(&parsed).expect("restores");
    assert_eq!(resumed.separator_switched_at_days(), Some(switched_at));
    for _ in 0..2 {
        let a = original.step(1.0);
        let b = resumed.step(1.0);
        assert!(
            a.succeeded() && b.succeeded(),
            "{:?} / {:?}",
            a.failure,
            b.failure
        );
        assert_eq!(a.accepted_dt_days, b.accepted_dt_days);
        assert_eq!(original.snapshot(), resumed.snapshot());
    }
    assert_eq!(resumed.separator_switched_at_days(), Some(switched_at));

    // A checkpoint written later keeps the historical crossing time, not its own clock.
    let later = CompositionalCase::restore(&resumed.checkpoint()).expect("restores");
    assert!(later.time_days() > switched_at);
    assert_eq!(later.separator_switched_at_days(), Some(switched_at));

    // Whether the switch applied at day 0 is fixed by the initial state, which restore rebuilds
    // from the config: this case starts above its limit, so a day-0 switch is impossible.
    let mut day_zero = before.clone();
    day_zero.separator_switch = Some(SeparatorSwitchRecord::Switched { at_days: 0.0 });
    assert!(CompositionalCase::restore(&day_zero).is_err());

    // Nothing is inferred. A case with a switch needs the record, a pending record cannot sit on
    // a state below the limit, a switch time must be one the checkpoint has reached, and a case
    // without a switch takes no record.
    let mut unrecorded = after.clone();
    unrecorded.separator_switch = None;
    assert!(CompositionalCase::restore(&unrecorded).is_err());
    let mut pending_below = after.clone();
    pending_below.separator_switch = Some(SeparatorSwitchRecord::Pending);
    assert!(CompositionalCase::restore(&pending_below).is_err());
    let mut future = after.clone();
    future.separator_switch = Some(SeparatorSwitchRecord::Switched {
        at_days: after.time_days + 1.0,
    });
    assert!(CompositionalCase::restore(&future).is_err());
    let mut no_switch = after.clone();
    no_switch.config.separator_switch = None;
    assert!(CompositionalCase::restore(&no_switch).is_err());
}

/// A run whose pressure really recovers: the limit sits just above the initial datum, so the case
/// switches at day 0, and a gas injector then lifts the datum back above the limit. The latch
/// holds through the recovery and through a restore of the recovered state, and a record that
/// contradicts the day-0 switch is refused.
#[test]
fn comp_spe3_separator_switch_latch_holds_through_a_real_pressure_recovery() {
    let mut config = small_spe3_case();
    let mut injector = spe3_payload()
        .wells
        .into_iter()
        .find(|well| well.id == "INJ")
        .expect("SPE3 has an injector");
    injector.completions = vec![CompletionConfig {
        cell: 1,
        well_index: 20.0,
        head_offset_bar: 0.0,
    }];
    config.wells = vec![injector];
    let limit = initial_datum_pressure_bar(&config) + 0.5;
    config.separator_switch = Some(switch_at(limit, &config));

    let mut original = CompositionalCase::new(config).expect("admissible");
    assert_eq!(original.separator_switched_at_days(), Some(0.0));
    while original.separator_datum_pressure_bar().expect("declared") <= limit {
        let outcome = original.step(1.0);
        assert!(outcome.succeeded(), "{:?}", outcome.failure);
        assert!(
            original.time_days() < 4.0,
            "injection never lifted the datum above the limit"
        );
    }
    let recovered = original.checkpoint();
    println!(
        "recovered to {:.4} bar (limit {limit:.4} bar) at day {}",
        original.separator_datum_pressure_bar().expect("declared"),
        recovered.time_days
    );
    assert_eq!(original.separator_switched_at_days(), Some(0.0));
    assert_eq!(
        recovered.separator_switch,
        Some(SeparatorSwitchRecord::Switched { at_days: 0.0 })
    );

    // The recovered checkpoint restores onto the switched train and the same trajectory.
    let json = serde_json::to_string(&recovered).unwrap();
    let mut restored =
        CompositionalCase::restore(&serde_json::from_str(&json).unwrap()).expect("restores");
    assert_eq!(restored.separator_switched_at_days(), Some(0.0));
    let a = original.step(1.0);
    let b = restored.step(1.0);
    assert!(
        a.succeeded() && b.succeeded(),
        "{:?} / {:?}",
        a.failure,
        b.failure
    );
    assert_eq!(original.snapshot(), restored.snapshot());
    assert_eq!(restored.separator_switched_at_days(), Some(0.0));

    // A record that contradicts the day-0 switch is refused, even though the recovered pressure
    // alone would admit it.
    let mut pending = recovered.clone();
    pending.separator_switch = Some(SeparatorSwitchRecord::Pending);
    assert!(CompositionalCase::restore(&pending).is_err());
    let mut later = recovered.clone();
    later.separator_switch = Some(SeparatorSwitchRecord::Switched {
        at_days: recovered.time_days,
    });
    assert!(CompositionalCase::restore(&later).is_err());
}

/// The payload is refused, field by field, before a run is allocated; a case that starts below
/// its limit runs on the switched train from t = 0.
#[test]
fn comp_spe3_separator_switch_payload_is_validated() {
    let (config, limit) = switching_case();
    assert!(CompositionalCase::new(config.clone()).is_ok());

    // An older build would ignore the field, so the schema must say it is there.
    for schema in [CASE_SCHEMA, SCHEDULE_CASE_SCHEMA] {
        let mut older = config.clone();
        older.schema = schema.to_string();
        assert!(
            matches!(older.validate(), Err(ConfigError::UnsupportedSchema { .. })),
            "{schema} carried a separator switch"
        );
    }
    // `/3` without a switch is admissible, with or without a schedule; a schedule still refuses
    // `/1`.
    let mut plain = config.clone();
    plain.separator_switch = None;
    assert!(plain.validate().is_ok());
    let mut scheduled = spe3_payload();
    scheduled.separator_switch = None;
    scheduled.gas_recycle.clear();
    scheduled.schema = SEPARATOR_SWITCH_CASE_SCHEMA.to_string();
    assert!(scheduled.validate().is_ok());
    scheduled.schema = SCHEDULE_CASE_SCHEMA.to_string();
    assert!(scheduled.validate().is_ok());
    scheduled.schema = CASE_SCHEMA.to_string();
    assert!(scheduled.validate().is_err());

    let reject = |edit: &dyn Fn(&mut CaseConfig), what: &str| {
        let mut bad = config.clone();
        edit(&mut bad);
        assert!(bad.validate().is_err(), "{what} was accepted");
        assert!(CompositionalCase::new(bad).is_err(), "{what} was built");
    };
    reject(
        &|c| {
            c.grid.box_grid = None;
            c.grid.cells = 4;
            c.initial_pressure_gradient_bar_per_m = None;
            c.gravity_enabled = false;
        },
        "a switch on a 1D column",
    );
    reject(
        &|c| switch(c).below_datum_pressure_bar = f64::NAN,
        "a NaN limit",
    );
    reject(
        &|c| switch(c).below_datum_pressure_bar = 0.0,
        "a zero limit",
    );
    reject(
        &|c| switch(c).datum_depth_m = f64::INFINITY,
        "an infinite datum",
    );
    reject(
        &|c| switch(c).datum_gradient_bar_per_m = f64::NAN,
        "a NaN gradient",
    );
    reject(&|c| switch(c).stages.reverse(), "ascending stages");
    reject(
        &|c| switch(c).stages[1].pressure_bar = 0.5,
        "a stage below the stock tank",
    );
    reject(
        &|c| switch(c).stages[0].temperature_k = -1.0,
        "a negative temperature",
    );

    // An empty upstream list is a single flash at the stock tank, which is a valid train.
    let mut single = config.clone();
    switch(&mut single).stages.clear();
    assert!(single.validate().is_ok());

    // The payload crosses as plain data and round-trips.
    let json = serde_json::to_string(&config).unwrap();
    assert!(json.contains("\"below_datum_pressure_bar\""), "{json}");
    let parsed: CaseConfig = serde_json::from_str(&json).unwrap();
    assert_eq!(parsed, config);

    // A case that starts below its limit is on the switched train from t = 0.
    let mut below = config.clone();
    switch(&mut below).below_datum_pressure_bar = limit + 2.0 * LIMIT_BELOW_INITIAL_BAR;
    let case = CompositionalCase::new(below).expect("admissible");
    assert_eq!(case.separator_switched_at_days(), Some(0.0));
    assert_eq!(
        case.checkpoint().separator_switch,
        Some(SeparatorSwitchRecord::Switched { at_days: 0.0 })
    );
    // A case without a switch reports none.
    let case = CompositionalCase::new(plain).expect("admissible");
    assert_eq!(case.separator_switched_at_days(), None);
    assert_eq!(case.separator_datum_pressure_bar(), None);
    assert_eq!(case.checkpoint().separator_switch, None);
}
