use crate::ReservoirSimulator;
use crate::pvt::{PvtRow, PvtTable};

#[test]
fn impes_saturation_cap_counts_the_oil_change() {
    // At the bubble point, depletion makes immobile connate water swell and liberates gas.
    // Both saturations rise, so oil moves more than either phase on its own.
    let mut sim = ReservoirSimulator::new(1, 1, 1, 0.2);
    sim.set_fim_enabled(false);
    sim.set_three_phase_rel_perm_props(0.10, 0.10, 0.05, 0.05, 0.10, 2.0, 2.0, 1.5, 0.8, 0.9, 0.7)
        .unwrap();
    sim.set_three_phase_mode_enabled(true);
    sim.set_initial_pressure(150.0);
    sim.set_initial_saturation(0.10);
    sim.set_initial_gas_saturation(0.0);
    sim.set_fluid_compressibilities(1e-5, 1.5e-2).unwrap();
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
            row(100.0, 5.0, 1.08, 1.5, 0.016, 0.02),
            row(150.0, 15.0, 1.12, 1.2, 0.010, 0.025),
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
    let cap = 0.01;
    sim.set_stability_params(cap, 2_000.0, 5.0);
    sim.add_well(0, 0, 0, 80.0, 0.1, 0.0, false).unwrap();

    let mut previous = [sim.sat_water[0], sim.sat_oil[0], sim.sat_gas[0]];
    for _ in 0..4 {
        sim.step(10.0);
    }
    assert!(
        (sim.time_days - 40.0).abs() < 1e-12,
        "{}",
        sim.last_solver_warning
    );

    let mut worst = [0.0_f64; 3];
    for point in sim.rate_history() {
        // The reported averages are the cell values. Recover oil by closure, allowing for
        // the pressure iteration's residual in the volume constraint.
        let sw = point.avg_water_saturation;
        let sg = point.avg_gas_saturation;
        let current = [sw, 1.0 - sw - sg, sg];
        for phase in 0..3 {
            worst[phase] = worst[phase].max((current[phase] - previous[phase]).abs());
        }
        previous = current;
    }
    assert!(
        worst[1] > worst[0].max(worst[2]),
        "largest changes {worst:?}"
    );
    assert!(
        worst.iter().all(|&change| change <= cap + 2e-6),
        "largest cell changes [Sw, So, Sg] {worst:?}, limit {cap}"
    );
}

#[test]
fn adaptive_timestep_produces_multiple_substeps_for_strong_flow() {
    let mut sim = ReservoirSimulator::new(3, 1, 1, 0.2);
    sim.set_fim_enabled(false);
    sim.set_permeability_random(100_000.0, 100_000.0).unwrap();
    sim.set_stability_params(0.01, 75.0, 0.75);
    sim.add_well(0, 0, 0, 700.0, 0.1, 0.0, true).unwrap();
    sim.add_well(2, 0, 0, 50.0, 0.1, 0.0, false).unwrap();

    sim.step(30.0);

    assert!(sim.rate_history.len() > 1);
    assert!(sim.time_days > 0.0);
    assert!((sim.time_days - 30.0).abs() < 1e-9);
}

#[test]
fn pressure_resolve_on_substep_produces_physical_results() {
    let mut sim = ReservoirSimulator::new(5, 1, 1, 0.2);
    sim.set_fim_enabled(false);
    sim.set_permeability_random_seeded(100_000.0, 100_000.0, 42)
        .unwrap();
    sim.set_stability_params(0.02, 50.0, 0.5);
    sim.pc.p_entry = 0.0;
    sim.add_well(0, 0, 0, 600.0, 0.1, 0.0, true).unwrap();
    sim.add_well(4, 0, 0, 100.0, 0.1, 0.0, false).unwrap();

    sim.step(20.0);

    assert!(
        sim.rate_history.len() > 1,
        "Expected sub-stepping, got {} entries",
        sim.rate_history.len()
    );

    for i in 0..sim.nx * sim.ny * sim.nz {
        assert!(
            sim.pressure[i].is_finite(),
            "Pressure not finite at cell {}",
            i
        );
        assert!(sim.sat_water[i].is_finite(), "Sw not finite at cell {}", i);
        assert!(
            sim.sat_water[i] >= sim.scal.s_wc - 1e-9,
            "Sw below s_wc at cell {}",
            i
        );
        assert!(
            sim.sat_water[i] <= 1.0 - sim.scal.s_or + 1e-9,
            "Sw above 1-s_or at cell {}",
            i
        );
        assert!((sim.sat_water[i] + sim.sat_oil[i] - 1.0).abs() < 1e-8);
    }

    for i in 0..sim.nx * sim.ny * sim.nz {
        assert!(
            sim.pressure[i] > 50.0 && sim.pressure[i] < 700.0,
            "Pressure {} at cell {} outside physical range",
            sim.pressure[i],
            i
        );
    }

    for entry in &sim.rate_history {
        assert!(
            entry.material_balance_error_m3.is_finite(),
            "MB error not finite"
        );
        assert!(
            entry.material_balance_error_oil_m3.is_finite(),
            "oil MB error not finite"
        );
    }
}

#[test]
fn rate_controlled_flowing_bhp_is_reported_from_accepted_pressure() {
    let mut sim = ReservoirSimulator::new(3, 3, 1, 0.2);
    sim.set_fim_enabled(false);
    sim.set_initial_pressure(300.0);
    sim.set_permeability_per_layer(vec![10.0], vec![10.0], vec![10.0])
        .unwrap();
    sim.set_well_control_modes("pressure".to_string(), "rate".to_string());
    sim.set_target_well_rates(0.0, 1.0).unwrap();
    sim.set_well_bhp_limits(0.0, 500.0).unwrap();
    sim.add_well(1, 1, 0, 50.0, 0.1, 0.0, false).unwrap();

    let initial_control = sim
        .resolve_well_control_for_pressures(&sim.wells[0], &sim.pressure)
        .and_then(|control| control.flowing_bhp)
        .expect("initial rate control should resolve a flowing BHP");

    sim.step(0.02);

    let accepted_control = sim
        .resolve_well_control_for_pressures(&sim.wells[0], &sim.pressure)
        .and_then(|control| control.flowing_bhp)
        .expect("accepted rate control should resolve a flowing BHP");
    let reported = sim.wells[0]
        .flowing_bhp
        .expect("the accepted step should publish flowing BHP");

    assert!(
        accepted_control < initial_control,
        "drawdown should move BHP below its initial-state value"
    );
    assert!(
        (reported - accepted_control).abs() < 1e-10,
        "reported BHP {reported} must match accepted-state BHP {accepted_control}, not initial-state BHP {initial_control}"
    );
}

/// #311: the decision that stalled an injector at its maximum BHP. From 309.1 bar the 310 bar
/// ceiling can deliver 1.11 times the 1 m³/day target, and the trial takes the cell to where it
/// delivers less. No limit that scales with dt objects to these trials, and the switch is part
/// of the solve, so the timestep must not be cut. It used to be halved at every dt.
#[test]
fn injector_bhp_switch_does_not_cut_the_timestep() {
    for layers in [1, 2] {
        let mut sim = ReservoirSimulator::new(1, 1, layers, 0.2);
        sim.set_fim_enabled(false);
        sim.set_cell_dimensions(10.0, 10.0, 1.0).unwrap();
        sim.set_initial_pressure(309.1);
        sim.set_initial_saturation(0.3);
        sim.set_fluid_compressibilities(1e-4, 1e-5).unwrap();
        sim.set_capillary_params(0.0, 2.0).unwrap();
        sim.set_gravity_enabled(false);
        sim.set_stability_params(0.1, 75.0, 0.75);
        sim.set_permeability_per_layer(
            vec![100.0; layers],
            vec![100.0; layers],
            vec![10.0; layers],
        )
        .unwrap();
        for k in 0..layers {
            sim.add_well_with_id(0, 0, k, 310.0, 0.1, 0.0, true, "injector".to_string())
                .unwrap();
        }
        sim.set_well_schedule(
            "injector".to_string(),
            "rate".to_string(),
            layers as f64,
            f64::NAN,
            310.0,
            true,
        )
        .unwrap();
        sim.update_dynamic_well_productivity_indices();

        let limited = |dt: f64| {
            let step = sim.calculate_fluxes(dt);
            assert!(step.converged, "{layers} layers, dt {dt}");
            assert_eq!(step.change_factor, 1.0, "{layers} layers, dt {dt}");
            assert_eq!(step.stable_dt_factor, 1.0, "{layers} layers, dt {dt}");
            step.well_controls[0].unwrap().bhp_limited
        };
        assert!(!limited(1e-6));
        // Into the old 5% margin, then past the switch.
        assert!(!limited(1e-4));
        assert!(limited(2e-3) && limited(1.0));
    }
}
