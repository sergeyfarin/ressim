use std::collections::HashSet;

use serde::{Deserialize, Serialize};

use crate::fim::state::FimState;
use crate::fim::wells::{
    build_well_topology, current_reservoir_connection_rate, perforation_component_rates_sc_day,
    physical_well_control, producer_control_state,
};
use crate::well_control::{ProducerControlState, ResolvedWellControl};
use crate::{InjectedFluid, ReservoirSimulator};

/// Divide-by-zero guard for producing GOR [Sm³/day of surface oil].
///
/// This is deliberately a denormal-scale epsilon rather than a rate the user would
/// recognise. It used to be 10 Sm³/day, which silently reported `producing_gor = 0` for any
/// well below that rate — fine for a 3180 Sm³/day SPE1 producer, but wrong for a depleting
/// solution-gas-drive well, whose GOR is *most* interesting exactly when the oil rate has
/// decayed into single digits. A reported 0 now means "no surface oil production", not "no
/// gas": with no oil in the denominator the ratio is genuinely undefined.
const MIN_GOR_OIL_RATE_SC_DAY: f64 = 1e-9;

/// Configuration for sweep efficiency diagnostics computed per time step.
#[derive(Clone, Serialize, Deserialize)]
pub struct SweepConfig {
    /// Which sweep components are physically meaningful: "areal", "vertical", or "both".
    pub geometry: String,
    /// Water saturation threshold above which a cell is considered swept.
    pub swept_threshold: f64,
    /// Initial oil saturation (used for mobile oil recovered in "both" mode).
    pub initial_oil_saturation: f64,
    /// Residual oil saturation S_or.
    pub residual_oil_saturation: f64,
}

/// Per-step sweep efficiency metrics appended to each `TimePointRates` entry.
#[derive(Clone, Serialize, Deserialize)]
pub struct SweepMetrics {
    /// Areal sweep efficiency (None for "both" geometry).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub e_a: Option<f64>,
    /// Vertical sweep efficiency (None for "both" geometry).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub e_v: Option<f64>,
    /// Volumetric sweep efficiency.
    pub e_vol: f64,
    /// Fraction of initial mobile oil recovered (Some only for "both" geometry).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub mobile_oil_recovered: Option<f64>,
}

fn compute_sweep_metrics(sim: &ReservoirSimulator, config: &SweepConfig) -> SweepMetrics {
    let nx = sim.nx;
    let ny = sim.ny;
    let nz = sim.nz;
    let threshold = config.swept_threshold;

    let mut swept_cells = 0.0_f64;
    let mut swept_columns = 0.0_f64;

    for j in 0..ny {
        for i in 0..nx {
            let mut column_weight = 0.0_f64;
            for k in 0..nz {
                let sw = sim.sat_water[k * nx * ny + j * nx + i];
                let weight = if sw > threshold { 1.0 } else { 0.0 };
                swept_cells += weight;
                column_weight = column_weight.max(weight);
            }
            swept_columns += column_weight;
        }
    }

    let total = (nx * ny * nz) as f64;
    let e_vol = if total > 0.0 {
        swept_cells / total
    } else {
        0.0
    };
    let e_a_raw = if (nx * ny) > 0 {
        swept_columns / (nx * ny) as f64
    } else {
        0.0
    };

    match config.geometry.as_str() {
        "areal" => SweepMetrics {
            e_a: Some(e_a_raw),
            e_v: Some(1.0),
            e_vol,
            mobile_oil_recovered: None,
        },
        "vertical" => SweepMetrics {
            e_a: Some(1.0),
            e_v: Some(e_vol),
            e_vol,
            mobile_oil_recovered: None,
        },
        _ => {
            // "both" or unknown: eA/eV are null, compute mobile oil recovered
            let initial_mobile_per_cell =
                (config.initial_oil_saturation - config.residual_oil_saturation).max(0.0);
            let initial_mobile = total * initial_mobile_per_cell;
            let mobile_oil_recovered = if initial_mobile > 1e-12 {
                let remaining: f64 = sim
                    .sat_oil
                    .iter()
                    .take(nx * ny * nz)
                    .map(|&so| (so - config.residual_oil_saturation).max(0.0))
                    .sum();
                (1.0 - remaining / initial_mobile).clamp(0.0, 1.0)
            } else {
                0.0
            };
            SweepMetrics {
                e_a: None,
                e_v: None,
                e_vol,
                mobile_oil_recovered: Some(mobile_oil_recovered),
            }
        }
    }
}

fn effective_injected_fluid(sim: &ReservoirSimulator) -> InjectedFluid {
    if sim.three_phase_mode {
        sim.injected_fluid
    } else {
        InjectedFluid::Water
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct WellRates {
    pub oil_rate: f64,
    pub water_rate: f64,
    pub total_liquid_rate: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FimAcceptedRungStats {
    pub substep: u32,
    pub dt_days: f64,
    pub newton_iterations: usize,
    /// Newton updates in OPM Flow's convention (`NewtIt`): the converging linearization adds 0.
    #[serde(default)]
    pub newton_updates: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linear_backend: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linear_iterations: Option<usize>,
    /// Total reservoir linear solve calls in this accepted Newton attempt.
    #[serde(default)]
    pub linear_solve_count: usize,
    /// Total Krylov iterations across those solve calls.
    #[serde(default)]
    pub linear_iteration_count: usize,
    /// Candidate Newton corrections committed during the attempt.
    #[serde(default)]
    pub applied_update_count: usize,
    /// Linear solves of this attempt [ms], preconditioner builds included.
    pub linear_solve_ms: f64,
    /// The part of `linear_solve_ms` spent building preconditioners [ms].
    pub linear_preconditioner_ms: f64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FimRetryRungStats {
    pub substep: u32,
    pub dt_days: f64,
    pub newton_iterations: usize,
    /// Newton updates in OPM Flow's convention (`NewtIt`): the converging linearization adds 0.
    #[serde(default)]
    pub newton_updates: usize,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linear_backend: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linear_iterations: Option<usize>,
    /// Total reservoir linear solve calls in this rejected Newton attempt.
    #[serde(default)]
    pub linear_solve_count: usize,
    /// Total Krylov iterations across those solve calls.
    #[serde(default)]
    pub linear_iteration_count: usize,
    /// Candidate Newton corrections committed during the attempt.
    #[serde(default)]
    pub applied_update_count: usize,
    /// Linear solves of this attempt [ms], preconditioner builds included.
    pub linear_solve_ms: f64,
    /// The part of `linear_solve_ms` spent building preconditioners [ms].
    pub linear_preconditioner_ms: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_class: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dominant_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub dominant_row: Option<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct FimStepStats {
    pub time_days: f64,
    pub target_dt_days: f64,
    pub advanced_dt_days: f64,
    pub accepted_substeps: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub real_accepted_substeps: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replayed_cooldown_accepts: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub replayed_hotspot_plateau_accepts: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted_rungs: Option<Vec<FimAcceptedRungStats>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_rungs: Option<Vec<FimRetryRungStats>>,
    pub linear_bad_retries: usize,
    pub nonlinear_bad_retries: usize,
    pub mixed_retries: usize,
    /// Converged trials rejected because a change exceeded one of the user's Timestep &
    /// Stability limits (#219); each is also a `retry_rungs` entry of class `step-limit`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub step_limit_retries: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub min_accepted_dt_days: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub max_accepted_dt_days: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_accepted_dt_days: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_growth_factor: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub growth_limiter: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub hotspot_repeat_suppressed_newton_iters_growth_count: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_retry_class: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_retry_dominant_family: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_retry_dominant_row: Option<usize>,
    /// Wall time of all Newton attempts in the step [ms], accepted and retried. `assembly_ms`,
    /// `linear_solve_ms` and `state_update_ms` are disjoint parts of it; the small remainder is
    /// convergence checks, damping and tracing (#267). The browser clock counts whole milliseconds,
    /// so there a phase is accurate only as a sum over many steps.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub solver_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub accepted_solver_ms: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub retry_solver_ms: Option<f64>,
    /// Residual and Jacobian assembly [ms], with the cell properties evaluated inside it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub assembly_ms: Option<f64>,
    /// Cell property evaluation on its own [ms]; `None` when the assembler does not time it apart
    /// from `assembly_ms`, which is always the case for the AD assembler.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub property_eval_ms: Option<f64>,
    /// Linear solves [ms], from the assembled system to the full update: well elimination and
    /// recovery, preconditioner build and iterations, or the direct factorisation.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linear_solve_ms: Option<f64>,
    /// The part of `linear_solve_ms` spent building preconditioners [ms]; do not add the two. Zero
    /// when every solve was direct.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub linear_preconditioner_ms: Option<f64>,
    /// Applying Newton updates to the state [ms].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub state_update_ms: Option<f64>,
}

/// One accepted substep's rates per completion, test-only (#217): entry `i` is `wells[i]`, as
/// `[surface water, surface oil, surface gas, reservoir volume]` per day, production positive and
/// injection negative. Surface gas includes dissolved gas. These are the values the reporting pass sums into the substep's `rate_history` row,
/// before that row's clamps, so a test can check that the completions add up to the well.
#[cfg(test)]
#[derive(Clone, Debug)]
pub(crate) struct CompletionRates {
    /// End time of the substep [days].
    pub(crate) time: f64,
    pub(crate) dt_days: f64,
    pub(crate) rates: Vec<[f64; 4]>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct TimePointRates {
    pub time: f64,
    pub total_production_oil: f64,
    pub total_production_liquid: f64,
    pub total_production_liquid_reservoir: f64,
    pub total_injection: f64,
    /// Injection at the injector cells' own reservoir conditions [m³/day]: what the reservoir
    /// takes in at the well. The water material balance is kept on this basis.
    pub total_injection_reservoir: f64,
    /// Injection converted to reservoir volume at the PV-weighted average reservoir pressure
    /// [m³/day] — Eclipse's and OPM Flow's RESV convention (FVIR), and what pore volumes injected
    /// is built from (#43). For gas it differs from `total_injection_reservoir` by Bg between the
    /// injector cell and the average, ~1 % in `gas_injection`. Absent from histories recorded
    /// before it existed, which then carry no PVI rather than a wrong one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total_injection_resv: Option<f64>,
    /// Material balance error [m³]: cumulative (injection - production) vs actual in-place change
    pub material_balance_error_m3: f64,
    /// Oil reporting/material-balance diagnostic [Sm³]: cumulative reported oil production vs
    /// actual stock-tank oil inventory depletion.
    /// Current runtime scenarios do not inject oil, so this is the first-class direct diagnostic
    /// for whether reported oil production is tracking inventory change. Serialized with a default
    /// to preserve hydration of older histories.
    #[serde(default)]
    pub material_balance_error_oil_m3: f64,
    /// Average reservoir pressure [bar]
    pub avg_reservoir_pressure: f64,
    /// Average water saturation
    pub avg_water_saturation: f64,
    /// Total gas produced [m³/day] (non-zero only in three-phase mode)
    #[serde(default)]
    pub total_production_gas: f64,
    /// Average gas saturation (non-zero only in three-phase mode)
    #[serde(default)]
    pub avg_gas_saturation: f64,
    /// Gas material balance error [Sm³]: cumulative (surface gas injection − surface gas production)
    /// vs actual in-place total-gas inventory change expressed at standard conditions.
    /// Includes both free gas and dissolved gas. Non-zero only in three-phase mode.
    #[serde(default)]
    pub material_balance_error_gas_m3: f64,
    /// Producing gas-oil ratio [Sm³/Sm³]: total surface gas / surface oil at producers.
    /// Includes both free gas and dissolved gas (Rs) liberated at surface.
    /// Non-zero only in three-phase mode with PVT table.
    #[serde(default)]
    pub producing_gor: f64,
    /// Fraction of rate-controlled producer physical wells currently clamped by BHP limits.
    #[serde(default)]
    pub producer_bhp_limited_fraction: f64,
    /// Fraction of rate-controlled injector physical wells currently clamped by BHP limits.
    #[serde(default)]
    pub injector_bhp_limited_fraction: f64,
    /// Sweep efficiency diagnostics (present when sweep config is set).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sweep: Option<SweepMetrics>,
}

impl ReservoirSimulator {
    /// Surface injection rates converted at `p_avg_bar`, the RESV convention. The injected fluid
    /// is one phase, so exactly one of the two rates is non-zero.
    fn injection_resv_m3_day(&self, water_sc_day: f64, gas_sc_day: f64, p_avg_bar: f64) -> f64 {
        let water = if water_sc_day > 0.0 {
            water_sc_day / self.water_inverse_fvf(p_avg_bar)
        } else {
            0.0
        };
        let gas = if gas_sc_day > 0.0 {
            gas_sc_day * self.get_b_g(p_avg_bar)
        } else {
            0.0
        };
        water + gas
    }

    pub(crate) fn store_fim_step_stats(&mut self, stats: FimStepStats) {
        self.last_fim_step_stats = Some(stats.clone());
        self.fim_step_stats_history.push(stats);
    }

    #[cfg(test)]
    pub(crate) fn last_fim_step_stats_ref(&self) -> Option<&FimStepStats> {
        self.last_fim_step_stats.as_ref()
    }

    pub(crate) fn average_reservoir_pressure_pv_weighted(&self) -> f64 {
        let mut weighted_pressure_sum = 0.0;
        let mut pore_volume_sum = 0.0;

        for id in 0..self.nx * self.ny * self.nz {
            let pore_volume = self.pore_volume_m3(id);
            if pore_volume <= 0.0 || !pore_volume.is_finite() {
                continue;
            }
            weighted_pressure_sum += self.pressure[id] * pore_volume;
            pore_volume_sum += pore_volume;
        }

        if pore_volume_sum > 0.0 {
            weighted_pressure_sum / pore_volume_sum
        } else {
            0.0
        }
    }

    /// Producer phase split as the transport step used it, captured before saturations are
    /// updated.
    ///
    /// `calculate_fluxes` evaluates the produced phase fractions (and the FVFs / Rs that convert
    /// them to surface volumes) at the *beginning-of-substep* saturations, then transports that
    /// much fluid. Recomputing them in the report from the end-of-substep state reports a
    /// different substep's production: at a water-flooded producer the cell saturation
    /// alternates between substeps (explicit fw at a sink), so the reported oil rate came out
    /// half a cycle out of phase with the oil actually removed — visible as chatter on the oil
    /// rate and as drift in `material_balance_error_oil_m3`.
    pub(crate) fn producer_transport_phase_splits(
        &self,
        well_controls: &[Option<ResolvedWellControl>],
    ) -> Vec<Option<(ProducerControlState, f64)>> {
        self.wells
            .iter()
            .enumerate()
            .map(|(w_idx, w)| {
                if w.injector {
                    return None;
                }
                let control = well_controls.get(w_idx).and_then(|control| *control)?;
                let state =
                    self.producer_control_state_from_resolved_control(w, control, &self.pressure);
                let frac_water = self.frac_flow_water(self.idx(w.i, w.j, w.k));
                Some((state, frac_water))
            })
            .collect()
    }

    pub(crate) fn record_step_report(
        &mut self,
        well_controls: &[Option<ResolvedWellControl>],
        phase_splits: &[Option<(ProducerControlState, f64)>],
        dt_days: f64,
        actual_change_m3: f64,
        actual_oil_removed_sc: f64,
        actual_change_gas_sc: f64,
    ) {
        // The controls used to assemble and transport the IMPES substep were
        // resolved from its beginning pressure and remain the authority for
        // rate/material-balance reporting below. Flowing BHP is a diagnostic
        // plotted at the accepted end-of-step timestamp, however, so resolve
        // only that value again from the accepted pressure. Publishing the
        // assembly-time value creates a one-report-step lag in well tests.
        let flowing: Vec<Option<f64>> = self
            .wells
            .iter()
            .map(|well| self.resolve_well_control_for_pressures(well, &self.pressure))
            .map(|control| control.and_then(|resolved| resolved.flowing_bhp))
            .map(|bhp| bhp.filter(|value| value.is_finite()))
            .collect();
        for (well, bhp) in self.wells.iter_mut().zip(flowing) {
            well.flowing_bhp = bhp;
        }

        let n_cells = self.nx * self.ny * self.nz;
        let mut total_prod_oil = 0.0;
        let mut total_prod_liquid = 0.0;
        let mut total_prod_liquid_reservoir = 0.0;
        let mut total_injection = 0.0;
        let mut total_injection_reservoir = 0.0;
        let mut total_water_injection_reservoir = 0.0;
        let mut total_prod_water_reservoir = 0.0;
        let mut total_water_injection_sc = 0.0;
        let mut total_prod_water_sc = 0.0;
        let mut total_prod_gas = 0.0;
        let mut total_prod_dissolved_gas = 0.0;
        let mut total_gas_injection_sc = 0.0;
        let mut producer_rate_controlled_wells = 0usize;
        let mut injector_rate_controlled_wells = 0usize;
        let mut producer_bhp_limited_wells = 0usize;
        let mut injector_bhp_limited_wells = 0usize;
        let mut counted_control_groups = HashSet::new();
        #[cfg(test)]
        let mut completion_rates = vec![[0.0; 4]; self.wells.len()];

        for (w_idx, w) in self.wells.iter().enumerate() {
            let id = self.idx(w.i, w.j, w.k);
            if let Some(control) = well_controls.get(w_idx).and_then(|control| *control) {
                let control_config = self.well_control_config(w);
                let group_key = self.well_control_group_key(w);
                if control_config.rate_controlled && counted_control_groups.insert(group_key) {
                    if w.injector {
                        injector_rate_controlled_wells += 1;
                        if control.bhp_limited {
                            injector_bhp_limited_wells += 1;
                        }
                    } else {
                        producer_rate_controlled_wells += 1;
                        if control.bhp_limited {
                            producer_bhp_limited_wells += 1;
                        }
                    }
                }

                let q_m3_day =
                    match self.well_transport_rate_from_control(w, control, self.pressure[id]) {
                        Some(q_m3_day) if q_m3_day.is_finite() => q_m3_day,
                        _ => continue,
                    };

                if w.injector {
                    total_injection_reservoir += -q_m3_day;
                    if self.three_phase_mode {
                        match self.injected_fluid {
                            InjectedFluid::Water => {
                                let water_sc =
                                    -q_m3_day * self.water_inverse_fvf(self.pressure[id]);
                                total_injection += water_sc;
                                total_water_injection_sc += water_sc;
                                total_water_injection_reservoir += -q_m3_day;
                                #[cfg(test)]
                                {
                                    completion_rates[w_idx] = [-water_sc, 0.0, 0.0, q_m3_day];
                                }
                            }
                            InjectedFluid::Gas => {
                                let bg = self.get_b_g(self.pressure[id]).max(1e-9);
                                total_injection += -q_m3_day / bg;
                                total_gas_injection_sc += -q_m3_day / bg;
                                #[cfg(test)]
                                {
                                    completion_rates[w_idx] = [0.0, 0.0, q_m3_day / bg, q_m3_day];
                                }
                            }
                        }
                    } else {
                        let water_sc = -q_m3_day * self.water_inverse_fvf(self.pressure[id]);
                        total_injection += water_sc;
                        total_water_injection_sc += water_sc;
                        total_water_injection_reservoir += -q_m3_day;
                        #[cfg(test)]
                        {
                            completion_rates[w_idx] = [-water_sc, 0.0, 0.0, q_m3_day];
                        }
                    }
                } else {
                    total_prod_liquid_reservoir += q_m3_day;
                    // Beginning-of-substep split, as transported. See
                    // `producer_transport_phase_splits`.
                    let (producer_state, transport_frac_water) =
                        match phase_splits.get(w_idx).and_then(|split| *split) {
                            Some(split) => split,
                            None => continue,
                        };
                    let (fw, fg) = if self.three_phase_mode {
                        (producer_state.water_fraction, producer_state.gas_fraction)
                    } else {
                        (transport_frac_water, 0.0)
                    };

                    total_prod_water_reservoir += q_m3_day * fw;
                    let bo = producer_state.oil_fvf.max(1e-9);
                    let inv_bw = self.water_inverse_fvf(self.pressure[id]);
                    let oil_rate_sc = q_m3_day * (1.0 - fw - fg) / bo;
                    let water_rate_sc = q_m3_day * fw * inv_bw;
                    total_prod_oil += oil_rate_sc;
                    total_prod_liquid += oil_rate_sc + water_rate_sc;
                    total_prod_water_sc += water_rate_sc;

                    let bg = producer_state.gas_fvf.max(1e-9);
                    total_prod_gas += q_m3_day * fg / bg;
                    let dissolved_gas_sc = if self.pvt_table.is_some() && self.three_phase_mode {
                        oil_rate_sc * producer_state.rs_sm3_sm3
                    } else {
                        0.0
                    };
                    total_prod_dissolved_gas += dissolved_gas_sc;
                    #[cfg(test)]
                    {
                        completion_rates[w_idx] = [
                            water_rate_sc,
                            oil_rate_sc,
                            q_m3_day * fg / bg + dissolved_gas_sc,
                            q_m3_day,
                        ];
                    }
                }
            }
        }

        #[cfg(test)]
        if let Some(records) = self.test_completion_rates.as_mut() {
            records.push(CompletionRates {
                time: self.time_days + dt_days,
                dt_days,
                rates: completion_rates,
            });
        }

        self.cumulative_injection_m3 += total_water_injection_reservoir * dt_days;
        self.cumulative_production_m3 += total_prod_water_reservoir * dt_days;

        // Both IMPES modes conserve surface water, matching the stored cell inventory.
        let net_water_added_m3 = (total_water_injection_sc - total_prod_water_sc) * dt_days;
        self.cumulative_mb_error_m3 += net_water_added_m3 - actual_change_m3;

        let produced_oil_sc = total_prod_oil * dt_days;
        self.cumulative_mb_oil_error_m3 += produced_oil_sc - actual_oil_removed_sc;

        if self.three_phase_mode {
            let total_gas_prod_sc = total_prod_gas + total_prod_dissolved_gas;
            let net_gas_added_sc = (total_gas_injection_sc - total_gas_prod_sc) * dt_days;
            self.cumulative_mb_gas_error_m3 += net_gas_added_sc - actual_change_gas_sc;
        }

        let mb_error = self.cumulative_mb_error_m3.abs();

        let mut sum_sat_water = 0.0;
        let mut sum_sat_gas = 0.0;
        for i in 0..n_cells {
            sum_sat_water += self.sat_water[i];
            sum_sat_gas += self.sat_gas[i];
        }

        let avg_reservoir_pressure = self.average_reservoir_pressure_pv_weighted();
        let avg_water_saturation = if n_cells > 0 {
            sum_sat_water / n_cells as f64
        } else {
            0.0
        };
        let avg_gas_saturation = if n_cells > 0 {
            sum_sat_gas / n_cells as f64
        } else {
            0.0
        };

        let total_gas_sc = total_prod_gas + total_prod_dissolved_gas;
        let producing_gor = if total_prod_oil > MIN_GOR_OIL_RATE_SC_DAY {
            total_gas_sc / total_prod_oil
        } else {
            0.0
        };
        let producer_bhp_limited_fraction = if producer_rate_controlled_wells > 0 {
            producer_bhp_limited_wells as f64 / producer_rate_controlled_wells as f64
        } else {
            0.0
        };
        let injector_bhp_limited_fraction = if injector_rate_controlled_wells > 0 {
            injector_bhp_limited_wells as f64 / injector_rate_controlled_wells as f64
        } else {
            0.0
        };

        let sweep = self
            .sweep_config
            .as_ref()
            .map(|cfg| compute_sweep_metrics(self, cfg));

        let total_injection_resv = Some(self.injection_resv_m3_day(
            total_injection - total_gas_injection_sc,
            total_gas_injection_sc,
            avg_reservoir_pressure,
        ));

        self.rate_history.push(TimePointRates {
            time: self.time_days + dt_days,
            total_production_oil: total_prod_oil,
            total_production_liquid: total_prod_liquid,
            total_production_liquid_reservoir: total_prod_liquid_reservoir,
            total_injection,
            total_injection_reservoir,
            total_injection_resv,
            material_balance_error_m3: mb_error,
            material_balance_error_oil_m3: self.cumulative_mb_oil_error_m3.abs(),
            material_balance_error_gas_m3: self.cumulative_mb_gas_error_m3.abs(),
            avg_reservoir_pressure,
            avg_water_saturation,
            total_production_gas: total_gas_sc,
            avg_gas_saturation,
            producing_gor,
            producer_bhp_limited_fraction,
            injector_bhp_limited_fraction,
            sweep,
        });
    }

    pub(crate) fn record_fim_step_report(
        &mut self,
        state: &FimState,
        dt_days: f64,
        actual_change_m3: f64,
        actual_oil_removed_sc: f64,
        actual_change_gas_sc: f64,
    ) {
        let n_cells = self.nx * self.ny * self.nz;
        let topology = build_well_topology(self);

        // Same reporting-only publication as the IMPES path. Here the flowing
        // pressure is a primary unknown of the Newton solve, carried per
        // *physical* well; map it back to every completion entry through the
        // perforation table so `getWellState` reports the same quantity on
        // both solvers.
        {
            let flowing: Vec<Option<f64>> = (0..self.wells.len())
                .map(|entry_idx| {
                    topology
                        .perforations
                        .iter()
                        .find(|perf| perf.well_entry_index == entry_idx)
                        .map(|perf| state.well_bhp[perf.physical_well_index])
                        .filter(|bhp| bhp.is_finite())
                })
                .collect();
            for (well, bhp) in self.wells.iter_mut().zip(flowing) {
                well.flowing_bhp = bhp;
            }
        }

        let mut total_prod_oil = 0.0;
        let mut total_prod_liquid = 0.0;
        let mut total_prod_liquid_reservoir = 0.0;
        let mut total_injection = 0.0;
        let mut total_injection_reservoir = 0.0;
        let mut total_water_injection_reservoir = 0.0;
        let mut total_prod_water_reservoir = 0.0;
        let mut total_water_injection_sc = 0.0;
        let mut total_prod_water_sc = 0.0;
        let mut total_prod_gas = 0.0;
        let mut total_gas_injection_sc = 0.0;
        let mut producer_rate_controlled_wells = 0usize;
        let mut injector_rate_controlled_wells = 0usize;
        let mut producer_bhp_limited_wells = 0usize;
        let mut injector_bhp_limited_wells = 0usize;

        for (well_idx, physical_well) in topology.wells.iter().enumerate() {
            let control = physical_well_control(self, &topology, well_idx);
            if control.enabled && control.rate_controlled {
                let bhp_bar = state.well_bhp[well_idx];
                let bhp_limited = if physical_well.injector {
                    bhp_bar >= control.bhp_limit - 1e-6
                } else {
                    bhp_bar <= control.bhp_limit + 1e-6
                };

                if physical_well.injector {
                    injector_rate_controlled_wells += 1;
                    if bhp_limited {
                        injector_bhp_limited_wells += 1;
                    }
                } else {
                    producer_rate_controlled_wells += 1;
                    if bhp_limited {
                        producer_bhp_limited_wells += 1;
                    }
                }
            }
        }

        #[cfg(test)]
        let mut completion_rates = vec![[0.0; 4]; self.wells.len()];
        for (perf_idx, perforation) in topology.perforations.iter().enumerate() {
            let q_m3_day =
                current_reservoir_connection_rate(self, state, &topology, perf_idx).unwrap_or(0.0);
            let components_sc_day =
                perforation_component_rates_sc_day(self, state, &topology, perf_idx);
            #[cfg(test)]
            if let Some(entry) = completion_rates.get_mut(perforation.well_entry_index) {
                *entry = [
                    components_sc_day[0],
                    components_sc_day[1],
                    components_sc_day[2],
                    q_m3_day,
                ];
            }

            if perforation.injector {
                total_injection_reservoir += (-q_m3_day).max(0.0);
                match effective_injected_fluid(self) {
                    InjectedFluid::Water => {
                        total_injection += (-components_sc_day[0]).max(0.0);
                        total_water_injection_reservoir += (-q_m3_day).max(0.0);
                        total_water_injection_sc += (-components_sc_day[0]).max(0.0);
                    }
                    InjectedFluid::Gas => {
                        total_injection += (-components_sc_day[2]).max(0.0);
                        total_gas_injection_sc += (-components_sc_day[2]).max(0.0);
                    }
                }
                continue;
            }

            total_prod_liquid_reservoir += q_m3_day.max(0.0);
            let producer = producer_control_state(self, state, perforation);
            total_prod_water_reservoir += q_m3_day.max(0.0) * producer.water_fraction;
            total_prod_water_sc += components_sc_day[0].max(0.0);
            total_prod_oil += components_sc_day[1].max(0.0);
            total_prod_liquid += components_sc_day[0].max(0.0) + components_sc_day[1].max(0.0);
            total_prod_gas += components_sc_day[2].max(0.0);
        }

        #[cfg(test)]
        if let Some(records) = self.test_completion_rates.as_mut() {
            records.push(CompletionRates {
                time: self.time_days + dt_days,
                dt_days,
                rates: completion_rates,
            });
        }

        self.cumulative_injection_m3 += total_water_injection_reservoir * dt_days;
        self.cumulative_production_m3 += total_prod_water_reservoir * dt_days;

        // FIM conserves surface-condition water component (`PV * Sw / Bw`),
        // not reservoir-condition water volume. Use the matching component
        // well rates so pressure-dependent Bw cannot appear as false drift.
        let net_water_added_m3 = (total_water_injection_sc - total_prod_water_sc) * dt_days;
        self.cumulative_mb_error_m3 += net_water_added_m3 - actual_change_m3;

        let produced_oil_sc = total_prod_oil * dt_days;
        self.cumulative_mb_oil_error_m3 += produced_oil_sc - actual_oil_removed_sc;

        if self.three_phase_mode {
            let net_gas_added_sc = (total_gas_injection_sc - total_prod_gas) * dt_days;
            self.cumulative_mb_gas_error_m3 += net_gas_added_sc - actual_change_gas_sc;
        }

        let mb_error = self.cumulative_mb_error_m3.abs();

        let mut sum_sat_water = 0.0;
        let mut sum_sat_gas = 0.0;
        for i in 0..n_cells {
            sum_sat_water += self.sat_water[i];
            sum_sat_gas += self.sat_gas[i];
        }

        let avg_reservoir_pressure = self.average_reservoir_pressure_pv_weighted();
        let avg_water_saturation = if n_cells > 0 {
            sum_sat_water / n_cells as f64
        } else {
            0.0
        };
        let avg_gas_saturation = if n_cells > 0 {
            sum_sat_gas / n_cells as f64
        } else {
            0.0
        };

        let producing_gor = if total_prod_oil > MIN_GOR_OIL_RATE_SC_DAY {
            total_prod_gas / total_prod_oil
        } else {
            0.0
        };
        let producer_bhp_limited_fraction = if producer_rate_controlled_wells > 0 {
            producer_bhp_limited_wells as f64 / producer_rate_controlled_wells as f64
        } else {
            0.0
        };
        let injector_bhp_limited_fraction = if injector_rate_controlled_wells > 0 {
            injector_bhp_limited_wells as f64 / injector_rate_controlled_wells as f64
        } else {
            0.0
        };

        let sweep = self
            .sweep_config
            .as_ref()
            .map(|cfg| compute_sweep_metrics(self, cfg));

        let total_injection_resv = Some(self.injection_resv_m3_day(
            total_injection - total_gas_injection_sc,
            total_gas_injection_sc,
            avg_reservoir_pressure,
        ));

        self.rate_history.push(TimePointRates {
            time: self.time_days + dt_days,
            total_production_oil: total_prod_oil,
            total_production_liquid: total_prod_liquid,
            total_production_liquid_reservoir: total_prod_liquid_reservoir,
            total_injection,
            total_injection_reservoir,
            total_injection_resv,
            material_balance_error_m3: mb_error,
            material_balance_error_oil_m3: self.cumulative_mb_oil_error_m3.abs(),
            avg_reservoir_pressure,
            avg_water_saturation,
            total_production_gas: total_prod_gas,
            avg_gas_saturation,
            material_balance_error_gas_m3: self.cumulative_mb_gas_error_m3.abs(),
            producing_gor,
            producer_bhp_limited_fraction,
            injector_bhp_limited_fraction,
            sweep,
        });
    }
}
