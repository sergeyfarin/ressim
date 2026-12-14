const DEP_PSS_SWC: f64 = 0.1;
const DEP_PSS_SOR: f64 = 0.1;
const DEP_PSS_NO: f64 = 2.0;
const DIETZ_CA_SQUARE_CENTER: f64 = 30.8828;
const EULER_GAMMA: f64 = std::f64::consts::EULER_GAMMA;
const DARCY_METRIC_FACTOR: f64 = 8.526_988_8e-3;

fn kro_at_initial_sw() -> f64 {
    let mobile_range = (1.0 - DEP_PSS_SWC - DEP_PSS_SOR).max(1e-9);
    let effective_sw =
        ((super::fixtures::DEP_PSS_INITIAL_SW - DEP_PSS_SWC) / mobile_range).clamp(0.0, 1.0);
    (1.0 - effective_sw).powf(DEP_PSS_NO)
}

// Dietz's gamma is exp(Euler-Mascheroni), not exp(2*gamma). This is the
// constant-rate PSS relation in depletionAnalytical.ts (Dake's semi-steady inflow
// equation), inverted using reservoir-volume rate and the reported flowing BHP.
fn dietz_shape_factor_from_productivity(productivity: f64) -> f64 {
    let area = super::fixtures::DEP_PSS_LENGTH_M * super::fixtures::DEP_PSS_WIDTH_M;
    let conductance = DARCY_METRIC_FACTOR
        * 2.0
        * std::f64::consts::PI
        * super::fixtures::DEP_PSS_PERM_MD
        * super::fixtures::DEP_PSS_HEIGHT_M
        * kro_at_initial_sw()
        / super::fixtures::DEP_PSS_MU_O_CP;
    4.0 * area
        / (crate::math::exp(EULER_GAMMA)
            * super::fixtures::DEP_PSS_WELL_RADIUS_M.powi(2)
            * crate::math::exp(
                2.0 * (conductance / productivity - super::fixtures::DEP_PSS_WELL_SKIN),
            ))
}

use super::fixtures::{
    DEP_PSS_INITIAL_PRESSURE_BAR, collect_depletion_snapshots,
    make_closed_depletion_single_cell_sim, make_closed_depletion_single_cell_sim_with_storage,
    make_dep_pss_like_sim, total_component_inventory_sc_all_cells,
};

fn cumulative_reservoir_withdrawal_and_pressure_work_proxy(
    sim: &crate::ReservoirSimulator,
    producer_bhp_bar: f64,
) -> (f64, f64) {
    let mut cumulative_withdrawal_rm3 = 0.0;
    let mut pressure_work_proxy = 0.0;
    let mut previous_time_days = 0.0;

    for point in &sim.rate_history {
        let dt_days = point.time - previous_time_days;
        previous_time_days = point.time;
        cumulative_withdrawal_rm3 += point.total_production_liquid_reservoir.max(0.0) * dt_days;
        pressure_work_proxy += point.total_production_liquid_reservoir.max(0.0)
            * (point.avg_reservoir_pressure - producer_bhp_bar).max(0.0)
            * dt_days;
    }

    (cumulative_withdrawal_rm3, pressure_work_proxy)
}

#[test]
fn physics_depletion_oil_closed_system_monotone() {
    let sim = make_dep_pss_like_sim(0.1, 8);
    let snapshots = collect_depletion_snapshots(&sim);

    assert!(!snapshots.is_empty());

    let mut previous_pressure = DEP_PSS_INITIAL_PRESSURE_BAR;
    let mut previous_rate = f64::INFINITY;
    let mut previous_cumulative_oil = 0.0;
    for snapshot in &snapshots {
        assert!(snapshot.total_injection_sc_day.abs() <= 1e-12);
        assert!(snapshot.avg_pressure_bar <= previous_pressure + 1e-9);
        assert!(snapshot.oil_rate_sc_day <= previous_rate + 1e-9);
        assert!(snapshot.cumulative_oil_sc >= previous_cumulative_oil - 1e-9);

        previous_pressure = snapshot.avg_pressure_bar;
        previous_rate = snapshot.oil_rate_sc_day;
        previous_cumulative_oil = snapshot.cumulative_oil_sc;
    }
}

#[test]
fn physics_depletion_oil_public_reporting_contract_holds_on_both_solvers() {
    fn run_case(fim_enabled: bool) -> (f64, f64, f64, f64, f64, f64, usize) {
        let mut sim = make_closed_depletion_single_cell_sim();
        sim.set_fim_enabled(fim_enabled);

        let initial_oil_inventory = total_component_inventory_sc_all_cells(&sim).oil_sc;
        let mut previous_pressure = sim.pressure[0];
        let mut previous_cumulative_oil = 0.0;
        let mut previous_time_days = 0.0;
        let mut cumulative_oil_sc = 0.0;

        for _ in 0..8 {
            sim.step(0.05);
            assert!(
                sim.last_solver_warning.is_empty(),
                "two-solver oil depletion public-contract case emitted solver warning for fim_enabled={}: {}",
                fim_enabled,
                sim.last_solver_warning
            );

            let point = sim
                .rate_history
                .last()
                .expect("two-solver oil depletion public-contract case should record history");
            let dt_days = point.time - previous_time_days;
            previous_time_days = point.time;
            cumulative_oil_sc += point.total_production_oil.max(0.0) * dt_days;

            assert!(point.total_injection.abs() <= 1e-12);
            assert!(point.total_production_oil > 0.0);
            assert!(point.avg_reservoir_pressure.is_finite());
            assert!(point.material_balance_error_oil_m3.is_finite());
            assert!(
                point.avg_reservoir_pressure <= previous_pressure + 1e-9,
                "oil depletion pressure should not increase for fim_enabled={}: prev={:.6}, now={:.6}",
                fim_enabled,
                previous_pressure,
                point.avg_reservoir_pressure
            );
            assert!(
                cumulative_oil_sc >= previous_cumulative_oil - 1e-12,
                "oil depletion cumulative production should not decrease for fim_enabled={}: prev={:.6}, now={:.6}",
                fim_enabled,
                previous_cumulative_oil,
                cumulative_oil_sc
            );

            previous_pressure = point.avg_reservoir_pressure;
            previous_cumulative_oil = cumulative_oil_sc;
        }

        let latest = sim
            .rate_history
            .last()
            .expect("two-solver oil depletion public-contract case should record history");
        let final_oil_inventory = total_component_inventory_sc_all_cells(&sim).oil_sc;

        (
            initial_oil_inventory - final_oil_inventory,
            cumulative_oil_sc,
            latest.material_balance_error_oil_m3,
            latest.producer_bhp_limited_fraction,
            latest.injector_bhp_limited_fraction,
            latest.time,
            sim.rate_history.len(),
        )
    }

    for (fim_enabled, metrics) in [(false, run_case(false)), (true, run_case(true))] {
        assert!(
            metrics.0 > 0.0,
            "expected oil inventory depletion for fim_enabled={}",
            fim_enabled
        );
        assert!(
            metrics.1 > 0.0,
            "expected cumulative oil production for fim_enabled={}",
            fim_enabled
        );
        assert!(metrics.2.is_finite());
        assert!((0.0..=1.0).contains(&metrics.3));
        assert!((0.0..=1.0).contains(&metrics.4));
        assert!((metrics.5 - 0.4).abs() <= 1e-9);
        assert!(
            metrics.6 > 0,
            "expected rate history for fim_enabled={}",
            fim_enabled
        );
    }
}

#[test]
fn physics_depletion_oil_higher_oil_compressibility_cushions_pressure_drop() {
    let mut low_storage = make_closed_depletion_single_cell_sim_with_storage(0.0, 0.0, 0.0, 100.0);
    // With no compressibility at all the cell falls to its BHP, and its rate collapses, within
    // any step, even FIM's 1e-6 d minimum. No step honours the fixture's 75 bar and 0.75 caps,
    // and FIM rightly warns (#219). This test is about storage, not the step controller.
    low_storage.set_stability_params(1.0, 2_000.0, 5.0);
    let mut high_storage =
        make_closed_depletion_single_cell_sim_with_storage(5e-5, 3e-6, 5e-6, 100.0);

    low_storage.step(0.05);
    high_storage.step(0.05);

    assert!(
        low_storage.last_solver_warning.is_empty(),
        "low-storage depletion emitted solver warning: {}",
        low_storage.last_solver_warning
    );
    assert!(
        high_storage.last_solver_warning.is_empty(),
        "high-storage depletion emitted solver warning: {}",
        high_storage.last_solver_warning
    );

    let low_pressure = low_storage
        .rate_history
        .last()
        .unwrap()
        .avg_reservoir_pressure;
    let high_pressure = high_storage
        .rate_history
        .last()
        .unwrap()
        .avg_reservoir_pressure;

    assert!(
        high_pressure > low_pressure + 1e-3,
        "higher compressive storage should cushion pressure drop: low-storage p={:.6}, high-storage p={:.6}",
        low_pressure,
        high_pressure
    );
}

#[test]
fn physics_depletion_oil_stronger_drawdown_increases_pressure_work_proxy() {
    let mut mild_drawdown =
        make_closed_depletion_single_cell_sim_with_storage(1e-5, 3e-6, 1e-6, 180.0);
    let mut strong_drawdown =
        make_closed_depletion_single_cell_sim_with_storage(1e-5, 3e-6, 1e-6, 80.0);

    mild_drawdown.step(0.05);
    strong_drawdown.step(0.05);

    assert!(
        mild_drawdown.last_solver_warning.is_empty(),
        "mild-drawdown depletion emitted solver warning: {}",
        mild_drawdown.last_solver_warning
    );
    assert!(
        strong_drawdown.last_solver_warning.is_empty(),
        "strong-drawdown depletion emitted solver warning: {}",
        strong_drawdown.last_solver_warning
    );

    let mild_latest = mild_drawdown.rate_history.last().unwrap();
    let strong_latest = strong_drawdown.rate_history.last().unwrap();
    let (mild_withdrawal, mild_work) =
        cumulative_reservoir_withdrawal_and_pressure_work_proxy(&mild_drawdown, 180.0);
    let (strong_withdrawal, strong_work) =
        cumulative_reservoir_withdrawal_and_pressure_work_proxy(&strong_drawdown, 80.0);

    assert!(
        strong_latest.total_production_oil > mild_latest.total_production_oil,
        "stronger drawdown should increase oil production rate: mild={:.6}, strong={:.6}",
        mild_latest.total_production_oil,
        strong_latest.total_production_oil
    );
    assert!(
        strong_withdrawal > mild_withdrawal,
        "stronger drawdown should increase cumulative reservoir withdrawal: mild={:.6}, strong={:.6}",
        mild_withdrawal,
        strong_withdrawal
    );
    assert!(
        strong_work > mild_work,
        "stronger drawdown should increase the pressure-work proxy: mild={:.6}, strong={:.6}",
        mild_work,
        strong_work
    );
    assert!(
        strong_latest.avg_reservoir_pressure <= mild_latest.avg_reservoir_pressure + 1e-9,
        "stronger drawdown should not leave a higher reservoir pressure: mild={:.6}, strong={:.6}",
        mild_latest.avg_reservoir_pressure,
        strong_latest.avg_reservoir_pressure
    );
}

#[test]
fn physics_depletion_oil_rock_compressibility_adds_storage_response() {
    let mut stiff_rock = make_closed_depletion_single_cell_sim_with_storage(1e-5, 3e-6, 0.0, 100.0);
    let mut compressible_rock =
        make_closed_depletion_single_cell_sim_with_storage(1e-5, 3e-6, 5e-5, 100.0);

    stiff_rock.step(0.05);
    compressible_rock.step(0.05);

    assert!(
        stiff_rock.last_solver_warning.is_empty(),
        "stiff-rock depletion emitted solver warning: {}",
        stiff_rock.last_solver_warning
    );
    assert!(
        compressible_rock.last_solver_warning.is_empty(),
        "compressible-rock depletion emitted solver warning: {}",
        compressible_rock.last_solver_warning
    );

    let stiff_pressure = stiff_rock
        .rate_history
        .last()
        .unwrap()
        .avg_reservoir_pressure;
    let compressible_pressure = compressible_rock
        .rate_history
        .last()
        .unwrap()
        .avg_reservoir_pressure;

    assert!(
        compressible_pressure > stiff_pressure + 1e-3,
        "higher rock compressibility should cushion pressure drop: stiff={:.6}, compressible={:.6}",
        stiff_pressure,
        compressible_pressure
    );
}

#[test]
#[ignore = "explicit refinement probe: dep_pss FIM should converge under timestep refinement without relying on IMPES"]
fn physics_depletion_oil_dep_pss_timestep_refinement_is_locally_stable() {
    let coarse = make_dep_pss_like_sim(0.1, 8);
    let fine = make_dep_pss_like_sim(0.05, 16);

    let coarse_last = coarse
        .rate_history
        .last()
        .expect("coarse depletion case should record history");
    let fine_last = fine
        .rate_history
        .last()
        .expect("fine depletion case should record history");

    let coarse_cumulative_oil = collect_depletion_snapshots(&coarse)
        .last()
        .expect("coarse depletion snapshots should exist")
        .cumulative_oil_sc;
    let fine_cumulative_oil = collect_depletion_snapshots(&fine)
        .last()
        .expect("fine depletion snapshots should exist")
        .cumulative_oil_sc;

    let oil_rate_rel_diff = ((coarse_last.total_production_oil - fine_last.total_production_oil)
        / fine_last.total_production_oil.max(1e-12))
    .abs();
    let cumulative_oil_rel_diff =
        ((coarse_cumulative_oil - fine_cumulative_oil) / fine_cumulative_oil.max(1e-12)).abs();
    let avg_pressure_rel_diff = ((coarse_last.avg_reservoir_pressure
        - fine_last.avg_reservoir_pressure)
        / fine_last.avg_reservoir_pressure.max(1e-12))
    .abs();

    assert!(
        oil_rate_rel_diff <= 0.05,
        "dep_pss timestep refinement oil-rate drift too large: coarse={:.6}, fine={:.6}, rel_diff={:.4}",
        coarse_last.total_production_oil,
        fine_last.total_production_oil,
        oil_rate_rel_diff,
    );
    assert!(
        cumulative_oil_rel_diff <= 0.03,
        "dep_pss timestep refinement cumulative-oil drift too large: coarse={:.6}, fine={:.6}, rel_diff={:.4}",
        coarse_cumulative_oil,
        fine_cumulative_oil,
        cumulative_oil_rel_diff,
    );
    assert!(
        avg_pressure_rel_diff <= 0.01,
        "dep_pss timestep refinement avg-pressure drift too large: coarse={:.6}, fine={:.6}, rel_diff={:.4}",
        coarse_last.avg_reservoir_pressure,
        fine_last.avg_reservoir_pressure,
        avg_pressure_rel_diff,
    );
}

// #58: the old fixed-BHP exponential tank-history comparison was not the
// shipped dep_pss contract. Measure constant-rate PSS productivity after the
// distributed transient, before the BHP floor, as the catalog does.
#[test]
fn physics_depletion_oil_dep_pss_constant_rate_recovers_dietz_shape_factor() {
    let mut sim = make_dep_pss_like_sim(0.2, 0);
    sim.set_rel_perm_props(DEP_PSS_SWC, DEP_PSS_SOR, 2.0, DEP_PSS_NO, 1.0, 1.0)
        .unwrap();
    sim.set_well_control_modes("pressure".to_string(), "rate".to_string());
    sim.set_target_well_rates(0.0, 10.0).unwrap();
    sim.set_well_bhp_limits(100.0, 500.0).unwrap();
    let mut pss_samples = 0;
    let mut max_shape_error = 0.0_f64;
    for _ in 0..30 {
        sim.step(0.2);
        assert!(
            sim.last_solver_warning.is_empty(),
            "{}",
            sim.last_solver_warning
        );
        if sim.time_days < 5.0 {
            continue;
        }
        let point = sim.rate_history.last().expect("PSS history");
        let bhp = sim.wells[0].flowing_bhp.expect("reported flowing BHP");
        assert!(bhp > 100.0, "PSS sample must remain rate-controlled");
        assert_eq!(point.producer_bhp_limited_fraction, 0.0);
        let rate = point.total_production_liquid_reservoir;
        assert!((rate - 10.0).abs() <= 1e-6, "reservoir-volume rate: {rate}");
        let drawdown = point.avg_reservoir_pressure - bhp;
        assert!(drawdown > 0.0);
        let shape = dietz_shape_factor_from_productivity(rate / drawdown);
        assert!(shape.is_finite() && shape > 0.0);
        max_shape_error = max_shape_error.max((shape / DIETZ_CA_SQUARE_CENTER - 1.0).abs());
        pss_samples += 1;
    }
    assert!(pss_samples >= 5, "need a PSS window, not one endpoint");
    // Same independent shape-factor band as dep_pss.test.ts. The retired 200%
    // oil-rate band graded an exponential history under different assumptions.
    assert!(
        max_shape_error <= 0.03,
        "Dietz shape-factor error: {max_shape_error}"
    );
    eprintln!(
        "Dietz constant-rate PSS: {pss_samples} samples, max C_A relative error={max_shape_error:.6}"
    );
}

#[test]
#[ignore = "explicit #63 inventory audit: scalar-PVT storage ladder on both solvers"]
fn physics_depletion_two_phase_inventory_audit() {
    use super::fixtures::cumulative_component_production_sc;
    for (cr, cw) in [(0.0, 0.0), (1e-6, 3e-6), (1e-4, 4.5e-5)] {
        for fim in [false, true] {
            for dt in [0.5, 0.125] {
                let mut sim =
                    make_closed_depletion_single_cell_sim_with_storage(1e-5, cw, cr, 100.0);
                sim.set_initial_saturation(0.3);
                sim.set_fim_enabled(fim);
                let initial = total_component_inventory_sc_all_cells(&sim);
                for _ in 0..(5.0 / dt) as usize {
                    sim.step(dt);
                    assert!(
                        sim.last_solver_warning.is_empty(),
                        "{}",
                        sim.last_solver_warning
                    );
                }
                let inventory = total_component_inventory_sc_all_cells(&sim);
                let produced = cumulative_component_production_sc(&sim);
                eprintln!(
                    "AUDIT cr={cr} cw={cw} fim={fim} dt={dt} p={} Sw={} oil_error={} water_error={} oil_produced={} oil_removed={}",
                    sim.pressure[0],
                    sim.sat_water[0],
                    (inventory.oil_sc + produced.oil_sc - initial.oil_sc) / initial.oil_sc,
                    (inventory.water_sc + produced.water_sc - initial.water_sc) / initial.water_sc,
                    produced.oil_sc,
                    initial.oil_sc - inventory.oil_sc
                );
            }
        }
    }
}

/// #63: compressive storage must not appear as produced oil or lost water.
#[test]
fn physics_depletion_two_phase_impes_conserves_compressible_components() {
    use super::fixtures::cumulative_component_production_sc;
    for (cr, cw) in [
        (0.0, 0.0),
        (1e-6, 0.0),
        (0.0, 3e-6),
        (1e-6, 3e-6),
        (1e-4, 4.5e-5),
    ] {
        for initial_sw in [0.1, 0.3] {
            for dt in [0.5, 0.125] {
                let mut sim =
                    make_closed_depletion_single_cell_sim_with_storage(1e-5, cw, cr, 100.0);
                sim.set_fim_enabled(false);
                sim.set_initial_saturation(initial_sw);
                let initial = total_component_inventory_sc_all_cells(&sim);
                for _ in 0..(5.0 / dt) as usize {
                    sim.step(dt);
                    assert!(
                        sim.last_solver_warning.is_empty(),
                        "{}",
                        sim.last_solver_warning
                    );
                    assert!((sim.sat_water[0] + sim.sat_oil[0] - 1.0).abs() <= 1e-7);
                }
                let final_inventory = total_component_inventory_sc_all_cells(&sim);
                let produced = cumulative_component_production_sc(&sim);
                let water_error =
                    (final_inventory.water_sc + produced.water_sc - initial.water_sc).abs();
                let oil_error = (final_inventory.oil_sc + produced.oil_sc - initial.oil_sc).abs();
                assert!(
                    water_error <= 1e-9 * initial.water_sc,
                    "cr={cr} cw={cw} Sw={initial_sw} dt={dt}: water error {water_error}"
                );
                assert!(
                    oil_error <= 1e-9 * produced.oil_sc,
                    "cr={cr} cw={cw} Sw={initial_sw} dt={dt}: oil error {oil_error}"
                );
                let last = sim.rate_history.last().expect("depletion report");
                assert!(last.material_balance_error_m3 <= 1e-9 * initial.water_sc);
                assert!(last.material_balance_error_oil_m3 <= 1e-9 * produced.oil_sc);
            }
        }
    }
}

/// #63: internal water/oil fluxes conserve each component without any well accounting.
#[test]
fn physics_depletion_two_phase_impes_closed_redistribution_conserves_components() {
    let mut sim = crate::ReservoirSimulator::new(2, 1, 1, 0.2);
    sim.set_fim_enabled(false);
    sim.set_cell_dimensions(20.0, 20.0, 10.0).unwrap();
    sim.set_permeability_per_layer(vec![100.0], vec![100.0], vec![10.0])
        .unwrap();
    sim.set_initial_pressure(300.0);
    sim.set_initial_saturation(0.3);
    sim.set_fluid_compressibilities(1e-5, 4.5e-5).unwrap();
    sim.set_rock_properties(1e-4, 0.2, 1.0, 1.0).unwrap();
    sim.set_capillary_params(0.0, 2.0).unwrap();
    sim.set_gravity_enabled(false);
    sim.pressure[0] = 325.0;
    sim.pressure[1] = 275.0;
    let initial = total_component_inventory_sc_all_cells(&sim);
    for _ in 0..10 {
        sim.step(0.1);
        assert!(
            sim.last_solver_warning.is_empty(),
            "{}",
            sim.last_solver_warning
        );
    }
    let final_inventory = total_component_inventory_sc_all_cells(&sim);
    assert!((sim.pressure[0] - sim.pressure[1]).abs() < 1.0);
    assert!((final_inventory.water_sc / initial.water_sc - 1.0).abs() <= 1e-10);
    assert!((final_inventory.oil_sc / initial.oil_sc - 1.0).abs() <= 1e-10);
}

/// Two-phase oil tables prescribe Bo(p); their Rs metadata must not select a black-oil branch.
#[test]
fn physics_depletion_two_phase_table_inventory_uses_declared_oil_fvf() {
    use crate::pvt::{PvtRow, PvtTable};
    let mut sim = crate::ReservoirSimulator::new(1, 1, 1, 0.2);
    sim.set_cell_dimensions(10.0, 10.0, 10.0).unwrap();
    sim.set_initial_pressure(200.0);
    sim.set_initial_saturation(0.3);
    sim.pvt_table = Some(PvtTable::new(
        [(100.0, 5.0, 1.2), (200.0, 10.0, 1.1), (300.0, 15.0, 1.0)]
            .into_iter()
            .map(|(p_bar, rs_m3m3, bo_m3m3)| PvtRow {
                p_bar,
                rs_m3m3,
                bo_m3m3,
                mu_o_cp: 1.0,
                bg_m3m3: 0.01,
                mu_g_cp: 0.02,
            })
            .collect(),
        1e-5,
    ));
    let inventory = total_component_inventory_sc_all_cells(&sim);
    assert!((inventory.oil_sc - 200.0 * 0.7 / 1.1).abs() <= 1e-10);
}
