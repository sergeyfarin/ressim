use nalgebra::DVector;

use crate::ReservoirSimulator;
use crate::impes::pressure::TransportDeltas;
use crate::well_control::{ProducerControlState, ResolvedWellControl, WellControlDecision};

#[test]
fn transport_reporting_reuses_rate_control_decision() {
    let mut sim = ReservoirSimulator::new(1, 1, 1, 0.2);
    sim.set_three_phase_rel_perm_props(0.10, 0.10, 0.05, 0.05, 0.10, 2.0, 2.0, 1.5, 0.8, 0.9, 0.7)
        .unwrap();
    sim.set_three_phase_mode_enabled(true);
    sim.set_injected_fluid("gas").unwrap();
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
    sim.add_well(0, 0, 0, 100.0, 0.1, 0.0, true).unwrap();

    let controls = vec![Some(ResolvedWellControl {
        decision: WellControlDecision::Rate { q_m3_day: -30.0 },
        bhp_limited: false,
        producer_state: None,
        // Reporting-only field; these fixtures assert transport, not BHP.
        flowing_bhp: None,
    })];

    sim.update_saturations_and_pressure(
        &DVector::from_vec(vec![300.0]),
        &TransportDeltas::zeros(1),
        &controls,
        1.0,
    );

    let latest = sim
        .rate_history
        .last()
        .expect("rate history should have an entry");
    assert!((latest.total_injection - 360.0).abs() < 1e-6);
    assert_eq!(latest.injector_bhp_limited_fraction, 0.0);
}

/// Producing GOR must be reported for a small-but-nonzero oil rate.
///
/// This used to assert `producing_gor == 0` below a 10 Sm³/day absolute floor. That floor
/// hid the diagnostic exactly where it matters most — a depleting solution-gas-drive well
/// whose oil rate has decayed into single digits still has a perfectly well-defined, and
/// rising, GOR. A reported 0 now means "no surface oil production" only; see
/// `reporting.rs::MIN_GOR_OIL_RATE_SC_DAY` and `docs/THREE_PHASE_VALIDATION.md`.
#[test]
fn producing_gor_is_reported_when_oil_rate_is_small_but_nonzero() {
    let mut sim = ReservoirSimulator::new(1, 1, 1, 0.2);
    sim.set_three_phase_rel_perm_props(0.10, 0.10, 0.05, 0.05, 0.10, 2.0, 2.0, 1.5, 0.8, 0.9, 0.7)
        .unwrap();
    sim.set_three_phase_mode_enabled(true);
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
    sim.add_well(0, 0, 0, 100.0, 0.1, 0.0, false).unwrap();

    let id = sim.idx(0, 0, 0);
    sim.pressure[id] = 300.0;
    sim.sat_water[id] = 0.12;
    sim.sat_gas[id] = 0.879_999;
    sim.sat_oil[id] = 0.000_001;

    let controls = vec![Some(ResolvedWellControl {
        decision: WellControlDecision::Bhp { bhp_bar: 100.0 },
        bhp_limited: false,
        producer_state: Some(ProducerControlState {
            water_fraction: 0.12,
            oil_fraction: 0.000_001,
            gas_fraction: 0.879_999,
            oil_fvf: sim.get_b_o_cell(id, sim.pressure[id]).max(1e-9),
            gas_fvf: sim.get_b_g(sim.pressure[id]).max(1e-9),
            rs_sm3_sm3: sim.rs[id],
        }),
        // Reporting-only field; these fixtures assert transport, not BHP.
        flowing_bhp: None,
    })];

    sim.update_saturations_and_pressure(
        &DVector::from_vec(vec![300.0]),
        &TransportDeltas::zeros(1),
        &controls,
        1.0,
    );

    let latest = sim
        .rate_history
        .last()
        .expect("rate history should have an entry");
    assert!(
        latest.total_production_oil > 0.0,
        "fixture should still produce some oil: {}",
        latest.total_production_oil
    );
    assert!(
        latest.producing_gor.is_finite() && latest.producing_gor > 0.0,
        "producing GOR should be reported for a small nonzero oil rate, got {}",
        latest.producing_gor
    );
    // Rs is zero in this fixture, so there is no dissolved-gas term and the reported ratio
    // must be exactly the free-gas rate over the oil rate.
    assert!(
        (latest.producing_gor - latest.total_production_gas / latest.total_production_oil).abs()
            < 1e-9,
        "producing GOR {} should equal gas/oil = {}",
        latest.producing_gor,
        latest.total_production_gas / latest.total_production_oil
    );
}

/// The remaining reason `producing_gor` can be zero: no surface oil in the denominator at
/// all, where the ratio is genuinely undefined rather than merely small.
#[test]
fn producing_gor_is_zero_when_there_is_no_oil_production() {
    let mut sim = ReservoirSimulator::new(1, 1, 1, 0.2);
    sim.set_three_phase_rel_perm_props(0.10, 0.10, 0.05, 0.05, 0.10, 2.0, 2.0, 1.5, 0.8, 0.9, 0.7)
        .unwrap();
    sim.set_three_phase_mode_enabled(true);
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
    sim.add_well(0, 0, 0, 100.0, 0.1, 0.0, false).unwrap();

    let id = sim.idx(0, 0, 0);
    sim.pressure[id] = 300.0;
    sim.sat_water[id] = 0.12;
    sim.sat_gas[id] = 0.88;
    sim.sat_oil[id] = 0.0;

    let controls = vec![Some(ResolvedWellControl {
        decision: WellControlDecision::Bhp { bhp_bar: 100.0 },
        bhp_limited: false,
        producer_state: Some(ProducerControlState {
            water_fraction: 0.12,
            oil_fraction: 0.0,
            gas_fraction: 0.88,
            oil_fvf: sim.get_b_o_cell(id, sim.pressure[id]).max(1e-9),
            gas_fvf: sim.get_b_g(sim.pressure[id]).max(1e-9),
            rs_sm3_sm3: sim.rs[id],
        }),
        flowing_bhp: None,
    })];

    sim.update_saturations_and_pressure(
        &DVector::from_vec(vec![300.0]),
        &TransportDeltas::zeros(1),
        &controls,
        1.0,
    );

    let latest = sim
        .rate_history
        .last()
        .expect("rate history should have an entry");
    assert_eq!(latest.total_production_oil, 0.0);
    assert_eq!(latest.producing_gor, 0.0);
}

#[test]
fn producer_reporting_uses_same_sampled_near_well_mixture() {
    let mut sim = ReservoirSimulator::new(2, 2, 1, 0.2);
    sim.set_initial_pressure(200.0);
    sim.set_initial_saturation(0.12);
    sim.set_three_phase_rel_perm_props(
        0.12, 0.12, 0.04, 0.04, 0.18, 2.0, 2.5, 1.5, 1e-5, 1.0, 0.984,
    )
    .unwrap();
    sim.set_three_phase_mode_enabled(true);
    sim.set_well_control_modes("pressure".to_string(), "rate".to_string());
    sim.add_well(1, 1, 0, 100.0, 0.1, 0.0, false).unwrap();

    let producer_id = sim.idx(1, 1, 0);
    let left_id = sim.idx(0, 1, 0);
    let down_id = sim.idx(1, 0, 0);
    let diag_id = sim.idx(0, 0, 0);

    sim.sat_water = vec![0.12; 4];
    sim.sat_gas[producer_id] = 0.25;
    sim.sat_oil[producer_id] = 1.0 - sim.sat_water[producer_id] - sim.sat_gas[producer_id];
    for id in [left_id, down_id, diag_id] {
        sim.sat_gas[id] = 0.0;
        sim.sat_oil[id] = 1.0 - sim.sat_water[id];
    }

    let (sample_fw, sample_fo, sample_fg) =
        sim.producer_control_phase_fractions_for_pressures(&sim.wells[0], &sim.pressure);
    let cached_state = ProducerControlState {
        water_fraction: sample_fw,
        oil_fraction: sample_fo,
        gas_fraction: sample_fg,
        oil_fvf: sim
            .get_b_o_cell(producer_id, sim.pressure[producer_id])
            .max(1e-9),
        gas_fvf: sim.get_b_g(sim.pressure[producer_id]).max(1e-9),
        rs_sm3_sm3: sim.rs[producer_id],
    };

    let controls = vec![Some(ResolvedWellControl {
        decision: WellControlDecision::Rate { q_m3_day: 1000.0 },
        bhp_limited: false,
        producer_state: Some(cached_state),
        // Reporting-only field; these fixtures assert transport, not BHP.
        flowing_bhp: None,
    })];

    sim.update_saturations_and_pressure(
        &DVector::from_vec(vec![150.0, 150.0, 150.0, 150.0]),
        &TransportDeltas::zeros(4),
        &controls,
        1.0,
    );

    let latest = sim
        .rate_history
        .last()
        .expect("rate history should have an entry");
    let expected_oil_sc = 1000.0 * cached_state.oil_fraction / cached_state.oil_fvf;
    let expected_total_gas_sc = 1000.0 * cached_state.gas_fraction / cached_state.gas_fvf
        + expected_oil_sc * cached_state.rs_sm3_sm3;

    assert!((latest.total_production_oil - expected_oil_sc).abs() < 1e-9);
    assert!((latest.total_production_gas - expected_total_gas_sc).abs() < 1e-9);
    assert!((latest.total_production_liquid_reservoir - 1000.0).abs() < 1e-9);
    assert!(sample_fo > 0.0 && sample_fo < 1.0);
    assert!(sample_fg > 0.0);
    assert!(sample_fw >= 0.0);
}

/// A phase leaves a cell with that cell's own mobility, also when the flow reverses within the
/// substep, so a phase that is immobile there stays (#321).
#[test]
fn a_reversed_face_takes_nothing_from_a_cell_where_the_phase_is_immobile() {
    // (three-phase, the immobile phase, its cell's Sw and Sg)
    for (three_phase, phase, sw, sg) in [
        (false, "water", 0.1, 0.0),
        (false, "oil", 0.9, 0.0),
        (true, "water", 0.1, 0.2),
        (true, "oil", 0.9, 0.0),
        (true, "gas", 0.4, 0.05),
    ] {
        for mobile in [0, 1] {
            let label = format!("three-phase {three_phase}, {phase}, mobile in cell {mobile}");
            let immobile = 1 - mobile;
            let mut sim = ReservoirSimulator::new(2, 1, 1, 0.2);
            sim.set_initial_pressure(300.0);
            sim.set_rel_perm_props(0.1, 0.1, 2.0, 2.0, 1.0, 1.0)
                .unwrap();
            sim.set_capillary_params(0.0, 2.0).unwrap();
            if three_phase {
                sim.set_three_phase_rel_perm_props(
                    0.10, 0.10, 0.05, 0.05, 0.10, 2.0, 2.0, 1.5, 0.8, 0.9, 0.7,
                )
                .unwrap();
                sim.set_three_phase_mode_enabled(true);
            }
            for (id, sw, sg) in [
                (mobile, 0.4, if three_phase { 0.2 } else { 0.0 }),
                (immobile, sw, sg),
            ] {
                sim.sat_water[id] = sw;
                sim.sat_gas[id] = sg;
                sim.sat_oil[id] = 1.0 - sw - sg;
            }
            // The mobile cell is upstream at the start, the other one at the solved pressure.
            sim.pressure[mobile] = 310.0;
            sim.pressure[immobile] = 300.0;
            let start = DVector::from_vec(sim.pressure.clone());
            let mut reversed = DVector::from_vec(vec![300.0; 2]);
            reversed[immobile] = 310.0;

            let change = |pressure: &DVector<f64>| {
                let deltas = sim.transport_deltas(pressure, &[], 0.01).deltas;
                match phase {
                    "water" => deltas.water_sc,
                    "oil" => deltas.oil_sc,
                    _ => deltas.free_gas_sc,
                }
            };
            assert_eq!(change(&reversed), vec![0.0; 2], "{label}");
            assert!(change(&start)[immobile] > 0.0, "{label}");
        }
    }
}

/// Viscous oil starts out flowing towards a watered-out cell, and the wells turn the face round
/// within the substep. Water then flows back about a hundred times more easily, so a correction
/// that kept the coupling of the first direction would overshoot at every iterate (#321).
#[test]
fn volume_balance_converges_when_a_face_reverses_to_a_much_larger_mobility() {
    let mut sim = ReservoirSimulator::new(2, 1, 1, 0.2);
    sim.set_cell_dimensions(10.0, 10.0, 1.0).unwrap();
    sim.set_fluid_properties(50.0, 0.5).unwrap();
    sim.set_initial_pressure(300.0);
    sim.set_initial_saturation(0.1);
    sim.set_rel_perm_props(0.1, 0.1, 2.0, 2.0, 1.0, 1.0)
        .unwrap();
    sim.set_capillary_params(0.0, 2.0).unwrap();
    sim.set_permeability_per_layer(vec![400.0], vec![400.0], vec![40.0])
        .unwrap();
    sim.set_well_control_modes("pressure".to_string(), "pressure".to_string());
    sim.sat_water[1] = 0.9;
    sim.sat_oil[1] = 0.1;
    sim.pressure = vec![301.0, 300.0];
    sim.add_well(0, 0, 0, 200.0, 0.1, 0.0, false).unwrap();
    sim.add_well(1, 0, 0, 400.0, 0.1, 0.0, true).unwrap();
    sim.update_dynamic_well_productivity_indices();

    let step = sim.calculate_fluxes(0.01);

    assert!(step.p_new[1] > step.p_new[0], "the face must reverse");
    assert!(step.converged);
}
