//! #219: FIM honours the user's Timestep & Stability limits on every accepted step, from the
//! first. Each case is a one-cell model whose unlimited first FIM step is known to exceed the
//! limit under test, so each test fails on a controller that ignores the limits.

use crate::ReservoirSimulator;
use crate::fim::state::FimState;
use crate::fim::wells::build_well_topology;

/// Relative slack on a limit: the controller compares the same doubles it reports.
const LIMIT_SLACK: f64 = 1e-9;

/// The #209/#216 one-cell producer (10 x 10 x 1 m, phi 0.2, 300 bar, S_w 0.3, 290 bar limit)
/// with a 20 m³/day target, above its 12.3 m³/day deliverability: on BHP from the first step,
/// relaxing 10 bar with a time constant of about 1.2e-3 d. Unlimited, FIM's first 0.0625 d step
/// drops 9.81 bar.
fn bhp_from_start_producer(stability: (f64, f64, f64)) -> ReservoirSimulator {
    let mut sim = ReservoirSimulator::new(1, 1, 1, 0.2);
    sim.set_fim_enabled(true);
    sim.set_cell_dimensions(10.0, 10.0, 1.0).unwrap();
    sim.set_fluid_properties(1.0, 0.5).unwrap();
    sim.set_fluid_compressibilities(1e-4, 1e-5).unwrap();
    sim.set_rock_properties(1e-6, 0.0, 1.0, 1.0).unwrap();
    sim.set_fluid_densities(800.0, 1000.0).unwrap();
    sim.set_initial_pressure(300.0);
    sim.set_initial_saturation(0.3);
    sim.set_capillary_params(0.0, 2.0).unwrap();
    sim.set_gravity_enabled(false);
    sim.set_rel_perm_props(0.1, 0.1, 2.0, 2.0, 1.0, 1.0)
        .unwrap();
    sim.set_stability_params(stability.0, stability.1, stability.2);
    sim.set_well_control_modes("pressure".to_string(), "rate".to_string());
    sim.set_target_well_rates(350.0, 20.0).unwrap();
    sim.set_target_well_surface_rates(0.0, 0.0).unwrap();
    sim.set_well_bhp_limits(0.0, 500.0).unwrap();
    sim.set_permeability_per_layer(vec![100.0], vec![100.0], vec![10.0])
        .unwrap();
    sim.add_well_with_id(0, 0, 0, 290.0, 0.1, 0.0, false, "producer-main".to_string())
        .unwrap();
    sim.set_well_schedule(
        "producer-main".to_string(),
        "rate".to_string(),
        20.0,
        f64::NAN,
        290.0,
        true,
    )
    .unwrap();
    sim
}

/// Two of those cells in a row, a 20 m³/day water injector in the first and a 290 bar producer
/// in the second (wells cannot share a cell): water sweeps the 40 m³ of pore volume, so S_w
/// rises by tenths within a quarter day. Unlimited, FIM's steps grow until each moves S_w by its
/// internal 0.2 target.
fn injector_producer_pair(stability: (f64, f64, f64)) -> ReservoirSimulator {
    let mut sim = ReservoirSimulator::new(2, 1, 1, 0.2);
    sim.set_fim_enabled(true);
    sim.set_cell_dimensions(10.0, 10.0, 1.0).unwrap();
    sim.set_fluid_properties(1.0, 0.5).unwrap();
    sim.set_fluid_compressibilities(1e-4, 1e-5).unwrap();
    sim.set_rock_properties(1e-6, 0.0, 1.0, 1.0).unwrap();
    sim.set_fluid_densities(800.0, 1000.0).unwrap();
    sim.set_initial_pressure(300.0);
    sim.set_initial_saturation(0.3);
    sim.set_capillary_params(0.0, 2.0).unwrap();
    sim.set_gravity_enabled(false);
    sim.set_rel_perm_props(0.1, 0.1, 2.0, 2.0, 1.0, 1.0)
        .unwrap();
    sim.set_stability_params(stability.0, stability.1, stability.2);
    sim.set_well_control_modes("rate".to_string(), "pressure".to_string());
    sim.set_target_well_rates(20.0, 0.0).unwrap();
    sim.set_target_well_surface_rates(0.0, 0.0).unwrap();
    sim.set_well_bhp_limits(0.0, 500.0).unwrap();
    sim.set_permeability_per_layer(vec![100.0], vec![100.0], vec![10.0])
        .unwrap();
    sim.add_well_with_id(0, 0, 0, 500.0, 0.1, 0.0, true, "injector-main".to_string())
        .unwrap();
    sim.add_well_with_id(1, 0, 0, 290.0, 0.1, 0.0, false, "producer-main".to_string())
        .unwrap();
    sim
}

fn step_limit_retries(sim: &ReservoirSimulator) -> u32 {
    sim.fim_step_stats_history()
        .iter()
        .map(|stats| stats.step_limit_retries.unwrap_or(0))
        .sum()
}

#[test]
fn fim_step_limits_pressure_cap_binds_from_the_first_accepted_step() {
    let mut sim = bhp_from_start_producer((1.0, 1.0, 5.0));
    sim.step(0.0625);

    assert!(
        (sim.time_days - 0.0625).abs() < 1e-12,
        "FIM must still reach the report time, reached {} d: {}",
        sim.time_days,
        sim.last_solver_warning
    );
    let mut previous = 300.0;
    for (k, point) in sim.rate_history().iter().enumerate() {
        let dp = (point.avg_reservoir_pressure - previous).abs();
        assert!(
            dp <= 1.0 * (1.0 + LIMIT_SLACK),
            "accepted substep {k} ending at t={} d moved pressure {dp} bar, limit 1 bar",
            point.time
        );
        previous = point.avg_reservoir_pressure;
    }
    // Unlimited, one 0.0625 d step drops 9.81 bar; here the cap must have cut steps short.
    assert!(
        sim.rate_history().len() >= 9,
        "{} substeps",
        sim.rate_history().len()
    );
    assert!(step_limit_retries(&sim) > 0);
}

#[test]
fn fim_step_limits_saturation_cap_binds_on_every_accepted_step() {
    let mut sim = injector_producer_pair((0.01, 2_000.0, 5.0));
    sim.step(0.25);

    assert!(
        (sim.time_days - 0.25).abs() < 1e-12,
        "FIM must still reach the report time, reached {} d: {}",
        sim.time_days,
        sim.last_solver_warning
    );
    // The history reports the field-average S_w, which moves no more than the largest cell does:
    // a necessary condition of the per-cell limit. Unlimited, it moves ~0.1 in one step.
    let mut previous = 0.3;
    for (k, point) in sim.rate_history().iter().enumerate() {
        let dsw = (point.avg_water_saturation - previous).abs();
        assert!(
            dsw <= 0.01 * (1.0 + LIMIT_SLACK),
            "accepted substep {k} ending at t={} d moved S_w by {dsw}, limit 0.01",
            point.time
        );
        previous = point.avg_water_saturation;
    }
    // The flood must actually have moved S_w well past one limit's worth.
    assert!(previous > 0.33, "S_w only reached {previous}");
    // Unlimited, one 0.25 d step moves it 0.089: the cap must have split the report step.
    assert!(
        sim.rate_history().len() >= 4,
        "{} substeps",
        sim.rate_history().len()
    );
}

#[test]
fn fim_step_limits_rate_cap_binds_from_the_first_accepted_step() {
    let mut sim = bhp_from_start_producer((1.0, 2_000.0, 0.05));
    let start = FimState::from_simulator(&sim);
    let topology = build_well_topology(&sim);
    let q_start: f64 = topology.wells[0]
        .perforation_indices
        .iter()
        .map(|&perf| start.perforation_primary_value(perf))
        .sum();
    assert!(q_start > 12.0, "start rate {q_start} m³/day");

    sim.step(0.0625);

    assert!(
        (sim.time_days - 0.0625).abs() < 1e-12,
        "FIM must still reach the report time, reached {} d: {}",
        sim.time_days,
        sim.last_solver_warning
    );
    let mut previous = q_start;
    for (k, point) in sim.rate_history().iter().enumerate() {
        let q = point.total_production_liquid_reservoir;
        let change = (q - previous).abs() / (previous.abs() + 1.0);
        assert!(
            change <= 0.05 * (1.0 + LIMIT_SLACK),
            "accepted substep {k} ending at t={} d changed the rate {previous} -> {q} m³/day \
             ({change} of q_old + 1), limit 0.05",
            point.time
        );
        previous = q;
    }
    assert!(step_limit_retries(&sim) > 0);
}
