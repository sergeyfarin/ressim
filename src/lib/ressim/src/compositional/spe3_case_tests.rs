//! The SPE3 Case 1 scenario payload (#52), run natively.
//!
//! The case is authored in `src/lib/catalog/scenarios/comp_spe3_gas_cycling.ts` and exported to
//! `opm/compositional/spe3/case.json`.

use super::api::{CaseConfig, CompositionalCase, WellControlConfig};
use crate::fluid::flash::{PhaseState, flash};
use crate::fluid::pinned;
use crate::fluid::transport::surface_separation;
use std::path::PathBuf;

fn case_path() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../opm/compositional/spe3/case.json")
}

fn case_config() -> CaseConfig {
    let text = std::fs::read_to_string(case_path()).expect("read opm/compositional/spe3/case.json");
    serde_json::from_str(&text).expect("parse the SPE3 case payload")
}

fn hydrostatic_gradient_bar_per_m(config: &CaseConfig) -> f64 {
    let spec = pinned::spe3().expect("SPE3 specification");
    let state = flash(
        &spec,
        3550.0 * 0.0689476 * 1e5,
        spec.reservoir_temperature_k(),
        &config.initial_composition,
        None,
    )
    .expect("the initial SPE3 state must flash");
    let density = match state.phase_state {
        PhaseState::SingleLiquid => state.liquid.as_ref().expect("liquid").mass_density,
        PhaseState::SingleVapour => state.vapour.as_ref().expect("vapour").mass_density,
        PhaseState::TwoPhase => {
            let volume = state.mixture_molar_volume();
            let liquid = state.liquid.as_ref().expect("liquid");
            let vapour = state.vapour.as_ref().expect("vapour");
            let liquid_fraction = (1.0 - state.beta) / liquid.molar_density / volume;
            let vapour_fraction = (state.beta / vapour.molar_density) / volume;
            liquid_fraction * liquid.mass_density + vapour_fraction * vapour.mass_density
        }
    };
    density * 9.80665 / 1e5
}

#[test]
fn comp_spe3_case_payload_is_admissible() {
    let config = case_config();
    assert_eq!(config.fluid, super::api::FluidChoice::PinnedSpe3);
    assert_eq!(config.grid.cells, 9 * 9 * 4);
    assert_eq!(config.initial_composition.len(), 9);
    assert_eq!(config.schedule.len(), 1);
    let well_count = config.wells.len();
    let case = CompositionalCase::new(config).expect("the SPE3 payload is admissible");
    // #95: the separator train pins surface conditions, so the case starts with a surface ledger
    // at exactly zero for every well.
    let snapshot = case.snapshot();
    let rates = snapshot
        .well_surface_rates
        .expect("SPE3 must report surface rates");
    let volumes = snapshot
        .cumulative_well_surface_volumes
        .expect("SPE3 must report surface volumes");
    assert_eq!(rates.len(), well_count);
    assert_eq!(volumes.len(), well_count);
    for rate in &rates {
        assert_eq!(rate.liquid_m3_per_day, 0.0);
        assert_eq!(rate.vapour_m3_per_day, 0.0);
        assert_eq!(rate.water_m3_per_day, Some(0.0));
    }
}

/// #186: the payload declares Kenyon–Behie's rule (Table 3): the 815 psia primary goes to the
/// 315 psia one when the pressure at 7500 ft falls below 2500 psia. The switched train must be the
/// fluid module's own low-pressure train, which the independent flash verifies, and the datum must
/// be the one the case is initialised at, so the run starts on the high-pressure train.
#[test]
fn comp_spe3_case_declares_the_published_separator_switch() {
    const PSIA_TO_BAR: f64 = 0.0689476;
    let config = case_config();
    assert_eq!(config.schema, super::api::GAS_RECYCLE_CASE_SCHEMA);
    let switch = config
        .separator_switch
        .clone()
        .expect("the SPE3 payload declares its separator switch");
    assert_eq!(switch.datum_depth_m, 7500.0 * 0.3048);
    assert_eq!(
        Some(switch.datum_gradient_bar_per_m),
        config.initial_pressure_gradient_bar_per_m
    );
    assert_eq!(switch.below_datum_pressure_bar, 2500.0 * PSIA_TO_BAR);

    let low_pressure = pinned::spe3_separator_stages(true);
    let (above_tank, tank) = low_pressure.split_at(low_pressure.len() - 1);
    assert_eq!(switch.stages.len(), above_tank.len());
    for (declared, pinned) in switch.stages.iter().zip(above_tank) {
        let pa = declared.pressure_bar * 1e5;
        assert!(
            (pa - pinned.pressure_pa).abs() <= 1e-12 * pinned.pressure_pa,
            "stage {pa} Pa, pinned {} Pa",
            pinned.pressure_pa
        );
        assert_eq!(declared.temperature_k, pinned.temperature_k);
    }
    // The engine appends the fluid's own stock tank, which is the pinned train's last stage.
    let surface = pinned::spe3()
        .expect("SPE3 specification")
        .surface()
        .expect("SPE3 pins surface conditions");
    assert_eq!(surface, tank[0]);

    let case = CompositionalCase::new(config).expect("the SPE3 payload is admissible");
    let datum = case
        .separator_datum_pressure_bar()
        .expect("a case with a switch reports its datum pressure");
    assert!(
        (datum - 3550.0 * PSIA_TO_BAR).abs() < 1e-9,
        "initial datum pressure {datum} bar"
    );
    assert_eq!(case.separator_switched_at_days(), None);
}

/// #97: the injector recycles the producer's separator gas, from a seed that is the initial
/// fluid's separator gas on the high-pressure train. The seed is transcribed to 12 significant
/// figures, so it must agree with the fluid module's own separation to that precision.
#[test]
fn comp_spe3_case_recycles_the_producers_separator_gas() {
    let config = case_config();
    assert_eq!(config.gas_recycle.len(), 1);
    assert_eq!(config.gas_recycle[0].injector, "INJ");
    assert_eq!(config.gas_recycle[0].source, "PROD");
    let seed = config
        .wells
        .iter()
        .find(|well| well.id == "INJ")
        .and_then(|well| well.injection_composition.clone())
        .expect("the injector declares the recycle's seed");
    let spec = pinned::spe3().expect("SPE3 specification");
    let gas = surface_separation(&spec, &config.initial_composition)
        .expect("separate the initial fluid")
        .vapour_component_moles;
    let total: f64 = gas.iter().sum();
    for (c, (declared, separated)) in seed.iter().zip(gas.iter().map(|g| g / total)).enumerate() {
        assert!(
            (declared - separated).abs() <= 1e-11 + 1e-9 * separated,
            "component {c}: seed {declared}, initial separator gas {separated}"
        );
    }
    let case = CompositionalCase::new(config).expect("the SPE3 payload is admissible");
    assert_eq!(
        case.recycled_gas_composition(1),
        None,
        "the seed is in force at t = 0"
    );
}

#[test]
fn comp_spe3_initial_gradient_is_the_pinned_fluids_hydrostatic_gradient() {
    let config = case_config();
    let expected = hydrostatic_gradient_bar_per_m(&config);
    let configured = config
        .initial_pressure_gradient_bar_per_m
        .expect("SPE3 carries a gradient");
    println!("SPE3 EOS gradient {expected:.9} bar/m, configured {configured:.9} bar/m");
    assert!(
        (configured - expected).abs() < 5e-5,
        "configured {configured:.9} bar/m, EOS {expected:.9} bar/m"
    );
}

#[test]
#[ignore = "a 1-day SPE3 equilibrium step is minutes of debug work; run with --release"]
fn comp_spe3_closed_wells_hold_the_initial_gravity_equilibrium() {
    let mut config = case_config();
    config.schedule.clear();
    // Shut wells recycle nothing, and the injector loses the seed a recycle needs.
    config.gas_recycle.clear();
    for well in &mut config.wells {
        well.control = WellControlConfig::ShutIn;
        well.injection_composition = None;
        well.inject_water = false;
    }
    let mut case = CompositionalCase::new(config).expect("admissible");
    let before = case.snapshot();
    let outcome = case.step(1.0);
    assert!(outcome.succeeded(), "{:?}", outcome.failure);
    let after = case.snapshot();
    let worst = before
        .pressure
        .iter()
        .zip(&after.pressure)
        .map(|(a, b)| (a - b).abs())
        .fold(0.0_f64, f64::max);
    let worst_sw = before
        .water
        .as_ref()
        .zip(after.water.as_ref())
        .map(|(a, b)| {
            a.saturation
                .iter()
                .zip(&b.saturation)
                .map(|(x, y)| (x - y).abs())
                .fold(0.0_f64, f64::max)
        })
        .unwrap_or(0.0);
    println!("SPE3 closed wells: max |dp| {worst:e} bar, max |dSw| {worst_sw:e}");
    // The engine holds one constant gradient; the EOS density varies over the 160 ft column.
    // A 1-day transient below 0.01 bar is that linearization, not a gravity initialization error.
    assert!(worst < 1e-2, "gravity transient {worst:e} bar");
    assert!(worst_sw < 1e-6, "water moved by {worst_sw:e}");
}
