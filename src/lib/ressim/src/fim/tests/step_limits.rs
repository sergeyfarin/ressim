//! #219: FIM honours the user's Timestep & Stability limits on every accepted step, from the
//! first. Each case is a one-cell model whose unlimited first FIM step is known to exceed the
//! limit under test, so each test fails on a controller that ignores the limits.

use crate::ReservoirSimulator;
use crate::fim::state::FimState;
use crate::fim::wells::build_well_topology;
use crate::pvt::{PvtRow, PvtTable};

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

/// The largest change of each phase saturation, `[S_w, S_o, S_g]`, in any cell over any accepted
/// substep since `start`, read from the cell states the simulator was given after each one.
/// Turn on the test-only record of each accepted substep's cell state.
fn record_accepted_cell_states(sim: &mut ReservoirSimulator) {
    sim.fim_test_accepted_cell_states = Some(Vec::new());
}

fn worst_cell_saturation_changes(sim: &ReservoirSimulator, start: [Vec<f64>; 3]) -> [f64; 3] {
    let states = sim
        .fim_test_accepted_cell_states
        .as_ref()
        .expect("call record_accepted_cell_states before stepping");
    assert!(!states.is_empty(), "no accepted FIM substep was recorded");
    let mut previous = start;
    let mut worst = [0.0_f64; 3];
    for state in states {
        for phase in 0..3 {
            for (new, old) in state[phase + 1].iter().zip(&previous[phase]) {
                worst[phase] = worst[phase].max((new - old).abs());
            }
            previous[phase] = state[phase + 1].clone();
        }
    }
    worst
}

fn saturations(sim: &ReservoirSimulator) -> [Vec<f64>; 3] {
    [
        sim.sat_water.clone(),
        sim.sat_oil.clone(),
        sim.sat_gas.clone(),
    ]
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
    record_accepted_cell_states(&mut sim);
    let start = saturations(&sim);
    sim.step(0.25);

    assert!(
        (sim.time_days - 0.25).abs() < 1e-12,
        "FIM must still reach the report time, reached {} d: {}",
        sim.time_days,
        sim.last_solver_warning
    );
    // Every cell, every phase, every accepted substep. Unlimited, a step moves S_w ~0.1.
    let worst = worst_cell_saturation_changes(&sim, start);
    assert!(
        worst
            .iter()
            .all(|&change| change <= 0.01 * (1.0 + LIMIT_SLACK)),
        "largest cell changes [S_w, S_o, S_g] {worst:?}, limit 0.01"
    );
    // The flood must actually have moved S_w well past one limit's worth.
    let swept = sim
        .rate_history()
        .last()
        .map(|point| point.avg_water_saturation);
    assert!(swept > Some(0.33), "field S_w only reached {swept:?}");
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

/// The one-cell producer started `excess_bar` above its 290 bar limit, with fluids stiff enough
/// that it relaxes to the limit in far less than a step: the pressure change is then nearly the
/// same at every step length, the case a linear `limit / change` retry cannot cut in budget.
fn near_bhp_producer(excess_bar: f64, compressibility: (f64, f64)) -> ReservoirSimulator {
    let mut sim = bhp_from_start_producer((1.0, 1.0, 5.0));
    sim.set_initial_pressure(290.0 + excess_bar);
    sim.set_fluid_compressibilities(compressibility.0, compressibility.1)
        .unwrap();
    sim.set_rock_properties(compressibility.0, 0.0, 1.0, 1.0)
        .unwrap();
    sim
}

fn worst_pressure_change(sim: &ReservoirSimulator, start_bar: f64) -> f64 {
    let mut previous = start_bar;
    let mut worst: f64 = 0.0;
    for point in sim.rate_history() {
        worst = worst.max((point.avg_reservoir_pressure - previous).abs());
        previous = point.avg_reservoir_pressure;
    }
    worst
}

#[test]
fn fim_step_limits_pressure_cap_holds_when_the_change_barely_shrinks_with_dt() {
    // A 1.01 bar relaxation with a time constant near 1e-4 d: the linear retry rule cut dt by
    // 0.891 a time and accepted 1.0056 bar at 6.5e-3 d after 32 retries (Codex, PR #224).
    let mut sim = near_bhp_producer(1.01, (1e-6, 1e-7));
    sim.step(0.25);

    assert!(
        (sim.time_days - 0.25).abs() < 1e-12,
        "FIM must still reach the report time, reached {} d: {}",
        sim.time_days,
        sim.last_solver_warning
    );
    let worst = worst_pressure_change(&sim, 291.01);
    assert!(
        worst <= 1.0 * (1.0 + LIMIT_SLACK),
        "an accepted substep moved pressure {worst} bar, limit 1 bar"
    );
    assert!(
        sim.last_solver_warning.is_empty(),
        "{}",
        sim.last_solver_warning
    );
}

#[test]
fn fim_step_limits_warn_when_even_the_minimum_step_exceeds_a_limit() {
    // Stiff enough that the 1.01 bar drop is complete within the 1e-6 d minimum step: no step
    // length honours the cap, so FIM takes the minimum step and says so.
    let mut sim = near_bhp_producer(1.01, (1e-11, 1e-12));
    sim.step(0.25);

    assert!(
        (sim.time_days - 0.25).abs() < 1e-12,
        "FIM must still reach the report time, reached {} d: {}",
        sim.time_days,
        sim.last_solver_warning
    );
    let first = &sim.rate_history()[0];
    assert!(
        first.time <= 1e-6 * (1.0 + 1e-9),
        "the over-limit step must be the minimum step, ended at {} d",
        first.time
    );
    assert!(
        sim.last_solver_warning.contains("minimum step")
            && sim.last_solver_warning.contains("user-pressure-change"),
        "missing warning: '{}'",
        sim.last_solver_warning
    );
}

/// One cell of oil at its 150 bar bubble point, produced on an 80 bar BHP. Gas comes out of
/// solution, so S_g rises, and the water, immobile at its 0.1 connate saturation, swells with
/// the pore space shrinking round it (c_w 5e-3, c_r 2e-3 /bar), so S_w rises too: S_o falls by
/// both. Without the oil term a 0.02 cap let S_o move 0.0238 while S_w moved 0.0129 and S_g
/// 0.0149.
fn bubble_point_depletion_cell(stability: (f64, f64, f64)) -> ReservoirSimulator {
    let mut sim = ReservoirSimulator::new(1, 1, 1, 0.2);
    sim.set_fim_enabled(true);
    sim.set_three_phase_rel_perm_props(0.10, 0.10, 0.05, 0.05, 0.10, 2.0, 2.0, 1.5, 0.8, 0.9, 0.7)
        .unwrap();
    sim.set_three_phase_mode_enabled(true);
    sim.set_initial_pressure(150.0);
    sim.set_initial_saturation(0.10);
    sim.set_initial_gas_saturation(0.0);
    sim.set_fluid_compressibilities(1e-5, 5e-3).unwrap();
    sim.set_rock_properties(2e-3, 0.0, 1.0, 1.0).unwrap();
    let row = |p_bar, rs_m3m3, bo_m3m3, mu_o_cp, bg_m3m3, mu_g_cp| PvtRow {
        p_bar,
        rs_m3m3,
        bo_m3m3,
        mu_o_cp,
        bg_m3m3,
        mu_g_cp,
    };
    sim.pvt_table = Some(PvtTable::new(
        vec![
            row(100.0, 5.0, 1.08, 1.5, 0.01, 0.02),
            row(150.0, 15.0, 1.12, 1.2, 0.006, 0.025),
            row(200.0, 15.0, 1.119, 1.3, 0.0045, 0.03),
        ],
        sim.pvt.c_o,
    ));
    sim.set_initial_rs(15.0);
    sim.set_cell_dimensions_per_layer(200.0, 200.0, vec![20.0])
        .unwrap();
    sim.set_permeability_per_layer(vec![500.0], vec![500.0], vec![500.0])
        .unwrap();
    sim.set_gravity_enabled(false);
    sim.set_stability_params(stability.0, stability.1, stability.2);
    sim.add_well(0, 0, 0, 80.0, 0.1, 0.0, false).unwrap();
    sim
}

#[test]
fn fim_step_limits_saturation_cap_counts_the_oil_change() {
    // Codex, PR #224: with the cap at 0.02 a step moved S_w +0.0033 and S_g +0.0174, each inside
    // it, while S_o fell 0.0207.
    let mut sim = bubble_point_depletion_cell((0.02, 2_000.0, 5.0));
    record_accepted_cell_states(&mut sim);
    let start = saturations(&sim);
    for _ in 0..4 {
        sim.step(10.0);
    }

    assert!(
        (sim.time_days - 40.0).abs() < 1e-12,
        "FIM must still reach the report time, reached {} d: {}",
        sim.time_days,
        sim.last_solver_warning
    );
    let worst = worst_cell_saturation_changes(&sim, start);
    assert!(
        worst
            .iter()
            .all(|&change| change <= 0.02 * (1.0 + LIMIT_SLACK)),
        "largest cell changes [S_w, S_o, S_g] {worst:?}, limit 0.02"
    );
    // Gas must actually have come out of solution well past one limit's worth.
    assert!(sim.sat_gas[0] > 0.06, "S_g only reached {}", sim.sat_gas[0]);
    assert!(
        sim.sat_water[0] > 0.12,
        "S_w only reached {}",
        sim.sat_water[0]
    );
}
