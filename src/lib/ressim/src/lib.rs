// File: `wasm/simulator/src/lib.rs`
//
// UNIT SYSTEM: OIL-FIELD UNITS (CONSISTENT THROUGHOUT)
// =====================================================
// Pressure: bar
// Distance: meter (m)
// Time: day (d)
// Volume: cubic meter (m³)
// Permeability: milliDarcy (mD) [1 D = 9.8692e-13 m²]
// Viscosity: centiPoise (cP) [1 cP = 0.001 Pa·s]
// Compressibility: 1/bar
// Saturation: dimensionless [0, 1]
//
// CONVERSION FACTORS USED:
// - Transmissibility / PI use a metric Darcy factor that converts mD·m²/(m·cP) to m³/day/bar
// - All calculations maintain consistency in these base units with no hidden conversions

use serde::{Deserialize, Serialize};
#[cfg(feature = "wasm")]
use wasm_bindgen::prelude::*;

mod ad;
// Public: this is the engine's payload boundary, and a consumer in another crate
// (crates/ressim-py) needs the payload types by name.
pub mod api;
mod capillary;
mod compositional;
mod fim;
mod fluid;
mod frontend;
mod grid;
mod impes;
mod math;
mod mobility;
mod pvt;
mod relperm;
mod reporting;
pub mod schedule;
mod solvers;
mod step;
mod timing;
mod well;
mod well_control;

pub use capillary::{CapillaryPressure, GasOilCapillaryPressure};
pub use relperm::{
    RockFluidProps, RockFluidPropsThreePhase, SgofRow, SwofRow, ThreePhaseScalTables,
};
pub use reporting::{FimStepStats, SweepConfig, TimePointRates, WellRates};
pub use well::Well;

/// Which fluid the injector injects in three-phase mode.
#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize, Debug)]
pub enum InjectedFluid {
    Water,
    Gas,
}

#[cfg_attr(feature = "wasm", wasm_bindgen(start))]
pub fn set_panic_hook() {
    #[cfg(feature = "console_error_panic_hook")]
    console_error_panic_hook::set_once();
}

#[derive(Clone, Copy, Serialize, Deserialize)]
pub struct FluidProperties {
    pub mu_o: f64,
    pub mu_w: f64,
    pub c_o: f64,
    pub c_w: f64,
    pub rho_o: f64,
    pub rho_w: f64,
}

impl FluidProperties {
    fn default_pvt() -> Self {
        Self {
            mu_o: 1.0,
            mu_w: 0.5,
            c_o: 1e-5,
            c_w: 3e-6,
            rho_o: 800.0,
            rho_w: 1000.0,
        }
    }
}

/// Knot count for the FIM path's OPM-style tabulated relative permeability.
///
/// OPM never evaluates an analytic relperm law: it interpolates a piecewise-linear SWOF table, so
/// its Newton system sees no relperm curvature. ResSim samples its own Corey curves at this many
/// knots across `[s_wc, 1 - s_or]` and interpolates linearly, reproducing that treatment without
/// changing the user-facing Corey parameters.
///
/// The convergence gain comes from the piecewise-linear form, not from a coarse table, so the knot
/// count is chosen for accuracy. `257` puts the table within ~4e-6 of the Corey curve the user set,
/// the curve IMPES evaluates. The former `21` (the centre of July's `13..33` plateau) overstated
/// convex `k_ro` by up to ~0.8 % between knots, which read as a 0.5-1.9 % high late oil rate at
/// 90-99 % water cut against OPM Flow on the same model (#55). Re-swept on the current stack
/// (#59, `FIM-RELPERM-002`): the control matrix and long horizons cost the same from 13 to 1025
/// knots (112-118 substeps over five long horizons), so the July plateau no longer constrains it.
/// Re-derive it from a fresh sweep if the linear solver or damping changes.
pub const DEFAULT_FIM_COREY_TABLE_POINTS: usize = 257;

#[cfg_attr(feature = "wasm", wasm_bindgen)]
pub struct ReservoirSimulator {
    nx: usize,
    ny: usize,
    nz: usize,
    dx: f64,
    dy: f64,
    dz: Vec<f64>,
    porosity: Vec<f64>,
    perm_x: Vec<f64>,
    perm_y: Vec<f64>,
    perm_z: Vec<f64>,
    pressure: Vec<f64>,
    sat_water: Vec<f64>,
    sat_oil: Vec<f64>,
    wells: Vec<Well>,
    time_days: f64,
    pvt: FluidProperties,
    scal: RockFluidProps,
    pc: CapillaryPressure,
    gravity_enabled: bool,
    max_sat_change_per_step: f64,
    max_pressure_change_per_step: f64,
    max_well_rate_change_fraction: f64,
    rate_controlled_wells: bool,
    injector_rate_controlled: bool,
    producer_rate_controlled: bool,
    injector_enabled: bool,
    target_injector_rate_m3_day: f64,
    target_injector_surface_rate_m3_day: Option<f64>,
    well_bhp_min: f64,
    well_bhp_max: f64,
    last_solver_warning: String,
    last_fim_trace: String,
    capture_fim_trace: bool,
    /// Late-window trace diagnostic (`.archive/docs/FIM_BUNDLE_N_DESIGN.md` §10): sticky flag set by the
    /// native-only, env-gated `fim::trace_sink` once a substep's trial dt drops below
    /// `FIM_TRACE_DT_BELOW` (or the substep index reaches `FIM_TRACE_SUBSTEP_START`). While
    /// true, every `fim_trace!` line and the per-iteration `WELLTRACE` line stream to the
    /// `FIM_TRACE_FILE` sink. Always false when `FIM_TRACE_FILE` is unset — never set on wasm,
    /// hence the gate: the wasm build has no reader and no writer for it.
    #[cfg(not(target_arch = "wasm32"))]
    fim_trace_window_active: bool,
    /// Bundle N (`.archive/docs/FIM_BUNDLE_N_DESIGN.md`): opt into the OPM-aligned nonlinear layer
    /// (per-cell update chopping instead of global-scalar damping). Dev/diagnostic flag,
    /// default false = legacy behavior bit-identical.
    pub(crate) fim_opm_aligned_nonlinear: bool,
    /// Bundle W (`.archive/docs/FIM_BUNDLE_W_PLAN.md`): opt into the converged per-well inner Newton
    /// solve, replacing `relax_well_state_toward_local_consistency`. Independent of
    /// `fim_opm_aligned_nonlinear` — evaluable under either flavor. Dev/diagnostic flag,
    /// default false = legacy behavior bit-identical.
    pub(crate) fim_nested_well_solve: bool,
    /// Y2d5: use the corrected right-preconditioned flexible-GMRES recurrence while retaining the
    /// existing CPR and nonlinear configuration. Enabled by default; `false` retains the
    /// historical fixed-left recurrence for diagnostic A/B only.
    pub(crate) fim_true_fgmres: bool,
    /// FIM-DIRECT-001: primary LU for small FIM systems; the other LU is the backup.
    pub(crate) fim_direct_backend: crate::fim::linear::FimDirectBackend,
    /// Y2d6d native-only diagnostic routing for the complete Flow linear lifecycle.
    pub(crate) fim_flow_lifecycle: bool,
    /// G4b0 native-only context capture for the narrowly-scoped Flow gas-RESV injector probe.
    /// Default false leaves every existing well/control/assembly path unchanged.
    pub(crate) fim_flow_resv_injector: bool,
    /// `FIM-DIAG-003` D0/D1 (`.archive/docs/FIM_DIAG_003_PLAN.md`): force every Newton iteration's
    /// linear solve through the exact direct backend (`SparseLuDebug`) instead of the default
    /// iterative CPR/GMRES stack, to discriminate H1 (displaced well-cell standoff) from H2
    /// (linear-precision floor). Native diagnostic driver only, set via
    /// `set_fim_force_direct_linear`; no wasm surface. Default false = unchanged behavior.
    pub(crate) fim_force_direct_linear: bool,
    /// Test-only outer-controller fault injection. Each positive count makes the next Newton
    /// attempt use a one-iteration budget, exercising the production retry path without relying
    /// on a fixture remaining naturally difficult as solver behavior evolves.
    #[cfg(test)]
    pub(crate) fim_test_forced_rejections_remaining: usize,
    /// Test-only record of every accepted FIM substep's cell state as written back to the
    /// simulator, `[pressure, S_w, S_o, S_g]`, so a test can check per-cell changes the
    /// field-average history hides (#219). `None`, recording nothing, unless a test sets it to
    /// `Some(Vec::new())`: every test run of FIM would otherwise keep a full-grid copy per substep.
    #[cfg(test)]
    pub(crate) fim_test_accepted_cell_states: Option<Vec<[Vec<f64>; 4]>>,
    /// Test-only record of every accepted substep's per-completion rates, as the reporting pass
    /// sums them into `rate_history` (one entry per `rate_history` row it pushes), so a test can
    /// read a multi-completion well's allocation by layer (#217). `None`, recording nothing,
    /// unless a test sets it to `Some(Vec::new())`.
    #[cfg(test)]
    pub(crate) test_completion_rates: Option<Vec<reporting::CompletionRates>>,
    /// WATER-003 native-only replay of OPM's endpoint-extended saturation-function contract.
    /// At an exact Corey endpoint the property value is unchanged, but its AD derivative is
    /// frozen, matching both OPM's tabulated law and ResSim's scalar derivative API. Default
    /// false preserves the production trajectory while the complete FIM lifecycle is measured.
    pub(crate) fim_opm_endpoint_relperm: bool,
    /// Knot count for the OPM-style tabulated Corey relperm used by the FIM path; 0 selects the
    /// historical analytic evaluation. See [`DEFAULT_FIM_COREY_TABLE_POINTS`].
    pub(crate) fim_corey_table_points: usize,
    /// WATER-005 native-only replay of the corrected water-heavy deck's rounded SWOF table.
    /// This is deliberately diagnostic-only: it replaces the two-phase Corey property values
    /// and AD slopes together for every FIM mobility consumer, while default false preserves the
    /// product's generic Corey contract.
    pub(crate) fim_opm_water_heavy_swof: bool,
    pub(crate) gas_outer_step_trial_carryover:
        Option<crate::fim::timestep::GasOuterStepTrialCarryover>,
    last_fim_step_stats: Option<reporting::FimStepStats>,
    fim_step_stats_history: Vec<reporting::FimStepStats>,
    cumulative_injection_m3: f64,
    cumulative_production_m3: f64,
    pub cumulative_mb_error_m3: f64,
    cumulative_mb_oil_error_m3: f64,
    pub cumulative_mb_gas_error_m3: f64,
    target_producer_rate_m3_day: f64,
    target_producer_surface_rate_m3_day: Option<f64>,
    rock_compressibility: f64,
    depth_reference_m: f64,
    b_o: f64,
    b_w: f64,
    /// Pressure at which `b_w` is defined. `set_initial_pressure()` establishes the current
    /// PVTW reference because the public ResSim input model has one uniform initial pressure and
    /// no separate PVTW-reference field.
    water_pvt_reference_pressure_bar: f64,
    /// Pressure at which the no-table oil FVF equals `b_o` (#36). Set with the water and rock
    /// references by `set_initial_pressure`, so all three expansion factors mean the same thing.
    pub(crate) oil_pvt_reference_pressure_bar: f64,
    /// Pressure at which the no-table gas FVF equals 1 (#42). Set with the oil, water and rock
    /// references by `set_initial_pressure`.
    pub(crate) gas_pvt_reference_pressure_bar: f64,
    /// Pressure at which the porosity array — and therefore `pore_volume_m3()` —
    /// is defined. This is Eclipse `ROCK` item 1, and pore volume is
    /// `pv_ref * exp(c_f * (p - this))`.
    ///
    /// It must be a *fixed* reference, not the previous timestep's pressure.
    /// Referencing it per step lets the same compaction energy be released
    /// repeatedly, each time converted to surface volume at that step's B_g
    /// rather than at abandonment, which over-delivers gas by roughly the ratio
    /// of those two B_g values. Set by `set_initial_pressure()` for the same
    /// reason the water reference is: one uniform initial pressure is the whole
    /// public input model.
    pub(crate) rock_reference_pressure_bar: f64,
    /// True once `set_rock_reference_pressure` has stated the rock reference (Eclipse `ROCK`
    /// item 1); `set_initial_pressure` then leaves it alone instead of setting it to the initial
    /// pressure (#57).
    pub(crate) rock_reference_pressure_explicit: bool,
    rate_history: Vec<TimePointRates>,
    pub(crate) sat_gas: Vec<f64>,
    pub(crate) scal_3p: Option<RockFluidPropsThreePhase>,
    pub(crate) pc_og: Option<GasOilCapillaryPressure>,
    pub(crate) three_phase_mode: bool,
    pub(crate) injected_fluid: InjectedFluid,
    pub(crate) mu_g: f64,
    pub(crate) c_g: f64,
    pub(crate) rho_g: f64,
    pub(crate) pvt_table: Option<pvt::PvtTable>,
    pub(crate) rs: Vec<f64>,
    pub(crate) gas_redissolution_enabled: bool,
    pub(crate) fim_enabled: bool,
    pub(crate) sweep_config: Option<SweepConfig>,
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::well_control::WellControlDecision;
    pub(crate) mod bench_record;
    mod buckley;
    mod geometry_api;
    mod layered_kvkh_audit;
    mod opm_small_direct;
    pub(crate) mod physics;
    mod pvt_properties;
    mod runtime_api;
    mod spe1_acceptance;
    mod three_phase;
    mod three_phase_acceptance;
    mod well_controls;

    #[test]
    fn simulator_defaults_to_flexible_gmres_for_input_dependent_cpr() {
        let sim = ReservoirSimulator::new(1, 1, 1, 0.2);
        assert!(sim.fim_true_fgmres);
    }

    fn err_contains(result: Result<(), String>, expected: &str) {
        match result {
            Ok(()) => panic!("Expected error containing '{}', got Ok(())", expected),
            Err(message) => assert!(
                message.contains(expected),
                "Expected error containing '{}', got '{}'",
                expected,
                message
            ),
        }
    }

    fn total_water_volume(sim: &ReservoirSimulator) -> f64 {
        (0..sim.nx * sim.ny * sim.nz)
            .map(|i| sim.sat_water[i] * sim.pore_volume_m3(i))
            .sum()
    }

    struct RateControlBenchmarkMetrics {
        total_production_oil: f64,
        total_injection: f64,
        producer_bhp_limited_fraction: f64,
        injector_bhp_limited_fraction: f64,
        avg_reservoir_pressure: f64,
    }

    fn run_rate_control_reporting_benchmark(fim_enabled: bool) -> RateControlBenchmarkMetrics {
        let mut sim = ReservoirSimulator::new(2, 1, 1, 0.2);
        sim.set_fim_enabled(fim_enabled);
        sim.set_well_control_modes("pressure".to_string(), "rate".to_string());
        sim.set_target_well_surface_rates(0.0, 50.0).unwrap();
        sim.set_well_bhp_limits(50.0, 500.0).unwrap();
        sim.add_well(0, 0, 0, 500.0, 0.1, 0.0, true).unwrap();
        sim.add_well(1, 0, 0, 100.0, 0.1, 0.0, false).unwrap();

        sim.step(0.25);

        let point = sim.rate_history.last().unwrap();
        RateControlBenchmarkMetrics {
            total_production_oil: point.total_production_oil,
            total_injection: point.total_injection,
            producer_bhp_limited_fraction: point.producer_bhp_limited_fraction,
            injector_bhp_limited_fraction: point.injector_bhp_limited_fraction,
            avg_reservoir_pressure: point.avg_reservoir_pressure,
        }
    }

    pub(crate) fn make_spe1_like_grid_sim(
        nx: usize,
        ny: usize,
        producer_i: usize,
        producer_j: usize,
        layer_perms_z: Vec<f64>,
        max_sat_change_per_step: f64,
        max_pressure_change_per_step: f64,
        max_well_rate_change_fraction: f64,
    ) -> ReservoirSimulator {
        use crate::pvt::{PvtRow, PvtTable};
        use crate::relperm::{SgofRow, SwofRow, ThreePhaseScalTables};

        let mut sim = ReservoirSimulator::new(nx, ny, 3, 0.3);
        let cell_dx = 3048.0 / nx as f64;
        let cell_dy = 3048.0 / ny as f64;
        sim.set_cell_dimensions_per_layer(cell_dx, cell_dy, vec![6.096, 9.144, 15.24])
            .unwrap();
        // SPE1 oil/water viscosities in cP. `mu_w = 0.318` is a measured fluid
        // property that happens to sit near 1/pi; it is not an approximation of it.
        #[allow(clippy::approx_constant)]
        const MU_W_CP: f64 = 0.318;
        sim.set_fluid_properties(0.51, MU_W_CP).unwrap();
        sim.set_fluid_compressibilities(2.06e-4, 4.67e-5).unwrap();
        sim.pvt_table = Some(PvtTable::new(
            vec![
                PvtRow {
                    p_bar: 1.01,
                    rs_m3m3: 0.18,
                    bo_m3m3: 1.062,
                    mu_o_cp: 1.040,
                    bg_m3m3: 0.9361,
                    mu_g_cp: 0.0080,
                },
                PvtRow {
                    p_bar: 18.25,
                    rs_m3m3: 16.12,
                    bo_m3m3: 1.150,
                    mu_o_cp: 0.975,
                    bg_m3m3: 0.0679,
                    mu_g_cp: 0.0096,
                },
                PvtRow {
                    p_bar: 35.49,
                    rs_m3m3: 32.06,
                    bo_m3m3: 1.207,
                    mu_o_cp: 0.910,
                    bg_m3m3: 0.0352,
                    mu_g_cp: 0.0112,
                },
                PvtRow {
                    p_bar: 69.96,
                    rs_m3m3: 66.08,
                    bo_m3m3: 1.295,
                    mu_o_cp: 0.830,
                    bg_m3m3: 0.0179,
                    mu_g_cp: 0.0140,
                },
                PvtRow {
                    p_bar: 138.91,
                    rs_m3m3: 113.29,
                    bo_m3m3: 1.435,
                    mu_o_cp: 0.695,
                    bg_m3m3: 0.00906,
                    mu_g_cp: 0.0189,
                },
                PvtRow {
                    p_bar: 173.38,
                    rs_m3m3: 138.03,
                    bo_m3m3: 1.500,
                    mu_o_cp: 0.641,
                    bg_m3m3: 0.00727,
                    mu_g_cp: 0.0208,
                },
                PvtRow {
                    p_bar: 207.85,
                    rs_m3m3: 165.64,
                    bo_m3m3: 1.565,
                    mu_o_cp: 0.594,
                    bg_m3m3: 0.00607,
                    mu_g_cp: 0.0228,
                },
                PvtRow {
                    p_bar: 276.79,
                    rs_m3m3: 226.20,
                    bo_m3m3: 1.695,
                    mu_o_cp: 0.510,
                    bg_m3m3: 0.00455,
                    mu_g_cp: 0.0268,
                },
                // SPE1CASE1's undersaturated branch at 9014.7 psia, right after its saturated row
                // (PVTO order: `build_oil_branches` joins consecutive rows of one Rs). The app's
                // `spe1_gas_injection` table carried both branches and this setup did not (#57):
                // oil viscosity rises to 0.740 / 0.631 cP instead of following c_o. This row's gas
                // columns repeat its saturated row's, as the app table's do, which marks them as
                // padding rather than gas data.
                PvtRow {
                    p_bar: 621.54,
                    rs_m3m3: 226.20,
                    bo_m3m3: 1.579,
                    mu_o_cp: 0.740,
                    bg_m3m3: 0.00455,
                    mu_g_cp: 0.0268,
                },
                PvtRow {
                    p_bar: 345.73,
                    rs_m3m3: 288.17,
                    bo_m3m3: 1.827,
                    mu_o_cp: 0.449,
                    bg_m3m3: 0.00364,
                    mu_g_cp: 0.0309,
                },
                // The top branch's row also carries SPE1CASE1's PVDG row at 9014.7 psia: Bg
                // 0.386 rb/Mscf = 0.002167 rm3/sm3, 0.047 cP. The gas curve takes it as a node
                // (its values are not a copy of the saturated row's), so gas is interpolated to
                // 621 bar instead of extrapolated from 345.73 bar (#57).
                PvtRow {
                    p_bar: 621.54,
                    rs_m3m3: 288.17,
                    bo_m3m3: 1.737,
                    mu_o_cp: 0.631,
                    bg_m3m3: 0.002167,
                    mu_g_cp: 0.0470,
                },
            ],
            sim.pvt.c_o,
        ));
        sim.set_initial_rs(226.197);
        // Top of the reservoir at 8325 ft = 2537.46 m. It was 2560 m, the 8400 ft datum, which
        // put every layer 22.5 m too deep once depth mattered (#57).
        sim.set_rock_properties(4.35e-5, 2537.46, 1.695, 1.038)
            .unwrap();
        // SPE1's porosity is quoted at 14.7 psia (Odeh, Table 1), not at the initial pressure.
        sim.set_rock_reference_pressure(1.01353).unwrap();
        sim.set_fluid_densities(860.0, 1033.0).unwrap();
        sim.set_initial_pressure(331.0);
        sim.set_initial_saturation(0.12);
        sim.set_capillary_params(0.0, 2.0).unwrap();
        sim.set_gravity_enabled(true);
        sim.set_three_phase_rel_perm_props(
            0.12, 0.12, 0.04, 0.04, 0.18, 2.0, 2.5, 1.5, 1e-5, 1.0, 0.984,
        )
        .unwrap();
        sim.scal_3p.as_mut().unwrap().tables = Some(ThreePhaseScalTables {
            swof: vec![
                SwofRow {
                    sw: 0.12,
                    krw: 0.0,
                    krow: 1.0,
                    pcow: Some(0.0),
                },
                SwofRow {
                    sw: 0.18,
                    krw: 4.64876033057851e-8,
                    krow: 1.0,
                    pcow: Some(0.0),
                },
                SwofRow {
                    sw: 0.24,
                    krw: 1.86e-7,
                    krow: 0.997,
                    pcow: Some(0.0),
                },
                SwofRow {
                    sw: 0.3,
                    krw: 4.18388429752066e-7,
                    krow: 0.98,
                    pcow: Some(0.0),
                },
                SwofRow {
                    sw: 0.36,
                    krw: 7.43801652892562e-7,
                    krow: 0.7,
                    pcow: Some(0.0),
                },
                SwofRow {
                    sw: 0.42,
                    krw: 1.16219008264463e-6,
                    krow: 0.35,
                    pcow: Some(0.0),
                },
                SwofRow {
                    sw: 0.48,
                    krw: 1.67355371900826e-6,
                    krow: 0.2,
                    pcow: Some(0.0),
                },
                SwofRow {
                    sw: 0.54,
                    krw: 2.27789256198347e-6,
                    krow: 0.09,
                    pcow: Some(0.0),
                },
                SwofRow {
                    sw: 0.6,
                    krw: 2.97520661157025e-6,
                    krow: 0.021,
                    pcow: Some(0.0),
                },
                SwofRow {
                    sw: 0.66,
                    krw: 3.7654958677686e-6,
                    krow: 0.01,
                    pcow: Some(0.0),
                },
                SwofRow {
                    sw: 0.72,
                    krw: 4.64876033057851e-6,
                    krow: 0.001,
                    pcow: Some(0.0),
                },
                SwofRow {
                    sw: 0.78,
                    krw: 5.625e-6,
                    krow: 0.0001,
                    pcow: Some(0.0),
                },
                SwofRow {
                    sw: 0.84,
                    krw: 6.69421487603306e-6,
                    krow: 0.0,
                    pcow: Some(0.0),
                },
                SwofRow {
                    sw: 0.91,
                    krw: 8.05914256198347e-6,
                    krow: 0.0,
                    pcow: Some(0.0),
                },
                SwofRow {
                    sw: 1.0,
                    krw: 1e-5,
                    krow: 0.0,
                    pcow: Some(0.0),
                },
            ],
            sgof: vec![
                SgofRow {
                    sg: 0.0,
                    krg: 0.0,
                    krog: 1.0,
                    pcog: Some(0.0),
                },
                SgofRow {
                    sg: 0.001,
                    krg: 0.0,
                    krog: 1.0,
                    pcog: Some(0.0),
                },
                SgofRow {
                    sg: 0.02,
                    krg: 0.0,
                    krog: 0.997,
                    pcog: Some(0.0),
                },
                SgofRow {
                    sg: 0.05,
                    krg: 0.005,
                    krog: 0.98,
                    pcog: Some(0.0),
                },
                SgofRow {
                    sg: 0.12,
                    krg: 0.025,
                    krog: 0.7,
                    pcog: Some(0.0),
                },
                SgofRow {
                    sg: 0.2,
                    krg: 0.075,
                    krog: 0.35,
                    pcog: Some(0.0),
                },
                SgofRow {
                    sg: 0.25,
                    krg: 0.125,
                    krog: 0.2,
                    pcog: Some(0.0),
                },
                SgofRow {
                    sg: 0.3,
                    krg: 0.19,
                    krog: 0.09,
                    pcog: Some(0.0),
                },
                SgofRow {
                    sg: 0.4,
                    krg: 0.41,
                    krog: 0.021,
                    pcog: Some(0.0),
                },
                SgofRow {
                    sg: 0.45,
                    krg: 0.6,
                    krog: 0.01,
                    pcog: Some(0.0),
                },
                SgofRow {
                    sg: 0.5,
                    krg: 0.72,
                    krog: 0.001,
                    pcog: Some(0.0),
                },
                SgofRow {
                    sg: 0.6,
                    krg: 0.87,
                    krog: 0.0001,
                    pcog: Some(0.0),
                },
                SgofRow {
                    sg: 0.7,
                    krg: 0.94,
                    krog: 0.0,
                    pcog: Some(0.0),
                },
                SgofRow {
                    sg: 0.85,
                    krg: 0.98,
                    krog: 0.0,
                    pcog: Some(0.0),
                },
                SgofRow {
                    sg: 0.88,
                    krg: 0.984,
                    krog: 0.0,
                    pcog: Some(0.0),
                },
            ],
        });
        sim.set_gas_fluid_properties(0.027, 1e-4, 0.854).unwrap();
        sim.set_three_phase_mode_enabled(true);
        sim.set_injected_fluid("gas").unwrap();
        sim.set_gas_redissolution_enabled(false);
        sim.set_stability_params(
            max_sat_change_per_step,
            max_pressure_change_per_step,
            max_well_rate_change_fraction,
        );
        sim.set_well_control_modes("rate".to_string(), "rate".to_string());
        sim.set_target_well_rates(12_000.0, 5_400.0).unwrap();
        sim.set_target_well_surface_rates(2_831_680.0, 3_179.74)
            .unwrap();
        sim.set_well_bhp_limits(69.0, 621.0).unwrap();
        sim.set_permeability_per_layer(
            vec![500.0, 50.0, 200.0],
            vec![500.0, 50.0, 200.0],
            layer_perms_z,
        )
        .unwrap();
        sim.add_well(producer_i, producer_j, 2, 69.0, 0.0762, 0.0, false)
            .unwrap();
        sim.add_well(0, 0, 0, 621.0, 0.0762, 0.0, true).unwrap();
        // SPE1CASE1's EQUIL: 4800 psia at the 8400 ft datum, oil throughout (both contacts lie
        // outside the grid), after every input the oil density depends on (#57).
        sim.set_initial_pressure_hydrostatic(2560.32, 331.0)
            .unwrap();
        sim
    }

    fn make_spe1_like_sim(
        layer_perms_z: Vec<f64>,
        max_sat_change_per_step: f64,
        max_pressure_change_per_step: f64,
        max_well_rate_change_fraction: f64,
    ) -> ReservoirSimulator {
        make_spe1_like_grid_sim(
            10,
            10,
            9,
            9,
            layer_perms_z,
            max_sat_change_per_step,
            max_pressure_change_per_step,
            max_well_rate_change_fraction,
        )
    }

    pub(crate) fn make_spe1_like_base_sim() -> ReservoirSimulator {
        make_spe1_like_sim(vec![500.0, 50.0, 200.0], 0.05, 50.0, 0.5)
    }
}
