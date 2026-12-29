//! Timestep lifecycle: attempt, reject, retry, commit (compositional plan, C10).
//!
//! # What "nothing is committed before acceptance" means here
//!
//! Time, inventory, the accepted state and its evaluations all advance in exactly one place —
//! [`CompositionalRun::step`]'s success path. A rejected attempt returns a report and changes
//! nothing, and that is structural rather than careful: the attempt works on a clone, and the only
//! route from a candidate to the accepted state is [`super::state::TrialState::commit`], which
//! [`super::newton::solve_newton`] performs on its own copy.
//!
//! The accepted state's cell evaluations (flash and derivatives) are kept from the assembly that
//! accepted it, so the next step's previous inventory, a snapshot (#263) and the first assembly of
//! every attempt (#284) do not evaluate the same cells again. They describe the accepted state and
//! nothing else: a commit replaces both together, and a rejected attempt changes neither. A new or
//! restored run has none until its first step makes them; an evaluation depends only on the cell's
//! primaries, so the result is the same to the last bit.
//!
//! # The retry ladder
//!
//! A failed attempt halves `dt` and tries again, up to a fixed budget. The budget is fixed rather
//! than adaptive because an unbounded ladder converts a modelling error into a very slow run
//! instead of a diagnosis, and the diagnosis is what the caller needs.
//!
//! Every failure is classified — flash, linear, nonlinear, admissibility, or budget — because
//! "the step failed" is not actionable and the five have entirely different responses.

use std::borrow::Cow;

use crate::fluid::flash::{FlashError, FlashState};
use crate::fluid::specification::FluidSpecification;

use super::accumulation::{
    AccumulationError, CellEvaluation, cell_inventory_from_flash, evaluate_cell, flash_cell,
};
use super::assembly::AssemblyError;
use super::flux::FluxError;
use super::layout::CompositionalLayout;
use super::newton::{
    NewtonError, NewtonOptions, NewtonProblem, NewtonReport, WellBhpStart, solve_newton_observed,
};
use super::relperm::RelativePermeabilityModel;
use super::state::{CompositionalState, RockView};
use super::water::WaterProperties;
use super::wells::{
    WellError, WellSurfaceRates, WellSurfaceVolumes, initial_bhp_guesses,
    surface_rates_from_components,
};

/// What kind of failure a rejected attempt hit.
///
/// The distinction is the point. A flash failure means the state left the thermodynamic domain and
/// a smaller step will probably help; a singular Jacobian usually will not be fixed by a smaller
/// step at all; a nonlinear stall often will. Collapsing them into one "failed" loses exactly the
/// information a caller needs to decide.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FailureKind {
    /// Fluid properties could not be evaluated: a flash that did not resolve or could not be
    /// differentiated, or a viscosity, in a cell, on a face or in a well stream.
    Flash,
    /// The linear system was singular.
    Linear,
    /// Newton ran out of iterations with the residual still above tolerance.
    Nonlinear,
    /// A trial state was outside the physical domain in a way the step bound could not fix.
    Admissibility,
    /// The retry budget was exhausted.
    Budget,
}

/// One attempt at a timestep.
#[derive(Clone, Debug, PartialEq)]
pub struct AttemptReport {
    pub dt_days: f64,
    pub newton: NewtonReport,
    /// `None` when the attempt succeeded.
    pub failure: Option<(FailureKind, String)>,
}

/// The outcome of a whole step, including every attempt made.
#[derive(Clone, Debug, PartialEq)]
pub struct StepReport {
    /// The timestep actually accepted, if any.
    pub accepted_dt_days: Option<f64>,
    pub attempts: Vec<AttemptReport>,
    /// Set when no attempt succeeded.
    pub failure: Option<(FailureKind, String)>,
}

impl StepReport {
    pub fn succeeded(&self) -> bool {
        self.accepted_dt_days.is_some()
    }

    pub fn retries(&self) -> usize {
        self.attempts.len().saturating_sub(1)
    }
}

/// Timestep control settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TimestepOptions {
    /// Factor applied to `dt` after a failed attempt.
    pub cut_factor: f64,
    /// Maximum number of timestep sizes tried, including the first. A size can take two attempts:
    /// see [`CompositionalRun::step`].
    pub max_attempts: usize,
    /// Smallest `dt` worth attempting. Below this the problem is not a timestep problem.
    pub min_dt_days: f64,
    pub newton: NewtonOptions,
}

impl Default for TimestepOptions {
    fn default() -> Self {
        Self {
            cut_factor: 0.5,
            // The SPE5 late-life report needs eight attempts to reach its feasible 0.238 d step;
            // ten leaves a bounded margin. This does not relax acceptance.
            max_attempts: 10,
            min_dt_days: 1e-6,
            newton: NewtonOptions::default(),
        }
    }
}

pub(super) fn classify(error: &NewtonError) -> (FailureKind, String) {
    let message = error.to_string();
    let kind = match error {
        NewtonError::Assembly(AssemblyError::Accumulation {
            source: AccumulationError::Flash(_) | AccumulationError::Derivative(_),
            ..
        })
        | NewtonError::Assembly(AssemblyError::Flux {
            source: FluxError::Transport { .. },
            ..
        })
        | NewtonError::Assembly(AssemblyError::Well {
            source:
                WellError::Transport(_)
                | WellError::StreamDerivative(_)
                | WellError::InjectionFlash(_)
                | WellError::SurfaceFlash(_),
            ..
        }) => FailureKind::Flash,
        NewtonError::Assembly(_) => FailureKind::Admissibility,
        NewtonError::Linear(_) => FailureKind::Linear,
        NewtonError::NotConverged { .. } => FailureKind::Nonlinear,
        NewtonError::Inadmissible { .. }
        | NewtonError::StepBoundCollapsed { .. }
        | NewtonError::NegativeDirectionOnAbsentComponent { .. }
        | NewtonError::State(_) => FailureKind::Admissibility,
    };
    (kind, message)
}

/// A compositional run: the accepted state, its evaluations, and the simulated time.
///
/// Owns the only mutable simulation state there is, and advances it in exactly one place.
pub struct CompositionalRun {
    state: CompositionalState,
    time_days: f64,
    /// Every cell's evaluation at [`Self::state`], from the assembly that accepted it or, for a
    /// state no step here has accepted, from the first step taken from it. `None` before that, or
    /// when a cell of that state cannot be evaluated.
    accepted_evaluations: Option<Vec<CellEvaluation>>,
    /// Cumulative moles produced (negative) or injected (positive) per component through imposed
    /// **sources**, over accepted steps only. Water-enabled configured cases start with `N+1`
    /// entries, water last. Low-level runs grow to that width on their first accepted
    /// water-enabled step.
    cumulative_source_moles: Vec<f64>,
    /// The same, per well, from the rates the accepted solve actually ran at.
    cumulative_well_moles: Vec<Vec<f64>>,
    /// Surface volumetric rates per well at the last accepted state [m³/day], from the same
    /// accepted component rates and `surface_separation` the controls use. `None` when the fluid
    /// has no pinned surface conditions, so a consumer cannot mistake "not reported" for zero.
    well_surface_rates: Option<Vec<WellSurfaceRates>>,
    /// Cumulative surface volumes per well over accepted steps [m³], signed like the rates.
    /// `None` under the same condition as [`Self::well_surface_rates`].
    cumulative_well_surface_volumes: Option<Vec<WellSurfaceVolumes>>,
    /// Gross surface production per well over accepted steps [m³], never reduced by later
    /// injection. This is the integral the charts and records need; the signed net total above is
    /// a separate observable.
    cumulative_well_surface_production_volumes: Option<Vec<WellSurfaceVolumes>>,
    /// Flowing BHP per well at the last accepted state. Empty until a step with wells is accepted.
    ///
    /// Carried for reporting and restart evidence, not as a Newton initial guess: a solve starts from
    /// the wells and the accepted cells alone ([`WellBhpStart`]), so a retry and a fresh run follow
    /// the same path.
    well_bhp_bar: Vec<f64>,
    /// Each well's control in the last accepted solve. Reporting only, like
    /// [`Self::well_bhp_bar`]; empty until a step with wells is accepted, and after a restore.
    accepted_well_controls: Vec<AcceptedWellControl>,
    /// Each well's component molar rates in the last accepted solve [mol/day], water last,
    /// positive into the reservoir. Empty until a step with wells is accepted, and after a
    /// restore.
    accepted_well_rates: Vec<Vec<f64>>,
}

/// One well's control in an accepted solve: whether it ran at its BHP limit, and the BHP it ran
/// at. Reporting only.
///
/// The two are kept together because a schedule event at the end of the step replaces the reported
/// [`CompositionalRun::well_bhp_bar`] (a well it shuts in reports zero) but not the solve this
/// describes, so pairing the flag with the reported BHP can join a `true` limit to 0 bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AcceptedWellControl {
    /// The well ran at its BHP limit rather than at its rate target.
    pub on_bhp_limit: bool,
    /// The flowing BHP of the accepted solve [bar].
    pub bhp_bar: f64,
}

impl CompositionalRun {
    pub fn new(state: CompositionalState) -> Self {
        let n = state.component_count();
        Self {
            state,
            time_days: 0.0,
            accepted_evaluations: None,
            cumulative_source_moles: vec![0.0; n],
            cumulative_well_moles: Vec::new(),
            well_surface_rates: None,
            cumulative_well_surface_volumes: None,
            cumulative_well_surface_production_volumes: None,
            well_bhp_bar: Vec::new(),
            accepted_well_controls: Vec::new(),
            accepted_well_rates: Vec::new(),
        }
    }

    /// Each well's component molar rates in the last accepted solve [mol/day], water last,
    /// positive into the reservoir: the stream the cumulative ledgers integrated. Empty before the
    /// first accepted step with wells, and after a restore.
    pub fn accepted_well_rates(&self) -> &[Vec<f64>] {
        &self.accepted_well_rates
    }

    pub fn state(&self) -> &CompositionalState {
        &self.state
    }

    pub fn time_days(&self) -> f64 {
        self.time_days
    }

    /// Place the clock, for restoring a checkpoint.
    ///
    /// Deliberately separate from [`Self::step`], which is the only thing that may *advance* it.
    /// A restore reconstructs a run from a state that was reached elsewhere, so its clock has to
    /// be set rather than accumulated; nothing else may use this.
    pub(crate) fn set_time_days(&mut self, time_days: f64) {
        self.time_days = time_days;
    }

    pub fn cumulative_source_moles(&self) -> &[f64] {
        &self.cumulative_source_moles
    }

    /// Cumulative component moles per well [mol], from the rates the accepted solves ran at.
    ///
    /// Positive means into the reservoir. A configured case seeds one zero row per well.
    pub fn cumulative_well_moles(&self) -> &[Vec<f64>] {
        &self.cumulative_well_moles
    }

    /// Surface volumetric rates per well at the accepted state [m³/day], when the fluid pins
    /// surface conditions.
    pub fn well_surface_rates(&self) -> Option<&[WellSurfaceRates]> {
        self.well_surface_rates.as_deref()
    }

    /// Cumulative surface volumes per well over accepted steps [m³], when the fluid pins surface
    /// conditions.
    pub fn cumulative_well_surface_volumes(&self) -> Option<&[WellSurfaceVolumes]> {
        self.cumulative_well_surface_volumes.as_deref()
    }

    /// Gross surface production per well over accepted steps [m³], when the fluid pins surface
    /// conditions. Never reduced by later injection.
    pub fn cumulative_well_surface_production_volumes(&self) -> Option<&[WellSurfaceVolumes]> {
        self.cumulative_well_surface_production_volumes.as_deref()
    }

    /// Seed the surface ledger at t = 0, before the first accepted step.
    ///
    /// A fresh case knows its wells and whether it has water, so its initial surface totals are
    /// exactly zero. Restore instead uses the checkpoint's reporting fields; a legacy checkpoint
    /// without them must not invent a surface history.
    pub fn seed_surface_reporting(
        &mut self,
        spec: &FluidSpecification,
        relperm: &RelativePermeabilityModel,
        well_count: usize,
    ) {
        if spec.surface().is_none() {
            return;
        }
        let has_water = relperm.water().is_some();
        self.well_surface_rates = Some(vec![WellSurfaceRates::zero(has_water); well_count]);
        self.cumulative_well_surface_volumes =
            Some(vec![WellSurfaceVolumes::zero(has_water); well_count]);
        self.cumulative_well_surface_production_volumes =
            Some(vec![WellSurfaceVolumes::zero(has_water); well_count]);
    }

    /// Seed component totals for a configured case, including the optional water component.
    pub(crate) fn seed_component_reporting(&mut self, well_count: usize, has_water: bool) {
        let width = self.state.component_count() + usize::from(has_water);
        self.cumulative_source_moles = vec![0.0; width];
        self.cumulative_well_moles = vec![vec![0.0; width]; well_count];
    }

    /// Restore validated reporting totals and rates, without changing any solver input.
    ///
    /// Missing component totals retain the historical zero-origin fallback. Missing surface
    /// fields stay unreported until the next accepted step, as with legacy checkpoints.
    pub(crate) fn restore_reporting(
        &mut self,
        cumulative_source_moles: Option<Vec<f64>>,
        cumulative_well_moles: Option<Vec<Vec<f64>>>,
        well_surface_rates: Option<Vec<WellSurfaceRates>>,
        cumulative_well_surface_volumes: Option<Vec<WellSurfaceVolumes>>,
        cumulative_well_surface_production_volumes: Option<Vec<WellSurfaceVolumes>>,
    ) {
        if let Some(totals) = cumulative_source_moles {
            self.cumulative_source_moles = totals;
        }
        if let Some(totals) = cumulative_well_moles {
            self.cumulative_well_moles = totals;
        }
        self.well_surface_rates = well_surface_rates;
        self.cumulative_well_surface_volumes = cumulative_well_surface_volumes;
        self.cumulative_well_surface_production_volumes =
            cumulative_well_surface_production_volumes;
    }

    /// Flowing BHP per well at the accepted state [bar]; empty until a well step is accepted.
    pub fn well_bhp_bar(&self) -> &[f64] {
        &self.well_bhp_bar
    }

    /// Each well's control in the last accepted solve: its BHP-limit flag with the BHP of that same
    /// solve. Empty until a well step is accepted, and after a restore (checkpoints do not carry
    /// it).
    pub fn accepted_well_controls(&self) -> &[AcceptedWellControl] {
        &self.accepted_well_controls
    }

    /// Restore the accepted flowing BHPs from a checkpoint.
    ///
    /// Reporting-only: [`Self::step`] does not read this as an initial guess, so restoring an old
    /// checkpoint without it cannot change a trajectory. It exists so a restored snapshot can show
    /// the pressure the run last accepted, before it takes another step.
    pub(crate) fn set_well_bhp_bar(&mut self, well_bhp_bar: Vec<f64>) {
        self.well_bhp_bar = well_bhp_bar;
    }

    /// The flash of one cell at the accepted state: the kept one, or a new one when the run has
    /// none yet.
    ///
    /// `spec` must be the fluid the run steps with. Its surface conditions and separator train may
    /// change between steps, because a cell's flash does not read them.
    pub fn accepted_flash(
        &self,
        spec: &FluidSpecification,
        cell: usize,
    ) -> Result<Cow<'_, FlashState>, FlashError> {
        match &self.accepted_evaluations {
            Some(evaluations) => Ok(Cow::Borrowed(&evaluations[cell].flash)),
            None => flash_cell(spec, cell, self.state.cell(cell)).map(Cow::Owned),
        }
    }

    /// Inventory of the current accepted state, one row per cell.
    pub fn accepted_inventory(
        &self,
        spec: &FluidSpecification,
        rock: &RockView<'_>,
    ) -> Result<Vec<Vec<f64>>, AccumulationError> {
        self.accepted_inventory_with_water(spec, rock, None)
    }

    /// [`Self::accepted_inventory`], with water as the last entry of each row when `water` is
    /// given.
    pub fn accepted_inventory_with_water(
        &self,
        spec: &FluidSpecification,
        rock: &RockView<'_>,
        water: Option<&WaterProperties>,
    ) -> Result<Vec<Vec<f64>>, AccumulationError> {
        (0..self.state.cells().len())
            .map(|c| {
                let flash = self
                    .accepted_flash(spec, c)
                    .map_err(AccumulationError::Flash)?;
                let cell = self.state.cell(c);
                Ok(cell_inventory_from_flash(rock, water, c, cell, &flash).component_moles)
            })
            .collect()
    }

    /// Attempt one timestep, cutting `dt` and retrying on failure.
    ///
    /// On success the accepted state, the clock, the cumulative source totals and the accepted
    /// evaluations all advance together. On failure **none of them move**, and the report says why.
    ///
    /// A solve that fails from [`WellBhpStart::SolvedRate`] is tried once more at the same `dt` from
    /// the control's guess, when that is a different start: the two fail on different steps, and a
    /// second solve costs less than a cut (#275). Each solve is its own attempt in the report.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        spec: &FluidSpecification,
        layout: &CompositionalLayout,
        rock: &RockView<'_>,
        relperm: &RelativePermeabilityModel,
        faces: &[super::assembly::Face],
        wells: &[super::wells::CompositionalWell],
        sources: &[Vec<f64>],
        dt_days: f64,
        options: TimestepOptions,
    ) -> StepReport {
        let mut report = StepReport {
            accepted_dt_days: None,
            attempts: Vec::new(),
            failure: None,
        };

        // A failed attempt must not contribute a carried flash seed to the next step's accepted
        // inventory. The accepted state is re-evaluated cold here; seed recovery is test-only.
        #[cfg(test)]
        crate::fluid::flash::reset_carried_k_for_test();
        // A new or restored run has no evaluations yet: make them once, for the previous inventory
        // and the first assembly of every attempt. A cell that cannot be evaluated is not reported
        // here. The run keeps none, and the inventory (a failed flash) or the first assembly (a
        // failed derivative) reaches the same failure and reports it.
        if self.accepted_evaluations.is_none() {
            self.accepted_evaluations = self
                .state
                .cells()
                .iter()
                .enumerate()
                .map(|(index, cell)| evaluate_cell(spec, index, cell))
                .collect::<Result<_, _>>()
                .ok();
        }
        // The previous inventory is evaluated once, from the accepted state, and reused across
        // every attempt. Recomputing it per attempt would make the balance reference the attempt
        // rather than the step.
        let water = relperm.water().map(|w| &w.properties);
        let previous_moles = match self.accepted_inventory_with_water(spec, rock, water) {
            Ok(p) => p,
            Err(e) => {
                report.failure = Some((FailureKind::Flash, format!("previous inventory: {e}")));
                return report;
            }
        };

        let mut dt = dt_days;
        let mut sizes_tried = 0;
        let mut newton_options = options.newton;
        while sizes_tried < options.max_attempts {
            if dt < options.min_dt_days {
                break;
            }
            let problem = NewtonProblem {
                spec,
                layout,
                rock: *rock,
                relperm,
                faces,
                wells,
                previous_moles: &previous_moles,
                sources,
                dt_days: dt,
                accepted_well_bhp: Some(&self.well_bhp_bar),
            };
            let (outcome, mut newton) = solve_newton_observed(
                &problem,
                &self.state,
                self.accepted_evaluations.as_deref(),
                newton_options,
                None,
            );

            match outcome {
                Ok(accepted) => {
                    let accepted_evaluations = std::mem::take(&mut newton.accepted_evaluations);
                    let accepted_well_rates = newton.accepted_well_rates.clone();
                    let accepted_well_bhp = newton.accepted_well_bhp.clone();
                    let accepted_well_controls: Vec<AcceptedWellControl> = newton
                        .accepted_well_on_bhp_limit
                        .iter()
                        .zip(&accepted_well_bhp)
                        .map(|(&on_bhp_limit, &bhp_bar)| AcceptedWellControl {
                            on_bhp_limit,
                            bhp_bar,
                        })
                        .collect();
                    report.attempts.push(AttemptReport {
                        dt_days: dt,
                        newton,
                        failure: None,
                    });
                    // The single commit point. Everything advances here, together.
                    self.state = accepted;
                    self.accepted_evaluations = Some(accepted_evaluations);
                    // Test-only (#116): a carried-K flash depends on the seed history, so the
                    // accepted state is evaluated cold again.
                    #[cfg(test)]
                    if crate::fluid::flash::seed_recovery_enabled_for_test() {
                        self.accepted_evaluations = None;
                    }
                    self.time_days += dt;
                    self.well_bhp_bar = accepted_well_bhp;
                    self.accepted_well_controls = accepted_well_controls;
                    let width = sources.first().map_or(0, Vec::len);
                    if self.cumulative_source_moles.len() < width {
                        self.cumulative_source_moles.resize(width, 0.0);
                    }
                    for (i, total) in self.cumulative_source_moles.iter_mut().enumerate() {
                        *total += dt * sources.iter().map(|s| s[i]).sum::<f64>();
                    }
                    // Well production from the rate the accepted solve ran at, not from a rate
                    // evaluated before or after the step.
                    if self.cumulative_well_moles.len() < accepted_well_rates.len() {
                        self.cumulative_well_moles.resize(
                            accepted_well_rates.len(),
                            vec![0.0; self.cumulative_source_moles.len()],
                        );
                    }
                    for (index, rate) in accepted_well_rates.iter().enumerate() {
                        if self.cumulative_well_moles[index].len() < rate.len() {
                            self.cumulative_well_moles[index].resize(rate.len(), 0.0);
                        }
                        for (i, value) in rate.iter().enumerate() {
                            self.cumulative_well_moles[index][i] += dt * value;
                        }
                    }

                    // Surface reporting shares the well control's own separation. A failure here
                    // cannot invalidate an accepted flow step — the fluid may simply have no
                    // pinned surface conditions — so reporting becomes absent rather than zero.
                    match accepted_well_rates
                        .iter()
                        .map(|rate| surface_rates_from_components(spec, relperm, rate))
                        .collect::<Result<Vec<_>, _>>()
                    {
                        Ok(rates) if spec.surface().is_some() => {
                            let has_water = relperm.water().is_some();
                            match self.cumulative_well_surface_volumes.as_mut() {
                                Some(cumulative) => {
                                    if cumulative.len() < rates.len() {
                                        cumulative.resize(
                                            rates.len(),
                                            WellSurfaceVolumes::zero(has_water),
                                        );
                                    }
                                    for (total, rate) in cumulative.iter_mut().zip(&rates) {
                                        total.add(rate, dt);
                                    }
                                }
                                None => {
                                    self.cumulative_well_surface_volumes = Some(
                                        rates
                                            .iter()
                                            .map(|rate| WellSurfaceVolumes::over_step(rate, dt))
                                            .collect(),
                                    );
                                }
                            }
                            match self.cumulative_well_surface_production_volumes.as_mut() {
                                Some(production) => {
                                    if production.len() < rates.len() {
                                        production.resize(
                                            rates.len(),
                                            WellSurfaceVolumes::zero(has_water),
                                        );
                                    }
                                    for (total, rate) in production.iter_mut().zip(&rates) {
                                        total.add_production(rate, dt);
                                    }
                                }
                                None => {
                                    let mut production =
                                        vec![WellSurfaceVolumes::zero(has_water); rates.len()];
                                    for (total, rate) in production.iter_mut().zip(&rates) {
                                        total.add_production(rate, dt);
                                    }
                                    self.cumulative_well_surface_production_volumes =
                                        Some(production);
                                }
                            }
                            self.well_surface_rates = Some(rates);
                        }
                        // With no wells the collection succeeds without checking a stream; the
                        // fluid must still pin surface conditions before reporting empty totals.
                        Ok(_) | Err(_) => {
                            self.well_surface_rates = None;
                            self.cumulative_well_surface_volumes = None;
                            self.cumulative_well_surface_production_volumes = None;
                        }
                    }
                    self.accepted_well_rates = accepted_well_rates;
                    report.accepted_dt_days = Some(dt);
                    return report;
                }
                Err(e) => {
                    let failure = classify(&e);
                    let retry_from_guess = newton_options.well_bhp_start
                        == WellBhpStart::SolvedRate
                        && newton.starting_well_bhp
                            != initial_bhp_guesses(wells, self.state.cells());
                    report.attempts.push(AttemptReport {
                        dt_days: dt,
                        newton,
                        failure: Some(failure.clone()),
                    });
                    report.failure = Some(failure);
                    if retry_from_guess {
                        newton_options.well_bhp_start = WellBhpStart::ControlGuess;
                    } else {
                        newton_options.well_bhp_start = options.newton.well_bhp_start;
                        sizes_tried += 1;
                        dt *= options.cut_factor;
                    }
                }
            }
        }

        if report.failure.is_none() || sizes_tried >= options.max_attempts {
            let detail = report
                .failure
                .as_ref()
                .map(|(kind, message)| format!("last failure was {kind:?}: {message}"))
                .unwrap_or_else(|| "no attempt was made above the minimum timestep".to_string());
            report.failure = Some((FailureKind::Budget, detail));
        }
        report
    }
}
