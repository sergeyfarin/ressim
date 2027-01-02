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
    producer_switch_layers(nx, &[100.0], fim_enabled)
}

/// The same rock and fluid in stacked 1 m layers with these horizontal permeabilities [mD].
fn producer_switch_layers(nx: usize, perms: &[f64], fim_enabled: bool) -> ReservoirSimulator {
    let mut sim = ReservoirSimulator::new(nx, 1, perms.len(), 0.2);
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
    sim.set_permeability_per_layer(perms.to_vec(), perms.to_vec(), vec![10.0; perms.len()])
        .unwrap();
    sim
}

/// Complete one physical well through every layer of column `i`.
fn perforate_column(sim: &mut ReservoirSimulator, i: usize, bhp: f64, injector: bool, id: &str) {
    for k in 0..sim.nz {
        sim.add_well_with_id(i, 0, k, bhp, 0.1, 0.0, injector, id.to_string())
            .unwrap();
    }
}

/// Put the well `id` on a reservoir (`target`) or surface oil (`surface`) rate with a BHP floor.
fn schedule_rate(sim: &mut ReservoirSimulator, id: &str, target: f64, surface: f64, floor: f64) {
    sim.set_well_schedule(
        id.to_string(),
        "rate".to_string(),
        target,
        surface,
        floor,
        true,
    )
    .unwrap();
}

/// Step one report and require that it completes without a solver warning.
fn step_report(sim: &mut ReservoirSimulator, dt: f64, label: &str) {
    let end = sim.get_time() + dt;
    sim.step(dt);
    assert!(
        (sim.get_time() - end).abs() < 1e-9 && sim.last_solver_warning.is_empty(),
        "{label}: reached {} of {end} d, {}",
        sim.get_time(),
        sim.last_solver_warning
    );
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

const MULTI_COMPLETION_FLOOR_BAR: f64 = 290.0;
/// Explicit wellbore density, so the head offset is known without the engine's mixture rule.
const MULTI_COMPLETION_WELLBORE_KG_M3: f64 = 900.0;

/// A column of one-cell layers at 300 bar whose only well is a fully perforated producer (#318).
fn multi_completion_rate_producer(perms: &[f64], gravity: bool, target: f64) -> ReservoirSimulator {
    let mut sim = producer_switch_layers(1, perms, false);
    sim.set_gravity_enabled(gravity);
    perforate_column(&mut sim, 0, MULTI_COMPLETION_FLOOR_BAR, false, "producer");
    for well in &mut sim.wells {
        well.wellbore_density_kg_m3 = Some(MULTI_COMPLETION_WELLBORE_KG_M3);
    }
    schedule_rate(
        &mut sim,
        "producer",
        target,
        f64::NAN,
        MULTI_COMPLETION_FLOOR_BAR,
    );
    sim.test_completion_rates = Some(Vec::new());
    sim
}

/// Surface water and oil in place [Sm³] of every cell, from the documented property laws.
fn switch_grid_inventory_sm3(sim: &ReservoirSimulator) -> [f64; 2] {
    let mut inventory = [0.0; 2];
    for id in 0..sim.pressure.len() {
        let dp = sim.pressure[id] - 300.0;
        let pore_volume = 20.0 * crate::math::exp(1e-6 * dp);
        let x = 1e-5 * dp;
        inventory[0] += sim.sat_water[id] * pore_volume * (1.0 + x + 0.5 * x * x);
        inventory[1] += (1.0 - sim.sat_water[id]) * pore_volume * crate::math::exp(1e-4 * dp);
    }
    inventory
}

#[test]
fn physics_wells_sources_impes_multi_completion_producer_crosses_minimum_bhp() {
    const TARGET: f64 = 1.0;
    let mobility = |sw: f64| {
        let se = (sw - 0.1) / 0.8;
        (1.0 - se).powi(2) + se.powi(2) / 0.5
    };
    for (perms, gravity) in [
        ([100.0, 100.0], false),
        ([200.0, 20.0], false),
        ([200.0, 20.0], true),
    ] {
        for report_dt in [1.0, 0.0625, 0.0005] {
            let label = format!("perms {perms:?}, gravity {gravity}, report {report_dt}");
            let mut sim = multi_completion_rate_producer(&perms, gravity, TARGET);
            let initial = switch_grid_inventory_sm3(&sim);
            let (mut saw_rate, mut saw_limited) = (false, false);
            // A short first report puts a point on rate control before a long one crosses.
            step_report(&mut sim, 0.0005, &label);
            for _ in 0..(if report_dt < 0.01 { 200 } else { 3 }) {
                let start_sw = sim.sat_water.clone();
                let substeps = sim.rate_history().len();
                step_report(&mut sim, report_dt, &label);
                // Only a one-substep report starts from a state seen here.
                if sim.rate_history().len() != substeps + 1 {
                    continue;
                }
                let limited = sim
                    .rate_history()
                    .last()
                    .unwrap()
                    .producer_bhp_limited_fraction
                    == 1.0;
                let deliverable: Vec<f64> = (0..2)
                    .map(|k| {
                        let head = if gravity {
                            MULTI_COMPLETION_WELLBORE_KG_M3 * 9.806_65 * k as f64 * 1e-5
                        } else {
                            0.0
                        };
                        let pi =
                            producer_switch_well_index() * perms[k] / 100.0 * mobility(start_sw[k]);
                        pi * (sim.pressure[k] - MULTI_COMPLETION_FLOOR_BAR - head).max(0.0)
                    })
                    .collect();
                let total_deliverable: f64 = deliverable.iter().sum();
                let rates = &sim
                    .test_completion_rates
                    .as_ref()
                    .unwrap()
                    .last()
                    .unwrap()
                    .rates;
                let total = rates[0][3] + rates[1][3];
                assert!(
                    (total - TARGET.min(total_deliverable)).abs() < 1e-8,
                    "{label}, t={}: rate {total}, deliverable {total_deliverable}",
                    sim.get_time()
                );
                if limited {
                    saw_limited = true;
                    assert!(total_deliverable <= TARGET + 1e-8, "{label}");
                    for k in 0..2 {
                        assert!((rates[k][3] - deliverable[k]).abs() < 1e-8, "{label}");
                    }
                } else {
                    saw_rate = true;
                    assert!(!saw_limited, "{label}: returned to rate control");
                    assert!(total_deliverable >= TARGET - 1e-8, "{label}");
                }
            }
            assert!(saw_limited && (saw_rate || report_dt > 0.01), "{label}");
            assert_eq!(
                sim.wells[0].flowing_bhp,
                Some(MULTI_COMPLETION_FLOOR_BAR),
                "{label}"
            );

            // Every accepted substep, including those inside a long report.
            let mut produced = [0.0; 2];
            for point in sim.test_completion_rates.as_ref().unwrap() {
                let total: f64 = point.rates.iter().map(|rate| rate[3]).sum();
                assert!(total <= TARGET + 1e-8, "{label}: rate {total}");
                for rate in &point.rates {
                    produced[0] += rate[0] * point.dt_days;
                    produced[1] += rate[1] * point.dt_days;
                }
            }
            let last = switch_grid_inventory_sm3(&sim);
            for phase in 0..2 {
                assert!(
                    (last[phase] + produced[phase] - initial[phase]).abs() < 1e-6 * initial[phase],
                    "{label}: phase {phase} in place {} + produced {} != {}",
                    last[phase],
                    produced[phase],
                    initial[phase]
                );
            }
        }
    }
}

#[test]
fn physics_wells_sources_impes_symmetric_completions_match_one_cell_at_half_target() {
    for report_dt in [1.0, 0.0625, 0.004] {
        let mut pair = multi_completion_rate_producer(&[100.0, 100.0], false, 1.0);
        let mut single = one_cell_rate_producer(false, 0.5);
        for report in 1..=20 {
            let label = format!("report {report} of {report_dt} d");
            step_report(&mut pair, report_dt, &label);
            step_report(&mut single, report_dt, &label);
            for k in 0..2 {
                assert!(
                    (pair.pressure[k] / single.pressure[0] - 1.0).abs() < 1e-6,
                    "{label}: layer {k} at {} bar, one cell at {} bar",
                    pair.pressure[k],
                    single.pressure[0]
                );
            }
            let rate = |sim: &ReservoirSimulator| {
                sim.rate_history()
                    .last()
                    .unwrap()
                    .total_production_liquid_reservoir
            };
            // A cell 1e-6 of its pressure from the floor delivers this much, so a late rate
            // that has decayed to nothing is not held to a relative match.
            let floor_rate = 1e-6 * producer_switch_well_index();
            assert!(
                (rate(&pair) - 2.0 * rate(&single)).abs() < 1e-6 * rate(&pair).max(floor_rate),
                "{label}: {} against twice {}",
                rate(&pair),
                rate(&single)
            );
        }
    }
}

#[test]
fn physics_wells_sources_impes_multi_completion_producer_returns_to_rate() {
    const TARGET: f64 = 0.96;
    for gravity in [false, true] {
        for report_dt in [0.25, 10.0] {
            let label = format!("gravity {gravity}, report {report_dt}");
            let mut sim = producer_switch_layers(5, &[200.0, 20.0], false);
            sim.set_gravity_enabled(gravity);
            sim.set_initial_pressure(280.0);
            perforate_column(&mut sim, 0, 290.0, false, "producer");
            perforate_column(&mut sim, 4, 400.0, true, "injector");
            schedule_rate(&mut sim, "producer", TARGET, f64::NAN, 290.0);
            sim.set_well_schedule(
                "injector".to_string(),
                "pressure".to_string(),
                f64::NAN,
                f64::NAN,
                400.0,
                true,
            )
            .unwrap();
            for _ in 0..20 {
                step_report(&mut sim, report_dt, &label);
            }

            let history = sim.rate_history();
            assert_eq!(
                history.first().unwrap().producer_bhp_limited_fraction,
                1.0,
                "{label}"
            );
            let last = history.last().unwrap();
            assert_eq!(last.producer_bhp_limited_fraction, 0.0, "{label}");
            assert!((last.total_production_liquid_reservoir - TARGET).abs() < 1e-8);
            assert!(
                history
                    .iter()
                    .all(|point| point.total_production_liquid_reservoir <= TARGET + 1e-8),
                "{label}"
            );
        }
    }
}

/// Layers with different water cuts, so moving flow between them changes the oil a reservoir
/// rate carries. The surface target must still be met exactly, then the floor's deliverability.
#[test]
fn physics_wells_sources_impes_multi_completion_surface_oil_target_crosses_minimum_bhp() {
    const TARGET: f64 = 0.5;
    let mut sim = multi_completion_rate_producer(&[200.0, 20.0], false, 0.0);
    sim.sat_water = vec![0.6, 0.2];
    sim.sat_oil = vec![0.4, 0.8];
    schedule_rate(
        &mut sim,
        "producer",
        f64::NAN,
        TARGET,
        MULTI_COMPLETION_FLOOR_BAR,
    );
    for _ in 0..200 {
        step_report(&mut sim, 0.0005, "surface oil target");
    }

    let (mut saw_rate, mut saw_limited) = (false, false);
    let points = sim.test_completion_rates.as_ref().unwrap();
    assert_eq!(points.len(), sim.rate_history().len());
    for (point, report) in points.iter().zip(sim.rate_history()) {
        let oil: f64 = point.rates.iter().map(|rate| rate[1]).sum();
        if report.producer_bhp_limited_fraction == 1.0 {
            saw_limited = true;
            assert!(oil <= TARGET + 1e-8, "t={}: {oil}", point.time);
        } else {
            saw_rate = true;
            assert!((oil - TARGET).abs() < 1e-8, "t={}: {oil}", point.time);
        }
    }
    assert!(saw_rate && saw_limited);
}

#[test]
fn physics_wells_sources_impes_multi_completion_zero_target_delivers_nothing() {
    for surface_target in [false, true] {
        let mut sim = producer_switch_layers(3, &[200.0, 20.0], false);
        perforate_column(&mut sim, 0, 290.0, false, "shut");
        perforate_column(&mut sim, 2, 250.0, false, "drain");
        let (target, surface) = if surface_target {
            (f64::NAN, 0.0)
        } else {
            (0.0, f64::NAN)
        };
        schedule_rate(&mut sim, "shut", target, surface, 290.0);
        schedule_rate(&mut sim, "drain", 5.0, f64::NAN, 250.0);
        // One layer of the shut well holds no mobile oil, so an oil-rate test alone would let
        // its water flow.
        sim.sat_water[0] = 0.9;
        sim.sat_oil[0] = 0.1;
        sim.test_completion_rates = Some(Vec::new());
        for _ in 0..3 {
            step_report(&mut sim, 1.0, "zero target");
        }
        assert!(sim.pressure[0] < 290.0, "{}", sim.pressure[0]);
        let points = sim.test_completion_rates.as_ref().unwrap();
        assert!(
            points
                .iter()
                .all(|point| point.rates[0] == [0.0; 4] && point.rates[1] == [0.0; 4])
        );
        assert!(points.iter().any(|point| point.rates[2][3] > 0.0));
    }
}

/// Contrasting layers can use every active-set pass before the open completions settle. The
/// volume solve must then still correct the matrix that was assembled. When it corrected another
/// one it failed and cut the timestep: these runs took 121 and 59 substeps instead of 9 and 6.
#[test]
fn physics_wells_sources_impes_multi_completion_contrasting_layers_keep_their_timestep() {
    for (perms, gravity, target) in [
        (&[1000.0, 100.0, 1.0, 1000.0, 1.0, 10.0][..], false, 3.0),
        (&[30.0, 10.0, 1.0, 30.0, 100.0, 3.0, 1.0][..], true, 10.0),
    ] {
        let label = format!("perms {perms:?}");
        let mut sim = multi_completion_rate_producer(perms, gravity, target);
        for _ in 0..5 {
            step_report(&mut sim, 0.01, &label);
        }
        let history = sim.rate_history();
        assert!(history.len() <= 15, "{label}: {} substeps", history.len());
        assert!(
            history
                .iter()
                .all(|point| point.total_production_liquid_reservoir <= target + 1e-8),
            "{label}"
        );
    }
}

const INJECTOR_CEILING_BAR: f64 = 310.0;

/// A column of one-cell layers at 300 bar whose only well is a fully perforated water injector
/// on a reservoir rate with a BHP ceiling (#311). One layer is the single-completion case.
fn column_rate_injector(
    perms: &[f64],
    gravity: bool,
    target: f64,
    ceiling: f64,
) -> ReservoirSimulator {
    let mut sim = producer_switch_layers(1, perms, false);
    sim.set_gravity_enabled(gravity);
    perforate_column(&mut sim, 0, INJECTOR_CEILING_BAR, true, "injector");
    for well in &mut sim.wells {
        well.wellbore_density_kg_m3 = Some(MULTI_COMPLETION_WELLBORE_KG_M3);
    }
    schedule_rate(&mut sim, "injector", target, f64::NAN, ceiling);
    sim.test_completion_rates = Some(Vec::new());
    sim
}

/// The #311 replay: one cell, 1 m³/day, 310 bar ceiling. It stopped at 0.01335 d, where the
/// ceiling could still deliver 1.05 times the target. Every accepted substep is checked.
#[test]
fn physics_wells_sources_impes_injector_crosses_maximum_bhp() {
    const TARGET: f64 = 1.0;
    for report_dt in [1.0, 0.25, 0.0625] {
        let label = format!("report {report_dt}");
        let mut sim = column_rate_injector(&[100.0], false, TARGET, INJECTOR_CEILING_BAR);
        let initial = switch_grid_inventory_sm3(&sim);
        // A short first report puts a point on rate control before a long one crosses.
        step_report(&mut sim, report_dt / 128.0, &label);
        while sim.get_time() < 2.0 - 1e-9 {
            let dt = report_dt.min(2.0 - sim.get_time());
            step_report(&mut sim, dt, &label);
        }

        let (mut previous_time, mut previous_sw, mut injected) = (0.0, 0.3, 0.0);
        let (mut saw_rate, mut saw_limited) = (false, false);
        for point in sim.rate_history() {
            let se: f64 = (previous_sw - 0.1) / 0.8;
            let mobility = (1.0 - se).powi(2) + se.powi(2) / 0.5;
            let drawdown = INJECTOR_CEILING_BAR - point.avg_reservoir_pressure;
            let deliverable = producer_switch_well_index() * mobility * drawdown.max(0.0);
            let rate = point.total_injection_reservoir;
            assert!(
                (rate - TARGET.min(deliverable)).abs() < 1e-8,
                "{label}, t={}: rate {rate}, deliverable {deliverable}",
                point.time
            );
            if point.injector_bhp_limited_fraction == 1.0 {
                saw_limited = true;
                assert!(deliverable <= TARGET + 1e-8, "{label}");
            } else {
                saw_rate = true;
                assert!(!saw_limited && deliverable >= TARGET - 1e-8, "{label}");
            }
            injected += point.total_injection * (point.time - previous_time);
            (previous_time, previous_sw) = (point.time, point.avg_water_saturation);
        }
        assert!(saw_rate && saw_limited, "{label}");
        assert_eq!(sim.wells[0].flowing_bhp, Some(INJECTOR_CEILING_BAR));
        assert!(
            (sim.pressure[0] - INJECTOR_CEILING_BAR).abs() < 1e-3,
            "{label}"
        );
        let last = switch_grid_inventory_sm3(&sim);
        assert!(
            (last[0] - injected - initial[0]).abs() < 1e-6 * initial[0],
            "{label}"
        );
        assert!((last[1] - initial[1]).abs() < 1e-6 * initial[1], "{label}");
    }
}

#[test]
fn physics_wells_sources_impes_multi_completion_injector_crosses_maximum_bhp() {
    const TARGET: f64 = 1.0;
    for (perms, gravity) in [
        ([100.0, 100.0], false),
        ([200.0, 20.0], false),
        ([200.0, 20.0], true),
    ] {
        for report_dt in [1.0, 0.0625, 0.0005] {
            let label = format!("perms {perms:?}, gravity {gravity}, report {report_dt}");
            let mut sim = column_rate_injector(&perms, gravity, TARGET, INJECTOR_CEILING_BAR);
            let initial = switch_grid_inventory_sm3(&sim);
            let (mut saw_rate, mut saw_limited) = (false, false);
            for _ in 0..(if report_dt < 0.01 { 200 } else { 3 }) {
                let start_sw = sim.sat_water.clone();
                let substeps = sim.rate_history().len();
                step_report(&mut sim, report_dt, &label);
                // Only a one-substep report starts from a state seen here.
                if sim.rate_history().len() != substeps + 1 {
                    continue;
                }
                let deliverable: Vec<f64> = (0..2)
                    .map(|k| {
                        let head = if gravity {
                            MULTI_COMPLETION_WELLBORE_KG_M3 * 9.806_65 * k as f64 * 1e-5
                        } else {
                            0.0
                        };
                        let se: f64 = (start_sw[k] - 0.1) / 0.8;
                        let mobility = (1.0 - se).powi(2) + se.powi(2) / 0.5;
                        let pi = producer_switch_well_index() * perms[k] / 100.0 * mobility;
                        pi * (INJECTOR_CEILING_BAR + head - sim.pressure[k]).max(0.0)
                    })
                    .collect();
                let total_deliverable: f64 = deliverable.iter().sum();
                let rates = &sim
                    .test_completion_rates
                    .as_ref()
                    .unwrap()
                    .last()
                    .unwrap()
                    .rates;
                let total = -(rates[0][3] + rates[1][3]);
                assert!(
                    (total - TARGET.min(total_deliverable)).abs() < 1e-8,
                    "{label}, t={}: rate {total}, deliverable {total_deliverable}",
                    sim.get_time()
                );
                let report = sim.rate_history().last().unwrap();
                if report.injector_bhp_limited_fraction == 1.0 {
                    saw_limited = true;
                    for k in 0..2 {
                        assert!((-rates[k][3] - deliverable[k]).abs() < 1e-8, "{label}");
                    }
                } else {
                    saw_rate = true;
                    assert!(!saw_limited, "{label}: returned to rate control");
                }
            }
            assert!(saw_limited && (saw_rate || report_dt > 0.01), "{label}");
            assert_eq!(
                sim.wells[0].flowing_bhp,
                Some(INJECTOR_CEILING_BAR),
                "{label}"
            );

            let mut injected = 0.0;
            for point in sim.test_completion_rates.as_ref().unwrap() {
                let total: f64 = point.rates.iter().map(|rate| rate[3]).sum();
                assert!(-total <= TARGET + 1e-8, "{label}: rate {total}");
                assert!(point.rates.iter().all(|rate| rate[3] <= 0.0), "{label}");
                injected -= point.rates.iter().map(|rate| rate[0]).sum::<f64>() * point.dt_days;
            }
            let last = switch_grid_inventory_sm3(&sim);
            assert!(
                (last[0] - injected - initial[0]).abs() < 1e-6 * initial[0],
                "{label}: water {} after injecting {injected}, {} before",
                last[0],
                initial[0]
            );
            assert!((last[1] - initial[1]).abs() < 1e-6 * initial[1], "{label}");
        }
    }
}

/// A well on its ceiling must be able to go back to rate: the cells start above the ceiling and
/// a producer draws them down until the target is deliverable again.
#[test]
fn physics_wells_sources_impes_injector_returns_to_rate() {
    const TARGET: f64 = 0.96;
    for (perms, gravity) in [
        (&[100.0][..], false),
        (&[200.0, 20.0][..], false),
        (&[200.0, 20.0][..], true),
    ] {
        for report_dt in [0.25, 10.0] {
            let label = format!("perms {perms:?}, gravity {gravity}, report {report_dt}");
            let mut sim = producer_switch_layers(5, perms, false);
            sim.set_gravity_enabled(gravity);
            sim.set_initial_pressure(320.0);
            perforate_column(&mut sim, 0, INJECTOR_CEILING_BAR, true, "injector");
            perforate_column(&mut sim, 4, 200.0, false, "producer");
            schedule_rate(&mut sim, "injector", TARGET, f64::NAN, INJECTOR_CEILING_BAR);
            sim.set_well_schedule(
                "producer".to_string(),
                "pressure".to_string(),
                f64::NAN,
                f64::NAN,
                200.0,
                true,
            )
            .unwrap();
            for _ in 0..20 {
                step_report(&mut sim, report_dt, &label);
            }

            let history = sim.rate_history();
            let first = history.first().unwrap();
            assert_eq!(first.injector_bhp_limited_fraction, 1.0, "{label}");
            let last = history.last().unwrap();
            assert_eq!(last.injector_bhp_limited_fraction, 0.0, "{label}");
            assert!(
                (last.total_injection_reservoir - TARGET).abs() < 1e-8,
                "{label}"
            );
            assert!(
                history
                    .iter()
                    .all(|point| point.total_injection_reservoir <= TARGET + 1e-8),
                "{label}"
            );
        }
    }
}

/// A surface target is met at the pressure transport converts injection at, then the ceiling's
/// deliverability. Gas FVF falls by a third on the way from 200 to 310 bar, so a reservoir rate
/// fixed at the start of the substep delivers more than the target. The water case keeps the
/// default injected fluid, gas, which a two-phase model ignores.
#[test]
fn physics_wells_sources_impes_injector_surface_target_crosses_maximum_bhp() {
    for gas in [false, true] {
        for perms in [&[100.0][..], &[200.0, 20.0][..]] {
            let label = format!("gas {gas}, perms {perms:?}");
            let mut sim = column_rate_injector(perms, false, 0.0, INJECTOR_CEILING_BAR);
            sim.set_initial_pressure(200.0);
            sim.b_w = 1.05;
            let target = if gas {
                sim.set_three_phase_rel_perm_props(
                    0.10, 0.10, 0.05, 0.05, 0.10, 2.0, 2.0, 1.5, 0.8, 0.9, 0.7,
                )
                .unwrap();
                sim.set_three_phase_mode_enabled(true);
                let row = |p_bar: f64| PvtRow {
                    p_bar,
                    rs_m3m3: 0.0,
                    bo_m3m3: 1.2,
                    mu_o_cp: 1.0,
                    bg_m3m3: 1.0 / p_bar,
                    mu_g_cp: 0.02,
                };
                sim.pvt_table = Some(PvtTable::new(
                    [100.0, 200.0, 250.0, 300.0, 350.0, 400.0].map(row).to_vec(),
                    sim.pvt.c_o,
                ));
                sim.set_initial_gas_saturation(0.15);
                4000.0
            } else {
                4.0
            };
            schedule_rate(&mut sim, "injector", f64::NAN, target, INJECTOR_CEILING_BAR);

            let (mut saw_rate, mut saw_limited, mut largest_rise) = (false, false, 0.0_f64);
            for _ in 0..100 {
                let substeps = sim.rate_history().len();
                let start_pressure = sim.pressure[0];
                sim.update_dynamic_well_productivity_indices();
                let pi: Vec<f64> = sim
                    .wells
                    .iter()
                    .map(|well| well.productivity_index)
                    .collect();
                step_report(&mut sim, 0.002, &label);
                let report = sim.rate_history().last().unwrap();
                assert!(
                    report.total_injection <= target * (1.0 + 1e-9),
                    "{label}, t={}: {}",
                    report.time,
                    report.total_injection
                );
                if sim.rate_history().len() != substeps + 1 {
                    continue;
                }
                let deliverable: f64 = pi
                    .iter()
                    .zip(&sim.pressure)
                    .map(|(pi, &p)| {
                        let x = 1e-5 * (p - sim.water_pvt_reference_pressure_bar);
                        let water = (1.0 + x + 0.5 * x * x) / 1.05;
                        let surface = if gas { 1.0 / sim.get_b_g(p) } else { water };
                        pi * (INJECTOR_CEILING_BAR - p).max(0.0) * surface
                    })
                    .sum();
                let limited = report.injector_bhp_limited_fraction == 1.0;
                assert!(
                    (report.total_injection - target.min(deliverable)).abs() < 1e-9 * target,
                    "{label}, t={}: {} against deliverable {deliverable}",
                    report.time,
                    report.total_injection
                );
                if limited {
                    saw_limited = true;
                } else {
                    saw_rate = true;
                    largest_rise = largest_rise.max(sim.pressure[0] - start_pressure);
                    assert!(
                        (report.total_injection / target - 1.0).abs() < 1e-9,
                        "{label}"
                    );
                }
            }
            assert!(
                saw_rate && saw_limited && largest_rise > 1.0,
                "{label}: {saw_rate} {saw_limited} {largest_rise}"
            );
            assert_eq!(sim.wells[0].flowing_bhp, Some(INJECTOR_CEILING_BAR));
        }
    }
}

#[test]
fn physics_wells_sources_impes_zero_target_injector_allows_neighbour_to_fill_above_ceiling() {
    for perms in [&[100.0][..], &[200.0, 20.0][..]] {
        for surface_target in [false, true] {
            let mut sim = producer_switch_layers(3, perms, false);
            perforate_column(&mut sim, 0, INJECTOR_CEILING_BAR, true, "shut");
            perforate_column(&mut sim, 2, 350.0, true, "fill");
            let (target, surface) = if surface_target {
                (f64::NAN, 0.0)
            } else {
                (0.0, f64::NAN)
            };
            schedule_rate(&mut sim, "shut", target, surface, INJECTOR_CEILING_BAR);
            schedule_rate(&mut sim, "fill", 5.0, f64::NAN, 350.0);
            sim.test_completion_rates = Some(Vec::new());
            for _ in 0..3 {
                step_report(&mut sim, 1.0, "zero target");
            }
            assert!(
                sim.pressure[0] > INJECTOR_CEILING_BAR,
                "{}",
                sim.pressure[0]
            );
            let points = sim.test_completion_rates.as_ref().unwrap();
            for k in 0..perms.len() {
                assert!(points.iter().all(|point| point.rates[k] == [0.0; 4]));
            }
            assert!(points.iter().any(|point| point.rates[perms.len()][3] < 0.0));
        }
    }
}

/// An "unlimited" ceiling is a huge number. The shared BHP must not lose its digits to it.
#[test]
fn physics_wells_sources_impes_multi_completion_injector_meets_target_under_a_huge_ceiling() {
    const TARGET: f64 = 0.1;
    let mut sim = column_rate_injector(&[200.0, 20.0], true, TARGET, 1e9);
    for _ in 0..5 {
        step_report(&mut sim, 0.01, "huge ceiling");
    }
    for point in sim.rate_history() {
        assert_eq!(point.injector_bhp_limited_fraction, 0.0);
        assert!(
            (point.total_injection_reservoir - TARGET).abs() < 1e-12,
            "{}",
            point.total_injection_reservoir - TARGET
        );
    }
}

/// A gas injector on a surface target that passes tens of pore volumes per report. Its reservoir
/// rate falls as the pressure rises. Without that slope the volume solve failed on most long
/// trials, and the timestep cut from an unconverged state was far too deep: one and two layers
/// took 218 and 282 substeps here instead of 61 and 86.
#[test]
fn physics_wells_sources_impes_surface_gas_target_keeps_its_timestep_at_high_throughput() {
    for perms in [&[200.0][..], &[500.0, 50.0][..]] {
        let mut sim = producer_switch_layers(6, perms, false);
        sim.set_cell_dimensions(5.0, 10.0, 1.0).unwrap();
        sim.set_three_phase_rel_perm_props(
            0.10, 0.10, 0.05, 0.05, 0.10, 2.0, 2.0, 1.5, 0.8, 0.9, 0.7,
        )
        .unwrap();
        sim.set_three_phase_mode_enabled(true);
        sim.set_injected_fluid("gas").unwrap();
        sim.set_gas_fluid_properties(0.02, 3e-3, 10.0).unwrap();
        perforate_column(&mut sim, 0, 400.0, true, "injector");
        perforate_column(&mut sim, 5, 200.0, false, "producer");
        sim.set_well_schedule(
            "producer".to_string(),
            "pressure".to_string(),
            f64::NAN,
            f64::NAN,
            200.0,
            true,
        )
        .unwrap();
        let target = 1000.0 * perms.len() as f64;
        schedule_rate(&mut sim, "injector", f64::NAN, target, 400.0);
        for _ in 0..8 {
            step_report(&mut sim, 10.0, "surface gas target");
        }
        let history = sim.rate_history();
        let last = history.last().unwrap();
        assert!((last.total_injection / target - 1.0).abs() < 1e-9);
        assert!(
            history.len() <= 120,
            "{perms:?}: {} substeps",
            history.len()
        );
    }
}
