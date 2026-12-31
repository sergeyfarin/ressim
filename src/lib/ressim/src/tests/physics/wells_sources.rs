use crate::ReservoirSimulator;
use crate::pvt::{PvtRow, PvtTable};

#[test]
fn physics_wells_sources_gas_injection_surface_totals_match_target_on_both_solvers() {
    fn run_case(fim_enabled: bool) -> f64 {
        let mut sim = ReservoirSimulator::new(1, 1, 1, 0.2);
        sim.set_fim_enabled(fim_enabled);
        sim.set_three_phase_rel_perm_props(
            0.10, 0.10, 0.05, 0.05, 0.10, 2.0, 2.0, 1.5, 0.8, 0.9, 0.7,
        )
        .unwrap();
        sim.set_three_phase_mode_enabled(true);
        sim.set_injected_fluid("gas").unwrap();
        sim.set_gas_fluid_properties(0.02, 1e-4, 10.0).unwrap();
        sim.set_initial_pressure(100.0);
        sim.set_initial_saturation(0.10);
        sim.pvt_table = Some(PvtTable::new(
            vec![PvtRow {
                p_bar: 100.0,
                rs_m3m3: 0.0,
                bo_m3m3: 1.2,
                mu_o_cp: 1.0,
                bg_m3m3: 0.25,
                mu_g_cp: 0.02,
            }],
            sim.pvt.c_o,
        ));
        sim.set_well_control_modes("rate".to_string(), "bhp".to_string());
        sim.set_target_well_surface_rates(120.0, 0.0).unwrap();
        sim.set_well_bhp_limits(0.0, 1.0e9).unwrap();
        sim.add_well(0, 0, 0, 100.0, 0.1, 0.0, true).unwrap();

        sim.step(0.1);
        assert!(
            sim.last_solver_warning.is_empty(),
            "surface-rate injector case emitted solver warning for fim_enabled={}: {}",
            fim_enabled,
            sim.last_solver_warning
        );

        sim.rate_history
            .last()
            .expect("rate history should have an entry")
            .total_injection
    }

    for fim_enabled in [false, true] {
        let total_injection = run_case(fim_enabled);
        let rel_diff = ((total_injection - 120.0) / 120.0).abs();
        assert!(
            rel_diff <= 0.10,
            "solver should keep gas injector surface total near target: fim_enabled={} total={} rel_diff={}",
            fim_enabled,
            total_injection,
            rel_diff
        );
    }
}

/// Rock and fluid from the #209/#216 worker payload.
fn producer_switch_grid(nx: usize, fim_enabled: bool) -> ReservoirSimulator {
    let mut sim = ReservoirSimulator::new(nx, 1, 1, 0.2);
    sim.set_fim_enabled(fim_enabled);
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
    sim.set_stability_params(0.1, 75.0, 0.75);
    sim.set_well_control_modes("pressure".to_string(), "rate".to_string());
    sim.set_target_well_surface_rates(0.0, 0.0).unwrap();
    sim.set_well_bhp_limits(0.0, 500.0).unwrap();
    sim.set_permeability_per_layer(vec![100.0], vec![100.0], vec![10.0])
        .unwrap();
    sim
}

fn one_cell_rate_producer(fim_enabled: bool, target_m3_day: f64) -> ReservoirSimulator {
    let mut sim = producer_switch_grid(1, fim_enabled);
    sim.set_target_well_rates(350.0, target_m3_day).unwrap();
    sim.add_well_with_id(0, 0, 0, 290.0, 0.1, 0.0, false, "producer-main".to_string())
        .unwrap();
    sim.set_well_schedule(
        "producer-main".to_string(),
        "rate".to_string(),
        target_m3_day,
        f64::NAN,
        290.0,
        true,
    )
    .unwrap();
    sim
}

/// Peaceman well index without mobility for the square, isotropic fixture cell.
fn producer_switch_well_index() -> f64 {
    8.526_988_8e-3 * 2.0 * std::f64::consts::PI * 100.0 / (0.28 * 10.0 / 2.0_f64.sqrt() / 0.1).ln()
}

/// Surface oil in place from the cell state, through the documented property laws rather than
/// the engine's inventory code: PV = PV_ref exp(c_r dp), B_o = B_o,ref exp(-c_o dp), dp from 300.
fn one_cell_oil_in_place_sm3(sim: &ReservoirSimulator) -> f64 {
    let p = sim.pressure[0];
    let pore_volume = 10.0 * 10.0 * 1.0 * 0.2 * crate::math::exp(1e-6 * (p - 300.0));
    let b_o = crate::math::exp(-1e-4 * (p - 300.0));
    (1.0 - sim.sat_water[0]) * pore_volume / b_o
}

#[test]
fn physics_wells_sources_impes_producer_crosses_minimum_bhp() {
    const BHP_MIN: f64 = 290.0;
    for (target, report_dt) in [(1.0, 1.0), (1.0, 0.0625), (0.025, 0.0625)] {
        let mut sim = one_cell_rate_producer(false, target);
        let mut previous_time = 0.0;
        let mut previous_sw = 0.3;
        let mut produced_oil = 0.0;
        let mut produced_water = 0.0;
        let mut saw_rate = false;
        let mut saw_bhp = false;

        // Begin with a report before the switch to observe both sides even when the
        // following report is much longer than the depletion transient.
        let mut report_time = report_dt / 128.0;
        sim.step(report_time);
        while report_time < 2.0 {
            let dt = report_dt.min(2.0 - report_time);
            sim.step(dt);
            report_time += dt;
            assert!(
                (sim.get_time() - report_time).abs() < 1e-12 && sim.last_solver_warning.is_empty(),
                "target {target}, report {report_dt}: reached {} of {report_time} d, {}",
                sim.get_time(),
                sim.last_solver_warning
            );
        }

        for point in sim.rate_history() {
            // Independent Peaceman PI for the fixture's square, isotropic cell,
            // with mobilities from the beginning of each IMPES substep.
            let se: f64 = (previous_sw - 0.1) / 0.8;
            let mobility = (1.0 - se).powi(2) + se.powi(2) / 0.5;
            let pi = producer_switch_well_index() * mobility;
            let pressure = point.avg_reservoir_pressure;
            let deliverable = pi * (pressure - BHP_MIN).max(0.0);
            let rate = point.total_production_liquid_reservoir;
            assert!(pressure.is_finite() && pressure >= BHP_MIN - 1e-6);
            assert!((rate - target.min(deliverable)).abs() < 1e-8);
            if point.producer_bhp_limited_fraction == 1.0 {
                saw_bhp = true;
                assert!(deliverable <= target + 1e-8);
            } else {
                assert_eq!(point.producer_bhp_limited_fraction, 0.0);
                assert!(!saw_bhp && deliverable >= target - 1e-8);
                saw_rate = true;
            }

            let dt = point.time - previous_time;
            produced_oil += point.total_production_oil * dt;
            produced_water += (point.total_production_liquid - point.total_production_oil) * dt;
            previous_time = point.time;
            previous_sw = point.avg_water_saturation;
        }
        assert!(saw_rate && saw_bhp);
        assert_eq!(sim.wells[0].flowing_bhp, Some(BHP_MIN));
        assert!((sim.pressure[0] - BHP_MIN).abs() < 1e-3);

        let dp = sim.pressure[0] - 300.0;
        let pv = 20.0 * crate::math::exp(1e-6 * dp);
        let x = 1e-5 * dp;
        let water_in_place = sim.sat_water[0] * pv * (1.0 + x + 0.5 * x * x);
        assert!((one_cell_oil_in_place_sm3(&sim) + produced_oil - 14.0).abs() < 14e-6);
        assert!((water_in_place + produced_water - 6.0).abs() < 14e-6);
    }
}

#[test]
fn physics_wells_sources_impes_zero_target_allows_neighbour_to_drain_below_floor() {
    let mut sim = producer_switch_grid(3, false);
    for (cell, id, target, floor) in [(0, "shut", 0.0, 290.0), (2, "drain", 5.0, 250.0)] {
        sim.add_well_with_id(cell, 0, 0, floor, 0.1, 0.0, false, id.to_string())
            .unwrap();
        sim.set_well_schedule(
            id.to_string(),
            "rate".to_string(),
            target,
            f64::NAN,
            floor,
            true,
        )
        .unwrap();
    }
    sim.test_completion_rates = Some(Vec::new());

    for day in 1..=3 {
        sim.step(1.0);
        assert!(
            (sim.get_time() - f64::from(day)).abs() < 1e-12 && sim.last_solver_warning.is_empty(),
            "reached {} of {day} d: {}",
            sim.get_time(),
            sim.last_solver_warning
        );
    }
    assert!(sim.pressure[0] < 290.0 && sim.wells[0].flowing_bhp == Some(290.0));
    let completion_rates = sim.test_completion_rates.as_ref().unwrap();
    assert!(
        completion_rates
            .iter()
            .all(|point| point.rates[0] == [0.0; 4])
    );
    assert!(completion_rates.iter().any(|point| point.rates[1][1] > 0.0));
}

#[test]
fn physics_wells_sources_impes_rate_drop_can_retry_long_reports() {
    for (target, report_dt) in [
        (3.075, 100.0),
        (3.014, 365.0),
        (3.075, 365.0),
        (3.136, 365.0),
    ] {
        let mut sim = one_cell_rate_producer(false, target);
        for report in 1..=2 {
            sim.step(report_dt);
            assert!(
                (sim.get_time() - report_dt * f64::from(report)).abs() < 1e-9
                    && sim.last_solver_warning.is_empty(),
                "target {target}, report {report_dt} d: reached {} d, {}",
                sim.get_time(),
                sim.last_solver_warning
            );
        }
        assert_eq!(sim.wells[0].flowing_bhp, Some(290.0));
        assert!((sim.pressure[0] - 290.0).abs() < 1e-3);
    }
}

#[test]
fn physics_wells_sources_impes_saturated_retry_when_producer_returns_to_rate() {
    let mut sim = producer_switch_grid(5, false);
    sim.set_initial_pressure(280.0);
    sim.add_well_with_id(0, 0, 0, 290.0, 0.1, 0.0, false, "producer".to_string())
        .unwrap();
    sim.set_well_schedule(
        "producer".to_string(),
        "rate".to_string(),
        0.96,
        f64::NAN,
        290.0,
        true,
    )
    .unwrap();
    sim.add_well(4, 0, 0, 400.0, 0.1, 0.0, true).unwrap();

    for report in 1..=5 {
        sim.step(30.0);
        assert!(
            (sim.get_time() - 30.0 * f64::from(report)).abs() < 1e-9
                && sim.last_solver_warning.is_empty(),
            "reached {} d: {}",
            sim.get_time(),
            sim.last_solver_warning
        );
    }

    let history = sim.rate_history();
    assert_eq!(history.first().unwrap().producer_bhp_limited_fraction, 1.0);
    let final_point = history.last().unwrap();
    assert_eq!(final_point.producer_bhp_limited_fraction, 0.0);
    assert!((final_point.total_production_liquid_reservoir - 0.96).abs() < 1e-8);
}

#[test]
fn physics_wells_sources_impes_saturated_retry_during_bhp_depletion() {
    let mut sim = one_cell_rate_producer(false, 20.0);
    for report in 1..=2 {
        sim.step(100.0);
        assert!(
            (sim.get_time() - 100.0 * f64::from(report)).abs() < 1e-9
                && sim.last_solver_warning.is_empty(),
            "reached {} d: {}",
            sim.get_time(),
            sim.last_solver_warning
        );
    }

    let history = sim.rate_history();
    assert!(
        history
            .iter()
            .all(|point| point.producer_bhp_limited_fraction == 1.0)
    );
    assert_eq!(sim.wells[0].flowing_bhp, Some(290.0));
    assert!((sim.pressure[0] - 290.0).abs() < 1e-3);
}

#[test]
fn physics_wells_sources_impes_three_phase_surface_oil_target_crosses_minimum_bhp() {
    const TARGET: f64 = 0.5;
    const FLOOR: f64 = 290.0;
    let mut sim = one_cell_rate_producer(false, 0.0);
    sim.set_three_phase_rel_perm_props(0.10, 0.10, 0.05, 0.05, 0.10, 2.0, 2.0, 1.5, 0.8, 0.9, 0.7)
        .unwrap();
    sim.set_three_phase_mode_enabled(true);
    sim.set_initial_gas_saturation(0.15);
    sim.pvt_table = Some(PvtTable::new(
        vec![PvtRow {
            p_bar: 300.0,
            rs_m3m3: 0.0,
            bo_m3m3: 1.25,
            mu_o_cp: 1.0,
            bg_m3m3: 0.025,
            mu_g_cp: 0.05,
        }],
        sim.pvt.c_o,
    ));
    sim.set_well_schedule(
        "producer-main".to_string(),
        "rate".to_string(),
        0.0,
        TARGET,
        FLOOR,
        true,
    )
    .unwrap();
    let (mut pressure, mut sw, mut sg) = (300.0, 0.3, 0.15);
    let mut saw_rate = false;
    let mut saw_bhp = false;
    for report in 1..=100 {
        sim.step(0.005);
        assert!((sim.get_time() - 0.005 * f64::from(report)).abs() < 1e-12);
        assert!(
            sim.last_solver_warning.is_empty(),
            "{}",
            sim.last_solver_warning
        );
    }
    for point in sim.rate_history() {
        // The PI's total mobility cancels with the denominator of the oil
        // fraction. Only the old oil mobility/FVF and the solved drawdown remain.
        let k_ro = sim.scal_3p.as_ref().unwrap().k_ro_stone2(sw, sg);
        let oil_mobility = k_ro / sim.get_mu_o_cell(0, pressure);
        let oil_fvf = sim.get_b_o_cell(0, pressure);
        let drawdown = (point.avg_reservoir_pressure - FLOOR).max(0.0);
        let deliverable = producer_switch_well_index() * oil_mobility * drawdown / oil_fvf;
        let expected = TARGET.min(deliverable);
        assert!(
            (point.total_production_oil - expected).abs() < 1e-8,
            "t={} d: delivered {} Sm³/day, expected {expected}",
            point.time,
            point.total_production_oil
        );
        if point.producer_bhp_limited_fraction == 1.0 {
            saw_bhp = true;
            assert!(deliverable <= TARGET + 1e-8);
        } else {
            saw_rate = true;
            assert!(deliverable >= TARGET - 1e-8 && point.total_production_gas > 0.0);
        }
        (pressure, sw, sg) = (
            point.avg_reservoir_pressure,
            point.avg_water_saturation,
            point.avg_gas_saturation,
        );
    }
    assert!(saw_rate && saw_bhp);
    assert_eq!(sim.wells[0].flowing_bhp, Some(FLOOR));
}

/// #216: a producer whose target the cell can sustain for the whole run stays on rate, delivers
/// its target and follows the closed-cell ODE. The oracle values are
/// `python3 tools/blackoil_control_switch/oracle.py tools/blackoil_control_switch/ladder.json`,
/// target `stay` (0.0037 m3/day, which the oracle switches to the 290 bar floor only at ~4 d):
/// p(1 d) = 297.5000354642 bar, p(2 d) = 295.0001418371 bar, cumulative surface oil
/// 3.0269874768e-3 and 6.0534044743e-3 Sm3. Bands are #216's: cumulative oil to 0.1 %, closure
/// to 1e-6 of oil in place. The pressure band is twice the largest error either solver showed at
/// this one-day report step (5.0e-4 bar).
#[test]
fn physics_wells_sources_rate_producer_on_target_matches_closed_cell_ode_on_both_solvers() {
    const TARGET: f64 = 0.0037;
    const ORACLE: [(f64, f64, f64); 2] = [
        (1.0, 297.500_035_464_2, 3.026_987_476_8e-3),
        (2.0, 295.000_141_837_1, 6.053_404_474_3e-3),
    ];
    for fim_enabled in [false, true] {
        let mut sim = one_cell_rate_producer(fim_enabled, TARGET);
        let oil_in_place_0 = one_cell_oil_in_place_sm3(&sim);
        let mut cumulative_oil = 0.0;
        let mut t_prev = 0.0;
        for (t_report, p_oracle, cum_oracle) in ORACLE {
            sim.step(1.0);
            assert!(
                (sim.get_time() - t_report).abs() < 1e-12,
                "fim_enabled={fim_enabled}: reached {} d of {t_report} d",
                sim.get_time()
            );
            for point in sim.rate_history().iter().filter(|p| p.time > t_prev) {
                let previous = sim
                    .rate_history()
                    .iter()
                    .rev()
                    .find(|q| q.time < point.time)
                    .map_or(0.0, |q| q.time);
                cumulative_oil += point.total_production_oil * (point.time - previous);
                assert_eq!(
                    point.producer_bhp_limited_fraction, 0.0,
                    "fim_enabled={fim_enabled}: switched to BHP at {} d",
                    point.time
                );
                let rate_error = (point.total_production_liquid_reservoir - TARGET).abs() / TARGET;
                assert!(
                    rate_error < 1e-6,
                    "fim_enabled={fim_enabled}: liquid rate {} at {} d, target {TARGET}",
                    point.total_production_liquid_reservoir,
                    point.time
                );
            }
            t_prev = t_report;
            let p = sim.pressure[0];
            assert!(
                (p - p_oracle).abs() < 1e-3,
                "fim_enabled={fim_enabled}: p({t_report} d) = {p}, oracle {p_oracle}"
            );
            let cum_error = (cumulative_oil - cum_oracle).abs() / cum_oracle;
            assert!(
                cum_error < 1e-3,
                "fim_enabled={fim_enabled}: cumulative oil {cumulative_oil} at {t_report} d, oracle {cum_oracle}"
            );
            let closure = (one_cell_oil_in_place_sm3(&sim) - (oil_in_place_0 - cumulative_oil))
                .abs()
                / oil_in_place_0;
            assert!(
                closure < 1e-6,
                "fim_enabled={fim_enabled}: oil closure {closure:e} at {t_report} d"
            );
        }
    }
}

/// #216: a zero producer target produces nothing and leaves the cell alone on both solvers (the
/// compositional engine used to deliver 679 m3/day for one, #208). "Nothing" is roundoff: IMPES's
/// pressure solve moves the closed cell by ~6e-14 bar, and the well then reports ~7e-14 m3/day.
#[test]
fn physics_wells_sources_zero_rate_producer_produces_nothing_on_both_solvers() {
    for fim_enabled in [false, true] {
        let mut sim = one_cell_rate_producer(fim_enabled, 0.0);
        sim.step(1.0);
        sim.step(1.0);
        assert!(
            (sim.get_time() - 2.0).abs() < 1e-12,
            "fim_enabled={fim_enabled}"
        );
        for point in sim.rate_history() {
            assert!(
                point.total_production_liquid.abs() < 1e-12,
                "fim_enabled={fim_enabled}: {} m3/day at {} d",
                point.total_production_liquid,
                point.time
            );
        }
        assert!(
            (sim.pressure[0] - 300.0).abs() < 1e-8,
            "fim_enabled={fim_enabled}: p = {}",
            sim.pressure[0]
        );
    }
}
