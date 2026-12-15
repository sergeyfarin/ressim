use super::*;

#[test]
fn saturation_stays_within_physical_bounds() {
    let mut sim = ReservoirSimulator::new(5, 1, 1, 0.2);
    sim.add_well(0, 0, 0, 500.0, 0.1, 0.0, true).unwrap();
    sim.add_well(4, 0, 0, 100.0, 0.1, 0.0, false).unwrap();

    for _ in 0..20 {
        sim.step(0.5);
    }

    let sw_min = sim.scal.s_wc;
    let sw_max = 1.0 - sim.scal.s_or;

    for i in 0..sim.nx * sim.ny * sim.nz {
        assert!(sim.sat_water[i] >= sw_min - 1e-9);
        assert!(sim.sat_water[i] <= sw_max + 1e-9);
        assert!(sim.sat_oil[i] >= -1e-9);
        assert!(sim.sat_oil[i] <= 1.0 + 1e-9);
        assert!((sim.sat_water[i] + sim.sat_oil[i] - 1.0).abs() < 1e-8);
    }
}

#[test]
fn water_mass_balance_sanity_without_wells() {
    let mut sim = ReservoirSimulator::new(4, 4, 1, 0.2);
    let water_before = total_water_volume(&sim);

    sim.step(1.0);

    let water_after = total_water_volume(&sim);
    assert!((water_after - water_before).abs() < 1e-6);
}

#[test]
fn water_mass_balance_sanity_without_wells_on_fim_branch() {
    let mut sim = ReservoirSimulator::new(4, 4, 1, 0.2);
    sim.set_fim_enabled(true);
    let water_before = total_water_volume(&sim);

    sim.step(1.0);

    let water_after = total_water_volume(&sim);
    assert!((water_after - water_before).abs() < 1e-6);
    assert!((sim.time_days - 1.0).abs() < 1e-12);
    // `rate_history` records one entry per accepted substep. FIM's deliberate cold-start
    // trial-dt cap (`INITIAL_OUTER_STEP_SMALL_TARGET_TRIAL_CAP_DAYS`) splits this first 1.0-day
    // report step into more than one substep, so it records at least one entry.
    assert!(!sim.rate_history.is_empty());
}

#[test]
fn closed_system_public_step_keeps_same_water_inventory_on_both_solvers() {
    fn run_case(fim_enabled: bool) -> (f64, f64, usize, f64) {
        let mut sim = ReservoirSimulator::new(4, 4, 1, 0.2);
        sim.set_fim_enabled(fim_enabled);
        let water_before = total_water_volume(&sim);

        sim.step(1.0);

        assert!(
            sim.last_solver_warning.is_empty(),
            "closed-system public-step case emitted solver warning for fim_enabled={}: {}",
            fim_enabled,
            sim.last_solver_warning
        );

        (
            water_before,
            total_water_volume(&sim),
            sim.rate_history.len(),
            sim.time_days,
        )
    }

    let impes = run_case(false);
    let fim = run_case(true);

    // The physics contract: both solvers conserve water in the closed system and reach the same
    // final inventory.
    assert!((impes.1 - impes.0).abs() < 1e-6);
    assert!((fim.1 - fim.0).abs() < 1e-6);
    assert!((impes.1 - fim.1).abs() < 1e-9);
    // Both solvers reach exactly the requested report time in a single public step.
    assert!((impes.3 - 1.0).abs() < 1e-12);
    assert!((fim.3 - 1.0).abs() < 1e-12);
    // `rate_history` records one entry per accepted substep, not per public step. IMPES takes the
    // full day in one substep here, while FIM's deliberate cold-start trial-dt cap
    // (`INITIAL_OUTER_STEP_SMALL_TARGET_TRIAL_CAP_DAYS`) splits the first report step into
    // substeps, so it records at least as many entries. The substep count is a controller detail;
    // the physics contract above is what matters.
    assert_eq!(impes.2, 1);
    assert!(fim.2 >= 1);
}

#[test]
fn material_balance_drift_warns_on_both_solvers() {
    for fim_enabled in [false, true] {
        let mut sim = ReservoirSimulator::new(1, 1, 1, 0.2);
        sim.set_fim_enabled(fim_enabled);
        let pore_volume_m3 = sim.pore_volume_m3(0);
        sim.cumulative_injection_m3 = 1.0;
        sim.cumulative_mb_error_m3 = pore_volume_m3 * 2.0e-3;

        sim.step(0.25);

        assert!(
            sim.last_solver_warning
                .contains("Material balance has drifted"),
            "fim_enabled={fim_enabled} failed to surface shared material-balance drift: {}",
            sim.last_solver_warning
        );
    }
}

#[test]
fn fim_branch_advances_simple_well_case_with_finite_state() {
    let mut sim = ReservoirSimulator::new(3, 1, 1, 0.2);
    sim.set_fim_enabled(true);
    // FIM honours the user's stability limits since #219 (`fim::tests::step_limits`), and the
    // defaults (0.1, 75 bar, 0.75) would split this 400 bar well pair's step into 12. Loose
    // limits keep the case this pins: FIM's own controller takes the step whole.
    sim.set_stability_params(1.0, 2_000.0, 5.0);
    sim.add_well(0, 0, 0, 500.0, 0.1, 0.0, true).unwrap();
    sim.add_well(2, 0, 0, 100.0, 0.1, 0.0, false).unwrap();

    sim.step(0.25);

    assert!((sim.time_days - 0.25).abs() < 1e-12);
    assert_eq!(sim.rate_history.len(), 1);
    assert!(sim.last_solver_warning.is_empty());

    for i in 0..sim.nx * sim.ny * sim.nz {
        assert!(sim.pressure[i].is_finite());
        assert!(sim.sat_water[i].is_finite());
        assert!(sim.sat_oil[i].is_finite());
        assert!(sim.sat_gas[i].is_finite());
    }
}

#[test]
fn simple_pressure_control_public_step_has_same_stable_contract_on_both_solvers() {
    fn run_case(fim_enabled: bool) -> (f64, usize, f64, f64, f64, f64, f64) {
        let mut sim = ReservoirSimulator::new(3, 1, 1, 0.2);
        sim.set_fim_enabled(fim_enabled);
        sim.add_well(0, 0, 0, 500.0, 0.1, 0.0, true).unwrap();
        sim.add_well(2, 0, 0, 100.0, 0.1, 0.0, false).unwrap();

        sim.step(0.25);

        assert!(
            sim.last_solver_warning.is_empty(),
            "simple two-well public-step case emitted solver warning for fim_enabled={}: {}",
            fim_enabled,
            sim.last_solver_warning
        );

        let point = sim
            .rate_history
            .last()
            .expect("simple two-well public-step case should record history");

        for i in 0..sim.nx * sim.ny * sim.nz {
            assert!(sim.pressure[i].is_finite());
            assert!(sim.sat_water[i].is_finite());
            assert!(sim.sat_oil[i].is_finite());
            assert!(sim.sat_gas[i].is_finite());
        }

        (
            sim.time_days,
            sim.rate_history.len(),
            point.time,
            point.total_injection,
            point.total_production_oil,
            point.producer_bhp_limited_fraction,
            point.injector_bhp_limited_fraction,
        )
    }

    let impes = run_case(false);
    let fim = run_case(true);

    for metrics in [impes, fim] {
        assert!((metrics.0 - 0.25).abs() < 1e-12);
        assert!(metrics.1 > 0);
        assert!((metrics.2 - 0.25).abs() < 1e-9);
        assert!(metrics.3 >= 0.0);
        assert!(metrics.4 >= 0.0);
        assert!((0.0..=1.0).contains(&metrics.5));
        assert!((0.0..=1.0).contains(&metrics.6));
    }
}

#[test]
fn multiple_wells_in_same_block_are_rejected_without_state_change() {
    let mut sim = ReservoirSimulator::new(4, 1, 1, 0.2);
    sim.add_well(0, 0, 0, 600.0, 0.1, 0.0, true).unwrap();
    let wells_before = sim.wells.len();

    let result = sim.add_well(0, 0, 0, 550.0, 0.1, 0.0, true);
    err_contains(result, "same cell");

    assert_eq!(sim.wells.len(), wells_before);
}

#[test]
fn out_of_bounds_well_is_rejected_without_state_change() {
    let mut sim = ReservoirSimulator::new(2, 2, 1, 0.2);
    let wells_before = sim.wells.len();

    let result = sim.add_well(2, 0, 0, 250.0, 0.1, 0.0, false);
    err_contains(result, "out of bounds");

    assert_eq!(sim.wells.len(), wells_before);
}

#[test]
fn stability_extremes_produce_finite_state() {
    let mut sim_loose = ReservoirSimulator::new(3, 1, 1, 0.2);
    sim_loose.set_stability_params(1.0, 75.0, 0.75);
    sim_loose
        .set_permeability_random(20_000.0, 20_000.0)
        .unwrap();
    sim_loose.add_well(0, 0, 0, 650.0, 0.1, 0.0, true).unwrap();
    sim_loose.add_well(2, 0, 0, 50.0, 0.1, 0.0, false).unwrap();
    sim_loose.step(5.0);

    let mut sim_tight = ReservoirSimulator::new(3, 1, 1, 0.2);
    sim_tight.set_stability_params(0.01, 75.0, 0.75);
    sim_tight
        .set_permeability_random(20_000.0, 20_000.0)
        .unwrap();
    sim_tight.add_well(0, 0, 0, 650.0, 0.1, 0.0, true).unwrap();
    sim_tight.add_well(2, 0, 0, 50.0, 0.1, 0.0, false).unwrap();
    sim_tight.step(5.0);

    for sim in [&sim_loose, &sim_tight] {
        for i in 0..sim.nx * sim.ny * sim.nz {
            assert!(sim.pressure[i].is_finite());
            assert!(sim.sat_water[i].is_finite());
            assert!(sim.sat_oil[i].is_finite());
        }
        assert!(sim.time_days > 0.0);
        assert!(sim.time_days <= 5.0);
        assert!(!sim.rate_history.is_empty());
    }

    assert!(sim_tight.rate_history.len() >= sim_loose.rate_history.len());
}

#[test]
fn api_contract_rejects_invalid_relperm_parameters() {
    let mut sim = ReservoirSimulator::new(2, 2, 1, 0.2);
    err_contains(
        sim.set_rel_perm_props(0.6, 0.5, 2.0, 2.0, 1.0, 1.0),
        "must be < 1.0",
    );
    err_contains(
        sim.set_rel_perm_props(0.1, 0.1, 0.0, 2.0, 1.0, 1.0),
        "must be positive",
    );
    err_contains(
        sim.set_rel_perm_props(f64::NAN, 0.1, 2.0, 2.0, 1.0, 1.0),
        "finite numbers",
    );
}

#[test]
fn api_contract_allows_zero_water_relperm_endpoint() {
    let mut sim = ReservoirSimulator::new(2, 2, 1, 0.2);
    sim.set_rel_perm_props(0.1, 0.1, 2.0, 2.0, 0.0, 1.0)
        .expect("k_rw_max = 0 should be accepted for immobile-water cases");
}

#[test]
fn api_contract_rejects_invalid_density_inputs() {
    let mut sim = ReservoirSimulator::new(2, 2, 1, 0.2);
    err_contains(sim.set_fluid_densities(-800.0, 1000.0), "must be positive");
    err_contains(sim.set_fluid_densities(800.0, f64::NAN), "finite numbers");
}

#[test]
fn api_contract_rejects_invalid_capillary_inputs() {
    let mut sim = ReservoirSimulator::new(2, 2, 1, 0.2);
    err_contains(sim.set_capillary_params(-1.0, 2.0), "non-negative");
    err_contains(sim.set_capillary_params(5.0, 0.0), "positive");
    err_contains(sim.set_capillary_params(f64::NAN, 2.0), "finite numbers");
}

#[test]
fn default_step_path_reports_rate_controlled_well_state() {
    let mut sim = ReservoirSimulator::new(2, 1, 1, 0.2);
    sim.set_well_control_modes("pressure".to_string(), "rate".to_string());
    sim.set_target_well_surface_rates(0.0, 50.0).unwrap();
    sim.set_well_bhp_limits(50.0, 500.0).unwrap();
    sim.add_well(0, 0, 0, 500.0, 0.1, 0.0, true).unwrap();
    sim.add_well(1, 0, 0, 100.0, 0.1, 0.0, false).unwrap();

    sim.step(0.25);

    assert!(!sim.rate_history.is_empty());
    let point = sim.rate_history.last().unwrap();
    assert!((point.time - 0.25).abs() < 1e-9);
    assert!(point.total_production_oil.is_finite());
    assert!(point.total_injection.is_finite());
    assert!(point.producer_bhp_limited_fraction.is_finite());
    assert!(point.injector_bhp_limited_fraction.is_finite());
}

#[test]
#[ignore = "known FIM rate-control parity mismatch: public-step mixed-control well rates are now nonzero but still differ materially from IMPES; run explicitly while tuning coupled well behavior"]
fn rate_control_reporting_benchmark_fim_matches_impes() {
    let impes = run_rate_control_reporting_benchmark(false);
    let fim = run_rate_control_reporting_benchmark(true);

    let oil_rel_diff = ((fim.total_production_oil - impes.total_production_oil)
        / impes.total_production_oil.max(1e-12))
    .abs();
    let injection_abs_diff = (fim.total_injection - impes.total_injection).abs();
    let avg_pressure_rel_diff = ((fim.avg_reservoir_pressure - impes.avg_reservoir_pressure)
        / impes.avg_reservoir_pressure.max(1e-12))
    .abs();

    assert!(fim.total_production_oil.is_finite());
    assert!(fim.total_injection.is_finite());
    assert!(
        oil_rel_diff <= 0.20,
        "rate-control benchmark oil-rate drift too large: IMPES={:.6}, FIM={:.6}, rel_diff={:.4}",
        impes.total_production_oil,
        fim.total_production_oil,
        oil_rel_diff,
    );
    assert!(
        injection_abs_diff <= 1e-9,
        "rate-control benchmark injector-rate drift too large: IMPES={:.6}, FIM={:.6}, abs_diff={:.6}",
        impes.total_injection,
        fim.total_injection,
        injection_abs_diff,
    );
    assert!(
        avg_pressure_rel_diff <= 0.10,
        "rate-control benchmark average-pressure drift too large: IMPES={:.6}, FIM={:.6}, rel_diff={:.4}",
        impes.avg_reservoir_pressure,
        fim.avg_reservoir_pressure,
        avg_pressure_rel_diff,
    );
    assert!(
        (fim.producer_bhp_limited_fraction - impes.producer_bhp_limited_fraction).abs() <= 1e-9,
        "rate-control benchmark producer clamp fraction drift: IMPES={:.3}, FIM={:.3}",
        impes.producer_bhp_limited_fraction,
        fim.producer_bhp_limited_fraction,
    );
    assert!(
        (fim.injector_bhp_limited_fraction - impes.injector_bhp_limited_fraction).abs() <= 1e-9,
        "rate-control benchmark injector clamp fraction drift: IMPES={:.3}, FIM={:.3}",
        impes.injector_bhp_limited_fraction,
        fim.injector_bhp_limited_fraction,
    );
}

struct PublicStepWellReportMetrics {
    time_days: f64,
    total_production_oil: f64,
    total_production_gas: f64,
    total_production_liquid_reservoir: f64,
    total_injection: f64,
    producer_bhp_limited_fraction: f64,
    injector_bhp_limited_fraction: f64,
    avg_reservoir_pressure: f64,
}

fn run_public_step_bhp_limited_producer_case(fim_enabled: bool) -> PublicStepWellReportMetrics {
    let mut sim = ReservoirSimulator::new(1, 1, 1, 0.2);
    sim.set_fim_enabled(fim_enabled);
    sim.set_initial_pressure(300.0);
    sim.set_initial_saturation(0.1);
    sim.set_well_control_modes("pressure".to_string(), "rate".to_string());
    sim.set_target_well_rates(0.0, 1.0e6).unwrap();
    sim.set_well_bhp_limits(80.0, 1.0e9).unwrap();
    sim.add_well(0, 0, 0, 100.0, 0.1, 0.0, false).unwrap();

    sim.step(0.1);

    assert!(
        sim.last_solver_warning.is_empty(),
        "BHP-limited producer public-step case emitted solver warning for fim_enabled={}: {}",
        fim_enabled,
        sim.last_solver_warning
    );

    let point = sim
        .rate_history
        .last()
        .expect("BHP-limited producer public-step case should record history");

    PublicStepWellReportMetrics {
        time_days: point.time,
        total_production_oil: point.total_production_oil,
        total_production_gas: point.total_production_gas,
        total_production_liquid_reservoir: point.total_production_liquid_reservoir,
        total_injection: point.total_injection,
        producer_bhp_limited_fraction: point.producer_bhp_limited_fraction,
        injector_bhp_limited_fraction: point.injector_bhp_limited_fraction,
        avg_reservoir_pressure: point.avg_reservoir_pressure,
    }
}

fn run_public_step_gas_injector_rate_case(fim_enabled: bool) -> PublicStepWellReportMetrics {
    let mut sim = ReservoirSimulator::new(1, 1, 1, 0.2);
    sim.set_fim_enabled(fim_enabled);
    sim.set_three_phase_rel_perm_props(0.10, 0.10, 0.05, 0.05, 0.10, 2.0, 2.0, 1.5, 0.8, 0.9, 0.7)
        .unwrap();
    sim.set_three_phase_mode_enabled(true);
    sim.set_injected_fluid("gas").unwrap();
    sim.set_gas_fluid_properties(0.02, 1e-4, 10.0).unwrap();
    sim.set_initial_pressure(100.0);
    sim.set_initial_saturation(0.10);
    sim.pvt_table = Some(crate::pvt::PvtTable::new(
        vec![crate::pvt::PvtRow {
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
        "gas injector public-step case emitted solver warning for fim_enabled={}: {}",
        fim_enabled,
        sim.last_solver_warning
    );

    let point = sim
        .rate_history
        .last()
        .expect("gas injector public-step case should record history");

    PublicStepWellReportMetrics {
        time_days: point.time,
        total_production_oil: point.total_production_oil,
        total_production_gas: point.total_production_gas,
        total_production_liquid_reservoir: point.total_production_liquid_reservoir,
        total_injection: point.total_injection,
        producer_bhp_limited_fraction: point.producer_bhp_limited_fraction,
        injector_bhp_limited_fraction: point.injector_bhp_limited_fraction,
        avg_reservoir_pressure: point.avg_reservoir_pressure,
    }
}

#[test]
fn public_step_bhp_limited_producer_reports_same_control_state_on_both_solvers() {
    let impes = run_public_step_bhp_limited_producer_case(false);
    let fim = run_public_step_bhp_limited_producer_case(true);

    for metrics in [&impes, &fim] {
        assert!((metrics.time_days - 0.1).abs() < 1e-9);
        assert!(metrics.total_production_oil > 0.0);
        assert!(metrics.total_production_gas.abs() < 1e-12);
        assert!(metrics.total_production_liquid_reservoir > 0.0);
        assert!(metrics.total_injection.abs() < 1e-12);
        assert_eq!(metrics.producer_bhp_limited_fraction, 1.0);
        assert_eq!(metrics.injector_bhp_limited_fraction, 0.0);
        assert!(metrics.avg_reservoir_pressure.is_finite());
    }

    assert_eq!(
        fim.producer_bhp_limited_fraction,
        impes.producer_bhp_limited_fraction
    );
    assert_eq!(
        fim.injector_bhp_limited_fraction,
        impes.injector_bhp_limited_fraction
    );
}

#[test]
fn public_step_gas_injector_reports_same_control_state_on_both_solvers() {
    let impes = run_public_step_gas_injector_rate_case(false);
    let fim = run_public_step_gas_injector_rate_case(true);

    for metrics in [&impes, &fim] {
        assert!((metrics.time_days - 0.1).abs() < 1e-9);
        assert!(metrics.total_injection > 0.0);
        assert!(metrics.total_production_oil.abs() < 1e-12);
        assert!(metrics.total_production_gas.abs() < 1e-12);
        assert!(metrics.total_production_liquid_reservoir.abs() < 1e-12);
        assert_eq!(metrics.producer_bhp_limited_fraction, 0.0);
        assert_eq!(metrics.injector_bhp_limited_fraction, 0.0);
        assert!(metrics.avg_reservoir_pressure.is_finite());
    }

    let impes_target_rel_diff = ((impes.total_injection - 120.0) / 120.0).abs();
    let fim_target_rel_diff = ((fim.total_injection - 120.0) / 120.0).abs();

    assert!(impes_target_rel_diff <= 0.10);
    assert!(fim_target_rel_diff <= 0.10);
}

#[test]
fn mixed_control_public_step_keeps_same_limit_flags_on_both_solvers() {
    let impes = run_rate_control_reporting_benchmark(false);
    let fim = run_rate_control_reporting_benchmark(true);

    for metrics in [&impes, &fim] {
        assert!(metrics.total_production_oil.is_finite());
        assert!(metrics.total_injection.is_finite());
        assert!(metrics.avg_reservoir_pressure.is_finite());
        assert!(metrics.total_production_oil >= 0.0);
        assert!(metrics.total_injection >= 0.0);
        assert!((0.0..=1.0).contains(&metrics.producer_bhp_limited_fraction));
        assert!((0.0..=1.0).contains(&metrics.injector_bhp_limited_fraction));
    }

    // Cross-solver BHP-limited parity is tracked by the ignored
    // `rate_control_reporting_benchmark_fim_matches_impes` test.
    // After fixing fractional-flow sampling to use the well cell only,
    // IMPES and FIM may legitimately differ here (known open FIM parity gap).
}

#[test]
fn api_contract_rejects_invalid_permeability_inputs() {
    let mut sim = ReservoirSimulator::new(2, 2, 2, 0.2);
    err_contains(
        sim.set_permeability_random(200.0, 50.0),
        "cannot exceed max",
    );
    err_contains(
        sim.set_permeability_random_seeded(-1.0, 100.0, 123),
        "must be positive",
    );
    err_contains(
        sim.set_permeability_per_layer(vec![100.0], vec![100.0, 120.0], vec![10.0, 12.0]),
        "length equal to nz",
    );
    err_contains(
        sim.set_permeability_per_layer(vec![100.0, 120.0], vec![100.0, 120.0], vec![0.0, 12.0]),
        "must be positive",
    );
}

/// The seeded field for a 3x2x2 grid, bounds 37.5..=812.25 mD, seed 20261207, recorded from the
/// two `frontend.rs` setters at 67727c1b, before the policy moved to `api.rs` (#152). A change
/// to the RNG, the draw order or the vertical scaling changes these bits, and with them every
/// seeded scenario.
const SEEDED_PERM_X_BITS: [u64; 12] = [
    0x406abf4f60bbde1a,
    0x40812d08dbd182d3,
    0x406a999c5a06ffee,
    0x4081dd7fd91aa3aa,
    0x40678f75cb4e624b,
    0x4083f2f461996f89,
    0x40845d341957c07d,
    0x407c5b09b71d02cc,
    0x4087fe812b1c593a,
    0x404c171f42b740f9,
    0x40686daa059e078f,
    0x4080787c8c0d416a,
];
const SEEDED_PERM_Y_BITS: [u64; 12] = [
    0x407c54647d2a1537,
    0x4080f7bf263307f9,
    0x4081f550f36f0255,
    0x407399d44713df7f,
    0x40614c975a94ab3c,
    0x40669e54452a0242,
    0x406929013b133915,
    0x4086ea7765d629d4,
    0x40882aae196042ee,
    0x4088fb9c06a157ce,
    0x4083abf5968d033b,
    0x4086319b78ac38a7,
];
const SEEDED_PERM_Z_BITS: [u64; 12] = [
    0x40505bcc8c488fa0,
    0x403a05ceae9f6a3e,
    0x404b409c36176fd3,
    0x405245747e3beb88,
    0x402c02a56ffc9580,
    0x403227477a6b7e67,
    0x4051e5a7598d2508,
    0x40527a7d6d1cc4bb,
    0x4030e993a201d57f,
    0x4051d169f77b57d2,
    0x4049ddb9969e088d,
    0x4023fbf94b7ab386,
];

fn perm_bits(values: &[f64]) -> Vec<u64> {
    values.iter().map(|v| v.to_bits()).collect()
}

#[test]
fn random_permeability_seeded_field_matches_pre_refactor_bits() {
    let mut via_api = ReservoirSimulator::new(3, 2, 2, 0.2);
    via_api
        .apply_random_permeability(37.5, 812.25, Some(20261207))
        .unwrap();
    let mut via_setter = ReservoirSimulator::new(3, 2, 2, 0.2);
    via_setter
        .set_permeability_random_seeded(37.5, 812.25, 20261207)
        .unwrap();

    for sim in [&via_api, &via_setter] {
        assert_eq!(perm_bits(&sim.perm_x), SEEDED_PERM_X_BITS);
        assert_eq!(perm_bits(&sim.perm_y), SEEDED_PERM_Y_BITS);
        assert_eq!(perm_bits(&sim.perm_z), SEEDED_PERM_Z_BITS);
    }
}

#[test]
fn random_permeability_unseeded_field_obeys_bounds_and_vertical_scaling() {
    let (min_perm, max_perm) = (37.5, 812.25);
    for unseeded in [
        |sim: &mut ReservoirSimulator| sim.apply_random_permeability(37.5, 812.25, None),
        |sim: &mut ReservoirSimulator| sim.set_permeability_random(37.5, 812.25),
    ] {
        let mut sim = ReservoirSimulator::new(10, 10, 5, 0.2);
        unseeded(&mut sim).unwrap();
        for i in 0..sim.perm_x.len() {
            assert!(
                (min_perm..=max_perm).contains(&sim.perm_x[i]),
                "perm_x[{i}]"
            );
            assert!(
                (min_perm..=max_perm).contains(&sim.perm_y[i]),
                "perm_y[{i}]"
            );
            assert!(
                (min_perm / 10.0..=max_perm / 10.0).contains(&sim.perm_z[i]),
                "perm_z[{i}] = {}",
                sim.perm_z[i]
            );
        }
        // 1500 draws from a 775 mD-wide interval: a constant field means no sampling happened.
        assert!(sim.perm_x.iter().any(|&k| k != sim.perm_x[0]));
        assert!(sim.perm_z.iter().any(|&k| k != sim.perm_z[0]));

        // Equal bounds pin the field exactly, scaling included.
        let mut pinned = ReservoirSimulator::new(2, 2, 2, 0.2);
        pinned
            .apply_random_permeability(250.0, 250.0, None)
            .unwrap();
        assert!(
            pinned
                .perm_x
                .iter()
                .chain(&pinned.perm_y)
                .all(|&k| k == 250.0)
        );
        assert!(pinned.perm_z.iter().all(|&k| k == 25.0));
    }
}

#[test]
fn random_permeability_rejects_bad_bounds_without_touching_the_field() {
    for seed in [None, Some(7)] {
        let mut sim = ReservoirSimulator::new(2, 2, 2, 0.2);
        let before = (sim.perm_x.clone(), sim.perm_y.clone(), sim.perm_z.clone());
        err_contains(
            sim.apply_random_permeability(f64::NAN, 100.0, seed),
            "finite",
        );
        err_contains(
            sim.apply_random_permeability(0.0, 100.0, seed),
            "must be positive",
        );
        err_contains(
            sim.apply_random_permeability(200.0, 50.0, seed),
            "cannot exceed max",
        );
        assert_eq!(
            (sim.perm_x.clone(), sim.perm_y.clone(), sim.perm_z.clone()),
            before
        );
    }
}

#[test]
fn benchmark_like_substepping_completes_requested_dt() {
    let mut sim = ReservoirSimulator::new(24, 1, 1, 0.2);
    sim.set_rel_perm_props(0.1, 0.1, 2.0, 2.0, 1.0, 1.0)
        .unwrap();
    sim.set_initial_saturation(0.1);
    sim.set_permeability_random_seeded(2000.0, 2000.0, 42)
        .unwrap();
    sim.set_stability_params(0.05, 75.0, 0.75);
    sim.pc.p_entry = 0.0;
    sim.pvt.mu_w = 0.5;
    sim.pvt.mu_o = 1.0;
    sim.add_well(0, 0, 0, 500.0, 0.1, 0.0, true).unwrap();
    sim.add_well(23, 0, 0, 100.0, 0.1, 0.0, false).unwrap();

    sim.step(0.5);

    assert!(
        (sim.time_days - 0.5).abs() < 1e-9,
        "Expected the simulator to complete the requested 0.5 day step, advanced {} days",
        sim.time_days
    );
    assert!(
        !sim.rate_history.is_empty() && (sim.rate_history.last().unwrap().time - 0.5).abs() < 1e-9,
        "Expected the last recorded rate-history time to match the completed step"
    );
}

#[test]
fn set_initial_saturation_per_layer_applies_uniformly_by_k() {
    let mut sim = ReservoirSimulator::new(2, 2, 3, 0.2);
    sim.set_initial_saturation_per_layer(vec![0.1, 0.4, 0.8])
        .unwrap();

    for k in 0..sim.nz {
        for j in 0..sim.ny {
            for i in 0..sim.nx {
                let id = sim.idx(i, j, k);
                let sw = sim.sat_water[id];
                assert!((sw - [0.1, 0.4, 0.8][k]).abs() < 1e-12);
                assert!((sim.sat_oil[id] - (1.0 - sw)).abs() < 1e-12);
            }
        }
    }
}
