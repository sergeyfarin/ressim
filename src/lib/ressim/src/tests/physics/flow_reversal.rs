//! IMPES with face flows that reverse within a substep (#321).
//!
//! A rate producer alternates between 10 and 600 m³/day every 0.02 d beside a BHP producer and
//! a water injector, so the faces between them change direction all the time. No well reaches a
//! BHP limit.

use crate::ReservoirSimulator;

const INITIAL_PRESSURE_BAR: f64 = 300.0;
const INITIAL_SW: f64 = 0.3;
const RESIDUAL_OIL: f64 = 0.1;
const PORE_VOLUME_M3: f64 = 20.0;
const OIL_FVF: f64 = 1.1;
const OIL_COMPRESSIBILITY: f64 = 1e-4;
const WATER_COMPRESSIBILITY: f64 = 1e-5;
const ROCK_COMPRESSIBILITY: f64 = 1e-5;
const GAS_COMPRESSIBILITY: f64 = 1e-3;

fn swinging_producer_grid() -> ReservoirSimulator {
    let mut sim = ReservoirSimulator::new(3, 3, 2, 0.2);
    sim.set_fim_enabled(false);
    sim.set_cell_dimensions(10.0, 10.0, 1.0).unwrap();
    sim.set_fluid_properties(1.0, 0.5).unwrap();
    sim.set_fluid_compressibilities(OIL_COMPRESSIBILITY, WATER_COMPRESSIBILITY)
        .unwrap();
    sim.set_rock_properties(ROCK_COMPRESSIBILITY, 0.0, OIL_FVF, 1.0)
        .unwrap();
    sim.set_initial_pressure(INITIAL_PRESSURE_BAR);
    sim.set_rel_perm_props(0.1, RESIDUAL_OIL, 2.0, 2.0, 1.0, 1.0)
        .unwrap();
    sim.set_capillary_params(0.0, 2.0).unwrap();
    sim.set_initial_saturation(INITIAL_SW);
    sim.set_gravity_enabled(false);
    sim.set_stability_params(0.1, 75.0, 0.75);
    sim.set_well_control_modes("pressure".to_string(), "rate".to_string());
    sim.set_well_bhp_limits(0.0, 600.0).unwrap();
    sim.set_permeability_per_layer(vec![400.0, 130.0], vec![400.0, 130.0], vec![40.0, 13.0])
        .unwrap();
    for (i, j, k, bhp, injector, id) in [
        (2, 1, 0, 50.0, false, "swinging"),
        (1, 2, 1, 290.0, false, "steady"),
        (2, 2, 0, 400.0, true, "injector"),
        (2, 2, 1, 400.0, true, "injector"),
    ] {
        sim.add_well_with_id(i, j, k, bhp, 0.1, 0.0, injector, id.to_string())
            .unwrap();
    }
    for (id, bhp) in [("steady", 290.0), ("injector", 400.0)] {
        sim.set_well_schedule(
            id.to_string(),
            "pressure".to_string(),
            f64::NAN,
            f64::NAN,
            bhp,
            true,
        )
        .unwrap();
    }
    sim
}

/// Water, oil and free gas [Sm³] from the fluid laws of the fixture, not from the engine's.
fn inventory_sm3(sim: &ReservoirSimulator) -> [f64; 3] {
    let mut inventory = [0.0; 3];
    for id in 0..sim.pressure.len() {
        let dp = sim.pressure[id] - INITIAL_PRESSURE_BAR;
        let pore_volume = PORE_VOLUME_M3 * (ROCK_COMPRESSIBILITY * dp).exp();
        let x = WATER_COMPRESSIBILITY * dp;
        inventory[0] += sim.sat_water[id] * pore_volume * (1.0 + x + 0.5 * x * x);
        inventory[1] += sim.sat_oil[id] * pore_volume * (OIL_COMPRESSIBILITY * dp).exp() / OIL_FVF;
        inventory[2] += sim.sat_gas[id] * pore_volume * (GAS_COMPRESSIBILITY * dp).exp();
    }
    inventory
}

/// Alternate the producer's rate for `reports` reports of 0.02 d. After each one, no cell may
/// hold less oil than its residual saturation. At the end the component balances must close.
fn assert_swings_keep_residual_oil_and_inventory(mut sim: ReservoirSimulator, reports: usize) {
    let initial = inventory_sm3(&sim);
    for report in 0..reports {
        let rate = if report % 2 == 1 { 600.0 } else { 10.0 };
        sim.set_well_schedule(
            "swinging".to_string(),
            "rate".to_string(),
            rate,
            f64::NAN,
            50.0,
            true,
        )
        .unwrap();
        sim.step(0.02);
        let end = 0.02 * (report + 1) as f64;
        assert!(
            (sim.get_time() - end).abs() < 1e-9 && sim.last_solver_warning.is_empty(),
            "reached {} of {end} d: {}",
            sim.get_time(),
            sim.last_solver_warning
        );
        let lowest = sim.sat_oil.iter().copied().fold(f64::INFINITY, f64::min);
        assert!(
            lowest >= RESIDUAL_OIL - 1e-6,
            "a cell was drained to So = {lowest} at t = {end} d"
        );
    }

    let mut produced = [0.0; 3];
    let mut previous_time = 0.0;
    for point in sim.rate_history() {
        let dt = point.time - previous_time;
        previous_time = point.time;
        produced[0] +=
            (point.total_production_liquid - point.total_production_oil - point.total_injection)
                * dt;
        produced[1] += point.total_production_oil * dt;
        produced[2] += point.total_production_gas * dt;
        assert_eq!(point.producer_bhp_limited_fraction, 0.0);
    }
    let last = inventory_sm3(&sim);
    for (phase, name) in ["water", "oil", "gas"].into_iter().enumerate() {
        let error = last[phase] + produced[phase] - initial[phase];
        assert!(
            error.abs() <= 1e-6 * initial[phase],
            "{name}: {error} Sm³ of {} appeared",
            initial[phase]
        );
    }
}

#[test]
fn physics_flow_reversal_impes_two_phase_keeps_residual_oil_and_inventory() {
    assert_swings_keep_residual_oil_and_inventory(swinging_producer_grid(), 500);
}

#[test]
fn physics_flow_reversal_impes_three_phase_keeps_residual_oil_and_inventory() {
    let mut sim = swinging_producer_grid();
    sim.set_initial_saturation(0.15);
    sim.set_three_phase_rel_perm_props(
        0.1,
        RESIDUAL_OIL,
        0.05,
        0.05,
        RESIDUAL_OIL,
        2.0,
        2.0,
        1.5,
        1.0,
        1.0,
        0.8,
    )
    .unwrap();
    sim.set_gas_fluid_properties(0.02, GAS_COMPRESSIBILITY, 150.0)
        .unwrap();
    sim.set_three_phase_mode_enabled(true);
    sim.set_injected_fluid("water").unwrap();
    sim.set_initial_gas_saturation(0.1);
    assert_swings_keep_residual_oil_and_inventory(sim, 600);
}
