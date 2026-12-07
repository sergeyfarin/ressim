//! #97: an injector re-injects a producer's separator gas (`comp_spe3_gas_recycle_*`).
//!
//! The case is the authored SPE3 payload (`opm/compositional/spe3/case.json`) cut down to a
//! 2 x 1 x 2 box, as in `separator_switch_tests.rs`: the same fluid, rock tables, water and
//! initial datum condition, a surface-gas-rate producer in one top corner and a surface-gas-rate
//! injector in the opposite bottom corner. The producer draws the box below the dew point within
//! a few one-day steps, so condensate drops out and the produced gas changes, and a separator
//! switch 2 bar below the initial datum pressure changes the train mid-run.
//!
//! The oracle is independent of the engine's recycle bookkeeping: the producer's accepted stream
//! for each step is taken from the cumulative well ledger, separated with the fluid module's own
//! `surface_separation` on the train in force for that step, and normalised. The injector's next
//! step must inject exactly that composition, read back from the injector's own ledger.

use super::api::*;
use crate::fluid::pinned;
use crate::fluid::specification::{FluidSpecification, SurfaceConditions};
use crate::fluid::transport::surface_separation;
use crate::fluid::units::bar_to_pa;
use std::path::PathBuf;

const PSI_TO_BAR: f64 = 0.0689475729318;
const FT_TO_M: f64 = 0.3048;
const DATUM_DEPTH_M: f64 = 7500.0 * FT_TO_M;
/// The switch sits this far below the initial datum pressure [bar]. The injector holds the
/// drawdown to about 0.83 bar a day, so the third step crosses and three run on the new train.
const LIMIT_BELOW_INITIAL_BAR: f64 = 2.0;
/// Producer separator-gas target [m³/day], negative because it produces.
const PRODUCER_GAS_M3_PER_DAY: f64 = -60_000.0;
/// Injector separator-gas target [m³/day]: recycle less than is produced, as SPE3 does.
const INJECTOR_GAS_M3_PER_DAY: f64 = 45_000.0;
const STEPS: usize = 6;
const N: usize = 9;
const PRODUCER: usize = 0;
const INJECTOR: usize = 1;

fn fahrenheit_to_kelvin(f: f64) -> f64 {
    (f + 459.67) * 5.0 / 9.0
}

fn low_pressure_stages() -> Vec<SeparatorStageConfig> {
    [(315.0, 80.0), (65.0, 80.0)]
        .iter()
        .map(|&(psia, f)| SeparatorStageConfig {
            pressure_bar: psia * PSI_TO_BAR,
            temperature_k: fahrenheit_to_kelvin(f),
        })
        .collect()
}

/// The specification the engine switches to, built the way the payload describes it.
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

/// The SPE3 payload on a 2 x 1 x 2 box from its layers 2 and 3, a producer in cell 0 (top,
/// `i = 0`) and an injector in cell 3 (bottom, `i = 1`), the injector recycling the producer's
/// gas from the payload's own seed, and a separator switch [`LIMIT_BELOW_INITIAL_BAR`] below the
/// initial datum.
fn recycling_case() -> CaseConfig {
    let mut config = spe3_payload();
    config.schema = GAS_RECYCLE_CASE_SCHEMA.to_string();
    config.schedule.clear();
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
    config.grid.cells = 4;
    assert_eq!(
        (
            config.wells[PRODUCER].id.as_str(),
            config.wells[INJECTOR].id.as_str()
        ),
        ("PROD", "INJ")
    );
    let producer = &mut config.wells[PRODUCER];
    producer.completions = vec![CompletionConfig {
        cell: 0,
        well_index: 20.0,
        head_offset_bar: 0.0,
    }];
    producer.control = WellControlConfig::SurfaceRate {
        target_m3_per_day: PRODUCER_GAS_M3_PER_DAY,
        phase: SurfacePhaseConfig::Vapour,
        bhp_limit_bar: 500.0 * PSI_TO_BAR,
    };
    let injector = &mut config.wells[INJECTOR];
    injector.completions = vec![CompletionConfig {
        cell: 3,
        well_index: 20.0,
        head_offset_bar: 0.0,
    }];
    injector.control = WellControlConfig::SurfaceRate {
        target_m3_per_day: INJECTOR_GAS_M3_PER_DAY,
        phase: SurfacePhaseConfig::Vapour,
        bhp_limit_bar: 4000.0 * PSI_TO_BAR,
    };
    let top = config.grid.box_grid.as_ref().expect("box grid").top_depth_m;
    let gradient = config
        .initial_pressure_gradient_bar_per_m
        .expect("SPE3 carries a gradient");
    let initial_datum = config.initial_pressure_bar + gradient * (DATUM_DEPTH_M - top);
    config.separator_switch = Some(SeparatorSwitchConfig {
        datum_depth_m: DATUM_DEPTH_M,
        datum_gradient_bar_per_m: gradient,
        below_datum_pressure_bar: initial_datum - LIMIT_BELOW_INITIAL_BAR,
        stages: low_pressure_stages(),
    });
    config.gas_recycle = vec![GasRecycleConfig {
        injector: "INJ".to_string(),
        source: "PROD".to_string(),
    }];
    config
}

fn seed(config: &CaseConfig) -> Vec<f64> {
    config.wells[INJECTOR]
        .injection_composition
        .clone()
        .expect("the injector declares a seed")
}

fn normalised(moles: &[f64]) -> Vec<f64> {
    let total: f64 = moles.iter().sum();
    moles.iter().map(|m| m / total).collect()
}

fn max_difference(a: &[f64], b: &[f64]) -> f64 {
    a.iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0, f64::max)
}

/// One accepted step: the train it ran on, and both wells' hydrocarbon streams over it.
struct Step {
    switched_during: bool,
    /// The producer's hydrocarbon stream [mol/day], positive.
    produced: Vec<f64>,
    /// The injector's hydrocarbon stream [mol/day], positive.
    injected: Vec<f64>,
    /// What the engine reports it will inject next.
    recycled_after: Option<Vec<f64>>,
    /// Separator-gas rates [m³/day] per well, as the accepted state reports them.
    reported_gas_rate: [f64; 2],
    /// Separator-gas rates [m³/day] per well, from the cumulative surface volumes over the step.
    booked_gas_rate: [f64; 2],
}

fn take_steps(case: &mut CompositionalCase, count: usize) -> Vec<Step> {
    (0..count)
        .map(|_| {
            let before = case.snapshot();
            let switched_during = case.separator_switched_at_days().is_some();
            let outcome = case.step(1.0);
            assert!(outcome.succeeded(), "{:?}", outcome.failure);
            let dt = outcome.accepted_dt_days.expect("accepted");
            let after = case.snapshot();
            let stream = |well: usize, sign: f64| -> Vec<f64> {
                before.cumulative_well_moles[well][..N]
                    .iter()
                    .zip(&after.cumulative_well_moles[well][..N])
                    .map(|(a, b)| sign * (b - a) / dt)
                    .collect()
            };
            let rates = after
                .well_surface_rates
                .as_ref()
                .expect("SPE3 pins surface conditions");
            let volumes = |snapshot: &Snapshot, well: usize| {
                snapshot
                    .cumulative_well_surface_volumes
                    .as_ref()
                    .expect("SPE3 pins surface conditions")[well]
                    .vapour_m3
            };
            let booked = |well: usize| (volumes(&after, well) - volumes(&before, well)) / dt;
            Step {
                switched_during,
                produced: stream(PRODUCER, -1.0),
                injected: stream(INJECTOR, 1.0),
                recycled_after: case.recycled_gas_composition(INJECTOR).map(<[_]>::to_vec),
                reported_gas_rate: [
                    rates[PRODUCER].vapour_m3_per_day,
                    rates[INJECTOR].vapour_m3_per_day,
                ],
                booked_gas_rate: [booked(PRODUCER), booked(INJECTOR)],
            }
        })
        .collect()
}

/// Every step injects the separator gas of the producer's previous step, separated on the train
/// that step ran with; the first step injects the seed. The recycled gas changes as condensate
/// drops out, the separator switch changes it again, and the component ledger closes throughout.
#[test]
fn comp_spe3_gas_recycle_injects_the_previous_steps_separator_gas() {
    let config = recycling_case();
    let seed = seed(&config);
    let mut case = CompositionalCase::new(config).expect("admissible");
    let initial = case.snapshot();
    assert_eq!(case.recycled_gas_composition(INJECTOR), None);
    assert_eq!(case.recycled_gas_composition(PRODUCER), None);
    let steps = take_steps(&mut case, STEPS);

    let high = pinned::spe3().expect("SPE3 specification");
    let low = low_pressure_spec();
    assert!(
        !steps[0].switched_during && steps[STEPS - 1].switched_during,
        "the separator switch must fire inside the run"
    );
    let mut expected_injection = seed.clone();
    for (index, step) in steps.iter().enumerate() {
        // The injector's stream over this step is the composition it was told to inject.
        let injected = normalised(&step.injected);
        let error = max_difference(&injected, &expected_injection);
        assert!(
            error < 1e-12,
            "step {index}: injected {injected:?}, expected {expected_injection:?} ({error:e})"
        );
        // The producer's separator gas over this step, on the train in force and on the other.
        let (in_force, other) = if step.switched_during {
            (&low, &high)
        } else {
            (&high, &low)
        };
        let gas = |spec| {
            normalised(
                &surface_separation(spec, &step.produced)
                    .expect("separate the produced stream")
                    .vapour_component_moles,
            )
        };
        let expected = gas(in_force);
        let alternative = gas(other);
        let recycled = step
            .recycled_after
            .clone()
            .expect("the producer made separator gas");
        let error = max_difference(&recycled, &expected);
        let trains = max_difference(&expected, &alternative);
        println!(
            "step {index}: switched {}, C1 {:.9}, C7+ {:.3e}, gas vs train in force {error:e}, \
             trains differ by {trains:e}, vs seed {:e}",
            step.switched_during,
            recycled[2],
            recycled[6..].iter().sum::<f64>(),
            max_difference(&recycled, &seed)
        );
        assert!(
            error < 1e-12,
            "step {index}: recycled gas {error:e} from the train in force"
        );
        assert!(
            trains > 1e3 * error.max(1e-15),
            "step {index}: the trains differ by only {trains:e}; the check above cannot tell them \
             apart"
        );
        expected_injection = recycled;
        // Recycling changes what the injector injects, never how much: both wells hold their
        // declared separator-gas targets on every step, across the switch, as reported and as
        // booked.
        for (well, target) in [
            (PRODUCER, PRODUCER_GAS_M3_PER_DAY),
            (INJECTOR, INJECTOR_GAS_M3_PER_DAY),
        ] {
            for (what, rate) in [
                ("reported", step.reported_gas_rate[well]),
                ("booked", step.booked_gas_rate[well]),
            ] {
                assert!(
                    ((rate - target) / target).abs() < 1e-6,
                    "step {index}, well {well}: {what} gas rate {rate} m³/day, target {target}"
                );
            }
        }
    }
    // The recycle is not a constant: the gas changes from step to step and from the seed.
    let first = steps[0].recycled_after.as_ref().expect("recycled");
    let last = steps[STEPS - 1].recycled_after.as_ref().expect("recycled");
    assert!(
        max_difference(first, last) > 1e-6,
        "the recycled gas did not change over the run: {}",
        max_difference(first, last)
    );

    // The ledger closes across the recycle: the reservoir holds what it started with plus what
    // the wells moved, component by component.
    let now = case.snapshot();
    for c in 0..N {
        let wells: f64 = now.cumulative_well_moles.iter().map(|row| row[c]).sum();
        let error = now.inventory[c] - initial.inventory[c] - wells;
        assert!(
            error.abs() < 1e-9 * initial.inventory[c],
            "component {c}: balance {error:e} of {}",
            initial.inventory[c]
        );
    }
}

/// A checkpoint carries the recycled composition, before and after the recycle starts, and a
/// restored run continues on the same trajectory. A malformed record is refused.
#[test]
fn comp_spe3_gas_recycle_survives_checkpoint_and_restore() {
    let config = recycling_case();
    let mut case = CompositionalCase::new(config).expect("admissible");
    let at_start = case.checkpoint();
    assert_eq!(at_start.gas_recycle, Some(vec![None, None]));
    take_steps(&mut case, 2);
    let mid = case.checkpoint();
    let mid_recycled = case
        .recycled_gas_composition(INJECTOR)
        .expect("recycling")
        .to_vec();
    assert_eq!(
        mid.gas_recycle,
        Some(vec![None, Some(mid_recycled.clone())])
    );
    let reference = take_steps(&mut case, 2);
    let reference_end = case.snapshot();

    // Through serde, as a real restart crosses it.
    let text = serde_json::to_string(&mid).expect("serialize");
    let parsed: Checkpoint = serde_json::from_str(&text).expect("parse");
    let mut restored = CompositionalCase::restore(&parsed).expect("restore");
    assert_eq!(
        restored.recycled_gas_composition(INJECTOR),
        Some(mid_recycled.as_slice())
    );
    let replay = take_steps(&mut restored, 2);
    let replay_end = restored.snapshot();
    assert_eq!(replay_end.pressure, reference_end.pressure);
    assert_eq!(replay_end.composition, reference_end.composition);
    for (a, b) in reference.iter().zip(&replay) {
        assert_eq!(a.injected, b.injected);
        assert_eq!(a.recycled_after, b.recycled_after);
    }

    // From t = 0 the seed is in force and stays so until the first step.
    let fresh = CompositionalCase::restore(&at_start).expect("restore at t = 0");
    assert_eq!(fresh.recycled_gas_composition(INJECTOR), None);
    // No step has been accepted at t = 0, so a recycled stream there could only replace the
    // declared seed: a valid, normalised composition is still refused.
    let mut seeded = at_start.clone();
    seeded.gas_recycle = Some(vec![None, Some(mid_recycled.clone())]);
    match CompositionalCase::restore(&seeded) {
        Err(ConfigError::Rejected { field, .. }) => {
            assert_eq!(field, "checkpoint.gas_recycle[1]");
        }
        Err(other) => panic!("refused for the wrong reason: {other}"),
        Ok(_) => panic!("a day-zero checkpoint replaced the declared seed"),
    }

    let refused = |edit: &dyn Fn(&mut Checkpoint), what: &str| {
        let mut bad = mid.clone();
        edit(&mut bad);
        assert!(
            CompositionalCase::restore(&bad).is_err(),
            "{what} was restored"
        );
    };
    refused(
        &|c| c.gas_recycle = None,
        "a recycling case without a record",
    );
    refused(
        &|c| c.gas_recycle = Some(vec![None]),
        "a record with the wrong length",
    );
    refused(
        &|c| c.gas_recycle = Some(vec![Some(mid_recycled.clone()), None]),
        "a recycled stream on the producer",
    );
    refused(
        &|c| {
            let mut short = mid_recycled.clone();
            short.pop();
            c.gas_recycle = Some(vec![None, Some(short)]);
        },
        "a composition of the wrong width",
    );
    refused(
        &|c| {
            let mut unnormalised = mid_recycled.clone();
            unnormalised[2] += 0.01;
            c.gas_recycle = Some(vec![None, Some(unnormalised)]);
        },
        "a composition that does not sum to one",
    );
    refused(
        &|c| {
            c.config.gas_recycle.clear();
            c.config.schema = SEPARATOR_SWITCH_CASE_SCHEMA.to_string();
        },
        "a record for a case without recycling",
    );
}

/// An event that replaces the injector's stream ends the recycle for good; a control-only event,
/// a shut-in included, does not.
#[test]
fn comp_spe3_gas_recycle_ends_only_when_an_event_replaces_the_stream() {
    let mut config = recycling_case();
    let replacement = seed(&config).iter().map(|z| z * 0.5).collect::<Vec<_>>();
    // Half the seed plus half pure methane: a stream no separator produced.
    let mut replacement = replacement;
    replacement[2] += 0.5;
    config.schedule = vec![
        WellEventConfig {
            time_days: 1.0,
            well: "INJ".to_string(),
            change: WellChangeConfig {
                control: Some(WellControlConfig::ShutIn),
                injection: None,
            },
        },
        WellEventConfig {
            time_days: 2.0,
            well: "INJ".to_string(),
            change: WellChangeConfig {
                control: Some(WellControlConfig::SurfaceRate {
                    target_m3_per_day: INJECTOR_GAS_M3_PER_DAY,
                    phase: SurfacePhaseConfig::Vapour,
                    bhp_limit_bar: 4000.0 * PSI_TO_BAR,
                }),
                injection: None,
            },
        },
        WellEventConfig {
            time_days: 3.0,
            well: "INJ".to_string(),
            change: WellChangeConfig {
                control: None,
                injection: Some(WellInjectionConfig::Hydrocarbon {
                    composition: replacement.clone(),
                }),
            },
        },
    ];
    let mut case = CompositionalCase::new(config).expect("admissible");
    let steps = take_steps(&mut case, 5);
    // Shut in over day 2, the recycle keeps following the producer.
    assert!(steps[1].injected.iter().all(|m| *m == 0.0));
    assert_ne!(steps[0].recycled_after, steps[1].recycled_after);
    // Reopened on day 3 with the recycled gas of day 2.
    let error = max_difference(
        &normalised(&steps[2].injected),
        steps[1].recycled_after.as_ref().expect("recycling"),
    );
    assert!(error < 1e-12, "day 3 injected {error:e} from day 2's gas");
    // From day 4 the event's stream, and no recycle.
    for step in &steps[3..] {
        assert_eq!(step.recycled_after, None);
        let error = max_difference(&normalised(&step.injected), &replacement);
        assert!(error < 1e-12, "injected {error:e} from the event's stream");
    }
    let checkpoint = case.checkpoint();
    assert_eq!(checkpoint.gas_recycle, Some(vec![None, None]));
    let restored =
        CompositionalCase::restore(&checkpoint).expect("restore after the recycle ended");
    assert_eq!(restored.recycled_gas_composition(INJECTOR), None);
}

/// The payload is refused, field by field, before a run is allocated.
#[test]
fn comp_spe3_gas_recycle_payload_is_validated() {
    let config = recycling_case();
    assert!(config.validate().is_ok());
    // Every older schema would ignore the field and inject the seed throughout.
    for schema in [
        CASE_SCHEMA,
        SCHEDULE_CASE_SCHEMA,
        SEPARATOR_SWITCH_CASE_SCHEMA,
    ] {
        let mut older = config.clone();
        older.schema = schema.to_string();
        assert!(
            matches!(older.validate(), Err(ConfigError::UnsupportedSchema { .. })),
            "{schema} carried gas recycling"
        );
    }
    // `/4` without recycling is admissible; a switch still needs at least `/3`.
    let mut plain = config.clone();
    plain.gas_recycle.clear();
    assert!(plain.validate().is_ok());
    plain.schema = SCHEDULE_CASE_SCHEMA.to_string();
    assert!(plain.validate().is_err());

    let reject = |edit: &dyn Fn(&mut CaseConfig), what: &str| {
        let mut bad = config.clone();
        edit(&mut bad);
        assert!(bad.validate().is_err(), "{what} was accepted");
        assert!(CompositionalCase::new(bad).is_err(), "{what} was built");
    };
    reject(
        &|c| c.gas_recycle[0].injector = "NOPE".to_string(),
        "an unknown injector",
    );
    reject(
        &|c| c.gas_recycle[0].source = "NOPE".to_string(),
        "an unknown source",
    );
    reject(
        &|c| c.gas_recycle[0].source = "INJ".to_string(),
        "a well recycling its own gas",
    );
    reject(
        &|c| c.wells[INJECTOR].injection_composition = None,
        "an injector without a seed",
    );
    reject(
        &|c| {
            let again = c.gas_recycle[0].clone();
            c.gas_recycle.push(again);
        },
        "an injector recycling twice",
    );
}
