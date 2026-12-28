//! #268: a FIM run nobody traces does no trace work, and reading the trace changes no result.

use crate::ReservoirSimulator;
use crate::fim::diagnostic_work::{self, KINDS, Kind};
use crate::pvt::{PvtRow, PvtTable};

#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) enum Fluids {
    /// Two-phase waterflood between BHP wells.
    Water,
    /// Three-phase gas injection above the bubble point, rate wells, no redissolution.
    Gas,
}

/// An areal injector/producer pair in opposite corners, shaped like the `water-pressure` and
/// `gas-rate` diagnostic presets.
pub(super) fn corner_pair(
    fluids: Fluids,
    nx: usize,
    ny: usize,
    opm_aligned: bool,
) -> ReservoirSimulator {
    let gas = fluids == Fluids::Gas;
    let mut sim = ReservoirSimulator::new(nx, ny, 1, 0.2);
    sim.set_fim_enabled(true);
    sim.set_fim_opm_aligned_nonlinear(opm_aligned);
    sim.set_cell_dimensions(10.0, 10.0, 5.0).unwrap();
    sim.set_fluid_properties(1.0, 0.5).unwrap();
    sim.set_fluid_compressibilities(1e-5, 3e-6).unwrap();
    sim.set_rock_properties(1e-6, 0.0, 1.0, 1.0).unwrap();
    sim.set_fluid_densities(800.0, 1000.0).unwrap();
    sim.set_initial_pressure(200.0);
    sim.set_initial_saturation(0.15);
    sim.set_capillary_params(0.0, 2.0).unwrap();
    sim.set_gravity_enabled(false);
    sim.set_rel_perm_props(0.15, 0.15, 2.0, 2.0, 1.0, 1.0)
        .unwrap();
    sim.set_stability_params(1.0, 2000.0, 5.0);
    sim.set_permeability_per_layer(vec![500.0], vec![500.0], vec![50.0])
        .unwrap();
    sim.set_well_bhp_limits(50.0, 400.0).unwrap();
    if gas {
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
                row(50.0, 20.0, 1.10, 1.0, 0.020, 0.015),
                row(150.0, 80.0, 1.25, 0.7, 0.008, 0.018),
                row(250.0, 140.0, 1.40, 0.5, 0.005, 0.022),
                row(350.0, 200.0, 1.55, 0.4, 0.004, 0.025),
            ],
            sim.pvt.c_o,
        ));
        sim.set_initial_rs(80.0);
        sim.set_three_phase_rel_perm_props(
            0.15, 0.15, 0.05, 0.05, 0.2, 2.0, 2.0, 2.0, 1e-5, 1.0, 0.95,
        )
        .unwrap();
        sim.set_three_phase_mode_enabled(true);
        sim.set_injected_fluid("gas").unwrap();
        sim.set_gas_redissolution_enabled(false);
        sim.set_target_well_rates(500.0, 200.0).unwrap();
        sim.set_rate_controlled_wells(true);
    } else {
        sim.set_well_control_modes("pressure".to_string(), "pressure".to_string());
    }
    sim.add_well(0, 0, 0, 350.0, 0.1, 0.0, true).unwrap();
    sim.add_well(nx - 1, ny - 1, 0, 100.0, 0.1, 0.0, false)
        .unwrap();
    sim
}

/// Advances `reports` steps through the production entry point, or through the tracing one.
fn run(sim: &mut ReservoirSimulator, reports: usize, dt_days: f64, traced: bool) -> String {
    let mut trace = String::new();
    for _ in 0..reports {
        if traced {
            trace.push_str(&sim.step_with_diagnostics(dt_days));
            trace.push('\n');
        } else {
            sim.step(dt_days);
        }
    }
    trace
}

/// Everything a run reports except its timers, as text that keeps every digit.
fn outcome(sim: &ReservoirSimulator) -> String {
    fn drop_timers(value: &mut serde_json::Value) {
        match value {
            serde_json::Value::Object(map) => {
                map.retain(|key, _| !key.ends_with("_ms"));
                map.values_mut().for_each(drop_timers);
            }
            serde_json::Value::Array(items) => items.iter_mut().for_each(drop_timers),
            _ => {}
        }
    }
    let mut stats = serde_json::to_value(sim.fim_step_stats_history()).unwrap();
    drop_timers(&mut stats);
    let bits =
        |values: &[f64]| -> Vec<u64> { values.iter().map(|value| value.to_bits()).collect() };
    format!(
        "t={:x} p={:x?} sw={:x?} so={:x?} sg={:x?} rs={:x?}\nwarning={}\nrates={}\nstats={stats}",
        sim.time_days.to_bits(),
        bits(&sim.pressure),
        bits(&sim.sat_water),
        bits(&sim.sat_oil),
        bits(&sim.sat_gas),
        bits(&sim.rs),
        sim.last_solver_warning,
        serde_json::to_string(&sim.rate_history).unwrap(),
    )
}

#[test]
fn untraced_run_does_no_trace_work() {
    use Kind::*;
    // The kinds each traced run must reach, so its zeros below are not vacuous.
    let opm_kinds = &[
        TraceLine,
        UpwindSnapshot,
        ResidualDetail,
        BasinEscapeProbe,
        ChopCount,
    ][..];
    let legacy_kinds = &[TraceLine, UpwindSnapshot, ResidualDetail, BasinEscapeProbe][..];
    for (fluids, opm_aligned, tight_limits, reports, dt_days, expected) in [
        (Fluids::Water, true, false, 4, 1.0, opm_kinds),
        (Fluids::Water, false, false, 4, 1.0, legacy_kinds),
        (Fluids::Gas, true, false, 4, 1.0, opm_kinds),
        (Fluids::Gas, false, false, 4, 1.0, legacy_kinds),
        // Limits this tight cut the substep below 0.001 d, where the Legacy path traces the
        // hotspot's neighbourhood.
        (
            Fluids::Water,
            false,
            true,
            3,
            2.0,
            &[HotspotNeighbourhood][..],
        ),
    ] {
        let label = format!("{fluids:?}, opm_aligned={opm_aligned}, tight_limits={tight_limits}");
        let work = |traced: bool| {
            let mut sim = corner_pair(fluids, 6, 6, opm_aligned);
            if tight_limits {
                sim.set_stability_params(0.05, 20.0, 5.0);
            }
            diagnostic_work::take();
            run(&mut sim, reports, dt_days, traced);
            diagnostic_work::take()
        };

        assert_eq!(
            work(false),
            [0; KINDS.len()],
            "{label}: step() did work for a trace nobody reads, in {KINDS:?} order"
        );
        let traced = work(true);
        for &kind in expected {
            assert!(
                traced[kind as usize] > 0,
                "{label}: the traced run never reached {kind:?}"
            );
        }
    }
}

#[test]
fn tracing_a_run_does_not_change_its_results() {
    // 14 x 14 is 592 unknowns, above the 512-row direct-solve threshold. Only there does the
    // Legacy bypass that the effective-move floor triggers change which solver runs.
    for (fluids, cells, opm_aligned, reports, dt_days) in [
        (Fluids::Water, 14, true, 1, 0.5),
        (Fluids::Gas, 6, true, 4, 0.25),
        (Fluids::Water, 14, false, 1, 0.5),
        (Fluids::Gas, 6, false, 4, 0.25),
    ] {
        let label = format!("{fluids:?}, {cells} x {cells}, opm_aligned={opm_aligned}");
        let mut plain = corner_pair(fluids, cells, cells, opm_aligned);
        run(&mut plain, reports, dt_days, false);
        let mut traced = corner_pair(fluids, cells, cells, opm_aligned);
        let trace = run(&mut traced, reports, dt_days, true);

        assert!(
            outcome(&plain) == outcome(&traced),
            "{label}: step() and step_with_diagnostics() disagree"
        );
        if fluids == Fluids::Water && !opm_aligned {
            // The effective-move check yields trace text and a solver choice. This run needs the
            // choice, so it fails if the check is skipped along with the text.
            assert!(
                trace.contains("HOTSPOT effective-move floor")
                    && trace.contains("bypassing iterative backend after repeated zero-move"),
                "{label}: the run no longer takes the bypass this case is here for"
            );
        }
    }
}
