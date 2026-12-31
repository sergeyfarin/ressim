//! Compositional wells: connection sources and controls (compositional plan, C11).
//!
//! **Read [`docs/COMPOSITIONAL_WELL_DESIGN.md`] before this file.** It states the unknowns, the
//! connection law, the injection rule, the controls and — importantly — the provenance: this is
//! derived from first principles plus the repository's own Peaceman geometry, because C11's named
//! OPM reference is not available in this environment. No OPM well header was read, so no claim of
//! agreement with OPM's well model is made or gated.
//!
//! [`docs/COMPOSITIONAL_WELL_DESIGN.md`]: ../../../../docs/COMPOSITIONAL_WELL_DESIGN.md
//!
//! # Sign convention
//!
//! **Positive `source_i` means moles entering the cell.** A producer's sources are negative and an
//! injector's positive, which is what C8's residual `R_i = n_i(new) - n_i(prev) - dt*source_i`
//! expects. Getting this backwards produces a well that fills the reservoir while reporting
//! production, and every test below that checks a sign is checking this one.
//!
//! # Completions and crossflow
//!
//! A well has one or more completions sharing a single BHP, each with its own connected cell, well
//! index and head offset.
//!
//! **Crossflow is explicitly rejected, not clipped.** The plan permits either implementing it or
//! rejecting it as outside V1, and forbids silently clipping it. Rejection is what is implemented:
//! a well that flows from one connection while another would flow against it, a producer's taking
//! fluid *from* the wellbore or an injector's drawing formation fluid *into* it, returns
//! [`WellError::Crossflow`] naming the completion.
//!
//! The reason it is rejected rather than implemented is that crossflow is the one thing in this
//! model that genuinely requires a wellbore state. Without it, a producer's stream is just the sum
//! of its connections' and an injector's is prescribed, so there is nothing to mix and no wellbore
//! flash to solve. With it, the fluid re-entering the formation is the wellbore mixture, which
//! depends on every other connection — a coupled wellbore equation that would have to be posed,
//! solved and validated, and which nothing in V1's scope needs.
//!
//! A well **none** of whose completions flows the way it is meant to is a different case and is
//! shut in rather than rejected: a producer at or above every cell pressure, or an injector at or
//! below them (#295). There is no other connection for fluid to have come from, so there is no
//! wellbore mixture being silently invented.
//!
//! # With water (V1b, #46)
//!
//! When the relative permeability is the water extension's, a producer also draws the water phase
//! at its own mobility, and the cell's total mobility that an injector's stream moves at includes
//! water. An injector injects either a hydrocarbon composition or water ([`InjectedFluid`]), never
//! a mixture: water is outside the EOS, so a mixed stream would need a phase split nothing here
//! defines. Injected water is at the connection pressure, so its molar density carries the BHP
//! derivative exactly as an injected hydrocarbon stream's does.

use crate::ad::Ad;
use crate::fluid::derivatives::{DerivativeError, FlashDerivatives, flash_derivatives};
use crate::fluid::flash::{FlashError, FlashState, PhaseState, flash};
use crate::fluid::specification::FluidSpecification;
use crate::fluid::transport::{TransportError, lbc_viscosity, surface_separation};
use crate::fluid::units::{PA_S_PER_CP, bar_to_pa, dpa_to_dbar};
use serde::{Deserialize, Serialize};

use super::accumulation::CellEvaluation;
use super::flux::hydrocarbon_kr_with_water;
use super::relperm::RelativePermeabilityModel;
use super::state::CompositionalCellState;

// Counts source evaluations in tests, so the rate-control cost claim is an assertion rather than
// a wall-clock measurement that depends on the machine.
#[cfg(test)]
thread_local! {
    static WELL_SOURCE_EVALUATIONS: core::cell::Cell<usize> = const { core::cell::Cell::new(0) };
}

#[cfg(test)]
pub(crate) fn take_well_source_evaluations() -> usize {
    WELL_SOURCE_EVALUATIONS.with(|count| count.replace(0))
}

/// What a well is controlled on.
///
/// Units are in the variant names because "rate" means three different quantities here.
#[derive(Clone, Debug, PartialEq)]
pub enum WellControl {
    /// Bottom-hole pressure at the datum [bar].
    Bhp { target_bar: f64 },
    /// Total component molar rate [mol/day], signed: positive injects.
    ///
    /// `bhp_limit_bar` is a maximum for an injector and a minimum for a producer. When it binds,
    /// the well reverts to BHP control at the limit and reports what it achieved.
    MolarRate {
        target_mol_per_day: f64,
        bhp_limit_bar: f64,
    },
    /// Surface volumetric rate [m³/day] at the specification's pinned surface conditions.
    ///
    /// **Not a reservoir rate and not a black-oil RESV target.** The conversion is C5's
    /// single-stage equilibrium flash; the two differ by the formation volume factor of a fluid
    /// whose composition is changing.
    SurfaceRate {
        /// Positive for injection of the prescribed composition, negative for production.
        target_m3_per_day: f64,
        /// Which surface phase the target refers to for a producer.
        phase: SurfacePhase,
        bhp_limit_bar: f64,
    },
    /// No flow. The well keeps its completions and can be opened again by a later schedule event.
    ///
    /// This is a control rather than a removed well because schedule position and per-well
    /// cumulative production are indexed by well, and a well that disappears would renumber both.
    ShutIn,
}

/// Which surface stream a volumetric target refers to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfacePhase {
    Liquid,
    Vapour,
    /// Both hydrocarbon streams, summed. Water is not included. Rarely what anyone means, but
    /// unambiguous when it is.
    Total,
    /// Surface water, `moles * M_H2O / rho_w,surface`. Only with water.
    Water,
}

/// A well's surface volumetric rates at the accepted state [m³/day].
///
/// The phases are the engine's own separator products, not black-oil `Bo`/`Bg`/`Rs` quantities:
/// `liquid` is the stock-tank liquid and `vapour` is the separator gas. Signs follow the component
/// stream: positive injects, negative produces. `water` is present exactly when the case has a
/// water phase.
///
/// # The label is the engine's convention
///
/// The flash labels a single-phase surface stream by its own phase rule, which is pressure-blind
/// below a component's critical temperature. A pure CO2 injector can therefore report its stream
/// as separator **liquid**. Reporting keeps that convention rather than inventing a second one;
/// the names say "separator liquid/vapour" for exactly this reason.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WellSurfaceRates {
    pub liquid_m3_per_day: f64,
    pub vapour_m3_per_day: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_m3_per_day: Option<f64>,
}

impl WellSurfaceRates {
    /// A zero rate, retaining whether the case has water.
    pub fn zero(has_water: bool) -> Self {
        Self {
            liquid_m3_per_day: 0.0,
            vapour_m3_per_day: 0.0,
            water_m3_per_day: has_water.then_some(0.0),
        }
    }
}

/// A well's cumulative surface volume over accepted steps [m³], signed like
/// [`WellSurfaceRates`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct WellSurfaceVolumes {
    pub liquid_m3: f64,
    pub vapour_m3: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub water_m3: Option<f64>,
}

impl WellSurfaceVolumes {
    /// Zero volume, retaining whether the case has water.
    pub fn zero(has_water: bool) -> Self {
        Self {
            liquid_m3: 0.0,
            vapour_m3: 0.0,
            water_m3: has_water.then_some(0.0),
        }
    }

    /// The volume a rate contributes over `dt_days`.
    pub fn over_step(rate: &WellSurfaceRates, dt_days: f64) -> Self {
        Self {
            liquid_m3: rate.liquid_m3_per_day * dt_days,
            vapour_m3: rate.vapour_m3_per_day * dt_days,
            water_m3: rate.water_m3_per_day.map(|value| value * dt_days),
        }
    }

    /// Accumulate one accepted step of the signed net stream.
    pub fn add(&mut self, rate: &WellSurfaceRates, dt_days: f64) {
        self.liquid_m3 += rate.liquid_m3_per_day * dt_days;
        self.vapour_m3 += rate.vapour_m3_per_day * dt_days;
        self.water_m3 = match (self.water_m3, rate.water_m3_per_day) {
            (Some(total), Some(value)) => Some(total + value * dt_days),
            (None, None) => None,
            // A case's water phase does not appear or disappear mid-run, so a mismatch is a
            // caller error rather than a value to paper over.
            _ => None,
        };
    }

    /// Accumulate one accepted step of **gross production**, never reduced by injection.
    ///
    /// A well can reverse direction (a WAG well, or a schedule event), so the signed net total
    /// cannot be clipped back into a production total: producing 10 m³ and later injecting 4 m³
    /// must still report 10 m³ produced.
    pub fn add_production(&mut self, rate: &WellSurfaceRates, dt_days: f64) {
        self.liquid_m3 += (-rate.liquid_m3_per_day).max(0.0) * dt_days;
        self.vapour_m3 += (-rate.vapour_m3_per_day).max(0.0) * dt_days;
        self.water_m3 = match (self.water_m3, rate.water_m3_per_day) {
            (Some(total), Some(value)) => Some(total + (-value).max(0.0) * dt_days),
            (None, None) => None,
            _ => None,
        };
    }
}

/// What an injector injects.
#[derive(Clone, Debug, PartialEq)]
pub enum InjectedFluid {
    /// A hydrocarbon stream: `N` overall mole fractions, flashed at the connection pressure.
    Hydrocarbon(Vec<f64>),
    /// Water. Only in a case with water.
    Water,
}

/// One connection between a well and a cell.
#[derive(Clone, Debug, PartialEq)]
pub struct Completion {
    /// The connected cell.
    pub cell: usize,
    /// Geometric well index [m³·cP/(day·bar)] — Peaceman **without** mobility folded in.
    pub well_index: f64,
    /// Hydrostatic head from the datum down to this completion [bar]; `p_conn = bhp + head`.
    ///
    /// Positive for a completion below the datum. With gravity enabled these differ between
    /// completions, which is what makes a multi-completion well's connections see different
    /// connection pressures from one shared BHP.
    pub head_offset_bar: f64,
}

/// A compositional well: one or more completions sharing a single BHP.
#[derive(Clone, Debug, PartialEq)]
pub struct CompositionalWell {
    /// Stable identifier for reporting.
    pub id: String,
    /// Connections, in no particular order. At least one.
    pub completions: Vec<Completion>,
    pub control: WellControl,
    /// What the well injects. Required for an injector; see [`Self::injects`].
    pub injection: Option<InjectedFluid>,
}

impl WellControl {
    /// A molar or surface rate target: the controls that put a rate row and a BHP unknown into
    /// the Newton system.
    pub fn is_rate(&self) -> bool {
        matches!(self, Self::MolarRate { .. } | Self::SurfaceRate { .. })
    }

    /// A rate control's signed target and its BHP limit, or `None` for a BHP-controlled or
    /// shut-in well. A positive target injects.
    pub(super) fn rate_target_and_limit(&self) -> Option<(f64, f64)> {
        match self {
            Self::MolarRate {
                target_mol_per_day,
                bhp_limit_bar,
            } => Some((*target_mol_per_day, *bhp_limit_bar)),
            Self::SurfaceRate {
                target_m3_per_day,
                bhp_limit_bar,
                ..
            } => Some((*target_m3_per_day, *bhp_limit_bar)),
            Self::Bhp { .. } | Self::ShutIn => None,
        }
    }
}

impl CompositionalWell {
    /// A single-completion well, which is what most tests and the simplest cases need.
    pub fn single(
        id: impl Into<String>,
        cell: usize,
        well_index: f64,
        control: WellControl,
    ) -> Self {
        Self {
            id: id.into(),
            completions: vec![Completion {
                cell,
                well_index,
                head_offset_bar: 0.0,
            }],
            control,
            injection: None,
        }
    }

    /// Whether the well is an injector: a rate control's direction is the sign of its target, and
    /// any other well injects when it prescribes a stream. The direction does not follow the
    /// pressures, so a well past its shut-off closes instead of changing sides (#295).
    pub fn injects(&self) -> bool {
        match self.control.rate_target_and_limit() {
            Some((target, _)) => target > 0.0,
            None => self.injection.is_some(),
        }
    }

    /// True when this well has more than one connection, and therefore a wellbore in which fluid
    /// could mix if crossflow were permitted.
    pub fn is_multi_completion(&self) -> bool {
        self.completions.len() > 1
    }
}

/// Why a well source could not be evaluated.
#[derive(Clone, Debug, PartialEq)]
pub enum WellError {
    /// The flash of an injected or surface stream could not be differentiated.
    StreamDerivative(DerivativeError),
    /// The injection stream's flash failed.
    InjectionFlash(FlashError),
    /// The surface separation flash failed.
    SurfaceFlash(FlashError),
    /// A viscosity could not be evaluated.
    Transport(TransportError),
    /// An injector has no prescribed composition, or it is invalid.
    MissingInjectionComposition { well: String },
    /// The well index is negative or not finite.
    InvalidWellIndex { value: f64 },
    /// No AD instantiation exists for this component count.
    UnsupportedComponentCount { count: usize },
    /// A rate target cannot be reached at any BHP inside the admissible range.
    UnreachableRate {
        well: String,
        target: f64,
        achieved_at_limit: f64,
    },
    /// The surface conversion needs surface conditions the specification does not carry.
    SurfaceConditionsNotPinned,
    /// A water injector or a water-rate control in a case without water.
    NoWaterPhase { well: String },
    /// A completion would flow the wrong way for the well's overall direction.
    ///
    /// Rejected rather than clipped: the fluid re-entering the formation would be the wellbore
    /// mixture, which V1 does not model. See the module docs.
    Crossflow {
        well: String,
        completion: usize,
        cell: usize,
        potential_bar: f64,
    },
    /// A well has no completions.
    NoCompletions { well: String },
    /// A rate control whose target is zero or not finite.
    ///
    /// A zero rate is not a closed well: for a multiphase well a zero surface-liquid target could
    /// still flow gas or water. Closing a well is [`WellControl::ShutIn`] (#208).
    InvalidRateTarget { well: String, target: f64 },
}

impl core::fmt::Display for WellError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::StreamDerivative(e) => write!(f, "stream's flash derivatives failed: {e}"),
            Self::InjectionFlash(e) => write!(f, "injection stream's flash failed: {e}"),
            Self::SurfaceFlash(e) => write!(f, "surface separation flash failed: {e}"),
            Self::Transport(e) => write!(f, "{e}"),
            Self::MissingInjectionComposition { well } => {
                write!(f, "well {well} injects but has no prescribed composition")
            }
            Self::InvalidWellIndex { value } => {
                write!(f, "well index {value} is not finite and non-negative")
            }
            Self::UnsupportedComponentCount { count } => {
                write!(f, "no AD instantiation compiled for {count} components")
            }
            Self::UnreachableRate {
                well,
                target,
                achieved_at_limit,
            } => write!(
                f,
                "well {well}: a target of {target} cannot be reached; the BHP limit achieves \
                 {achieved_at_limit}"
            ),
            Self::SurfaceConditionsNotPinned => write!(
                f,
                "surface volumetric control needs pinned surface conditions on the specification"
            ),
            Self::Crossflow {
                well,
                completion,
                cell,
                potential_bar,
            } => write!(
                f,
                "well {well}: completion {completion} (cell {cell}) would cross-flow at a \
                 potential of {potential_bar} bar. Crossflow is outside V1 and is rejected \
                 rather than clipped, because the fluid re-entering the formation would be the \
                 wellbore mixture, which is not modelled"
            ),
            Self::NoCompletions { well } => write!(f, "well {well} has no completions"),
            Self::NoWaterPhase { well } => {
                write!(f, "well {well} needs a water phase, and the case has none")
            }
            Self::InvalidRateTarget { well, target } => write!(
                f,
                "well {well}: a rate target of {target} is not finite and nonzero; use the \
                 shut-in control to close a well"
            ),
        }
    }
}

/// A well's contribution to one cell, and its derivatives.
#[derive(Clone, Debug, PartialEq)]
pub struct WellSource {
    /// Component molar sources [mol/day]. Positive means entering the cell. With water, `N+1`
    /// entries, water last.
    pub component_moles_per_day: Vec<f64>,
    /// `d source_i / d u`, row-major `N x N`, `u = [p_bar, z_0..z_(N-2)]` of the connected cell;
    /// with water `N+1` square and `u` ends in `Sw`.
    pub cell_jacobian: Vec<Vec<f64>>,
    /// `d source_i / d bhp` [mol/day/bar], one entry per component.
    pub bhp_derivative: Vec<f64>,
    /// The BHP actually used [bar] — the target, or the limit when it bound.
    pub bhp_bar: f64,
    /// Total reservoir volumetric rate at connection conditions [m³/day], signed into the cell.
    pub reservoir_rate_m3_per_day: f64,
    /// True when a rate target was overridden by its BHP limit.
    pub on_bhp_limit: bool,
    /// The connected cell, so a caller placing sources into a grid does not have to track it.
    pub cell: usize,
    /// `p_cell - p_conn` [bar]. Positive draws from the formation.
    pub potential_bar: f64,
}

impl WellSource {
    /// Total molar rate into the cell [mol/day]. Negative for a producer.
    pub fn total_moles_per_day(&self) -> f64 {
        self.component_moles_per_day.iter().sum()
    }

    /// True when the well is producing, i.e. removing material.
    pub fn is_producing(&self) -> bool {
        self.total_moles_per_day() < 0.0
    }
}

/// The rate-control equation at one BHP, kept separate from the source it constrains.
///
/// This is the row a `StandardWell`-style solve needs: `achieved(rate) - target = 0`, with the
/// BHP as its unknown and derivatives to both the BHP and the connected cells' primaries. The
/// assembly eliminates the BHP locally rather than adding a global tail to the cell system; see
/// [`super::assembly`].
#[derive(Clone, Debug, PartialEq)]
pub struct RateConstraint {
    /// `achieved - target`, in the control's own unit [mol/day] or [m³/day].
    pub residual: f64,
    /// `d residual / d bhp`, in the same unit per bar.
    pub bhp_derivative: f64,
    /// `d residual / d u` for each completion's connected cell, `u` in the cell-block layout.
    pub cell_jacobian: Vec<(usize, Vec<f64>)>,
    /// Scale used to judge the constraint residual: `|target|`, floored at one.
    pub scale: f64,
    /// The achieved rate at this BHP, in the control's unit.
    pub achieved: f64,
}

/// A well evaluated at a given BHP under its control.
#[derive(Clone, Debug, PartialEq)]
pub struct WellEvaluation {
    /// The source terms at the BHP this evaluation selected.
    pub result: WellResult,
    /// The active rate equation, or `None` when the well is on BHP control — either because that
    /// is its declared control or because its rate target binds its BHP limit.
    pub constraint: Option<RateConstraint>,
    /// How far a rate-controlled well on its BHP limit delivers past its target, as a fraction of
    /// the target. Zero for a well that is not on its limit, or that falls short of its target. It
    /// decides a control, so it has no floor of one unit as [`RateConstraint::scale`] has.
    pub limit_surplus: f64,
}

/// Each well's plain BHP guess, in the caller's well order. A Newton solve improves on it first
/// ([`solved_bhp_guesses`]) and falls back to it when the solve from there fails (#275).
///
/// A BHP-controlled well starts at its target. A rate-controlled well starts halfway between its
/// BHP limit and the mean connection pressure: those are the two pressures its answer lies
/// between, so the midpoint is the least arbitrary guess that needs no history. It depends on the
/// wells and cells alone, which is what keeps a retry reproducible.
///
/// The midpoint uses the *mean* connection pressure, so for a multi-completion well it can lie
/// above a deeper completion's `p_cell - head`, where that completion cross-flows. Every guess is
/// therefore put on the flowing side of every completion by the same bound a Newton step gets
/// ([`super::newton::admissible_rate_bhp`]); one that already flows is unchanged. Without it a
/// feasible target failed at every timestep size, because each one starts from the same guess
/// (PR #214 review).
pub fn initial_bhp_guesses(
    wells: &[CompositionalWell],
    cells: &[CompositionalCellState],
) -> Vec<f64> {
    wells
        .iter()
        .map(|well| {
            let guess = control_bhp_guess(well, cells);
            super::newton::admissible_rate_bhp(well, cells, guess, guess)
        })
        .collect()
}

/// Most updates [`solved_bhp_guesses`] gives one well before it keeps the plain guess.
const MAX_START_UPDATES: usize = 10;

/// [`initial_bhp_guesses`], with each rate-controlled well's guess replaced by the BHP that meets
/// its target at these cells (#275).
///
/// The rate equation of one well at frozen cells has one unknown, so a few Newton updates solve it
/// at the cost of the well's own source terms. Each update is kept on the flowing side of every
/// completion by [`super::newton::admissible_rate_bhp`]. A well on its BHP limit has no rate
/// equation and keeps the plain guess, as does one whose equation cannot be evaluated or is not
/// met to `tolerance` of its scale: this is a starting point, so nothing here is an error.
///
/// The result depends on the wells and cells alone, so a restarted run starts from the same BHPs
/// as an uninterrupted one. `evaluations` must be of exactly `cells`.
pub(super) fn solved_bhp_guesses(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    wells: &[CompositionalWell],
    cells: &[CompositionalCellState],
    evaluations: &[CellEvaluation],
    tolerance: f64,
) -> Vec<f64> {
    let mut guesses = initial_bhp_guesses(wells, cells);
    for (guess, well) in guesses.iter_mut().zip(wells) {
        if well.control.is_rate()
            && let Some(solved) =
                solved_rate_bhp(spec, relperm, well, cells, evaluations, *guess, tolerance)
        {
            *guess = solved;
        }
    }
    guesses
}

/// The BHP at which `well` meets its rate target at frozen cells, starting from `guess`, or `None`
/// (see [`solved_bhp_guesses`]).
fn solved_rate_bhp(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well: &CompositionalWell,
    cells: &[CompositionalCellState],
    evaluations: &[CellEvaluation],
    guess: f64,
    tolerance: f64,
) -> Option<f64> {
    let (target, measure) = match &well.control {
        WellControl::MolarRate {
            target_mol_per_day, ..
        } => (*target_mol_per_day, RateMeasure::Molar),
        WellControl::SurfaceRate {
            target_m3_per_day,
            phase,
            ..
        } => (*target_m3_per_day, RateMeasure::Surface(*phase)),
        WellControl::Bhp { .. } | WellControl::ShutIn => return None,
    };
    // The first evaluation also decides the control: at the limit there is no equation to solve.
    let mut constraint = evaluate_well_control(spec, relperm, well, evaluations, guess)
        .ok()?
        .constraint?;
    let mut bhp = guess;
    for _ in 0..MAX_START_UPDATES {
        if constraint.residual.abs() <= tolerance * constraint.scale {
            return Some(bhp);
        }
        let stepped = bhp - constraint.residual / constraint.bhp_derivative;
        if !stepped.is_finite() {
            return None;
        }
        bhp = super::newton::admissible_rate_bhp(well, cells, bhp, stepped);
        constraint =
            rate_constraint_at_bhp(spec, relperm, well, evaluations, bhp, target, measure).ok()?;
    }
    (constraint.residual.abs() <= tolerance * constraint.scale).then_some(bhp)
}

fn control_bhp_guess(well: &CompositionalWell, cells: &[CompositionalCellState]) -> f64 {
    match &well.control {
        WellControl::Bhp { target_bar } => *target_bar,
        WellControl::MolarRate {
            target_mol_per_day,
            bhp_limit_bar,
        } => rate_initial_bhp(well, cells, *target_mol_per_day, *bhp_limit_bar),
        WellControl::SurfaceRate {
            target_m3_per_day,
            bhp_limit_bar,
            ..
        } => rate_initial_bhp(well, cells, *target_m3_per_day, *bhp_limit_bar),
        WellControl::ShutIn => 0.0,
    }
}

fn rate_initial_bhp(
    well: &CompositionalWell,
    cells: &[CompositionalCellState],
    target: f64,
    bhp_limit_bar: f64,
) -> f64 {
    let (lo, hi) = rate_bhp_interval(target, bhp_limit_bar);
    if !(lo < hi) {
        return bhp_limit_bar;
    }
    let mean_connection_pressure = if well.completions.is_empty() {
        0.5 * (lo + hi)
    } else {
        well.completions
            .iter()
            .map(|completion| cells[completion.cell].pressure_bar - completion.head_offset_bar)
            .sum::<f64>()
            / well.completions.len() as f64
    };
    let midpoint = 0.5 * (bhp_limit_bar + mean_connection_pressure);
    midpoint.clamp(lo, hi)
}

/// The admissible BHP interval for a rate target: the limit is a maximum for an injector and a
/// minimum for a producer.
pub(super) fn rate_bhp_interval(target: f64, bhp_limit_bar: f64) -> (f64, f64) {
    if target > 0.0 {
        (BHP_SEARCH_MIN_BAR, bhp_limit_bar.min(BHP_SEARCH_MAX_BAR))
    } else {
        (bhp_limit_bar.max(BHP_SEARCH_MIN_BAR), BHP_SEARCH_MAX_BAR)
    }
}

/// Refuse a rate target that has no direction.
///
/// The configuration boundary refuses these first (`compositional::api`); this keeps a well
/// built directly from [`WellControl`] from reaching the BHP bracket with a zero target, where the
/// bracket would treat it as a producer and the limit check as an injector.
fn check_rate_target(well: &CompositionalWell, target: f64) -> Result<(), WellError> {
    if target.is_finite() && target != 0.0 {
        Ok(())
    } else {
        Err(WellError::InvalidRateTarget {
            well: well.id.clone(),
            target,
        })
    }
}

/// Whether a rate target is close enough to the limit's capacity that the limit should control.
///
/// This is the hysteresis rule of black-oil injectors (`well_control.rs`'s `bhp_margin`): a well
/// stays on its BHP limit until the limit can deliver the target by a margin of 5% of that target.
/// Without the margin a well sitting exactly at capacity flips control mode on every Newton
/// iterate. Black-oil IMPES producers need no margin, because the solve carries the switch (#318).
///
/// The margin is 5% of the target itself, with no floor. Until #208 it was floored at one rate
/// unit, so a target below one m³/day or mol/day kept a well on its limit while the limit
/// delivered many times the target. The injector side is `target > 0`, the same test as
/// [`rate_bhp_interval`]; a zero target is refused before it reaches either.
pub(super) fn rate_limit_binds(achieved_at_limit: f64, target: f64) -> bool {
    limit_binds_within(0.05, achieved_at_limit, target)
}

/// Whether the limit delivers less than the target and `margin` of it.
fn limit_binds_within(margin: f64, achieved_at_limit: f64, target: f64) -> bool {
    let margin = margin * target.abs();
    if target > 0.0 {
        achieved_at_limit < target + margin
    } else {
        achieved_at_limit > target - margin
    }
}

/// Evaluate a well's source at a given BHP, ignoring its control.
///
/// Public because the rate-control solve drives it, and because a caller that wants to ask "what
/// would this well do at that pressure" should not have to construct a fake control to find out.
pub fn source_at_bhp(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well: &CompositionalWell,
    completion: &Completion,
    cell: &CellEvaluation,
    bhp_bar: f64,
) -> Result<WellSource, WellError> {
    if !completion.well_index.is_finite() || completion.well_index < 0.0 {
        return Err(WellError::InvalidWellIndex {
            value: completion.well_index,
        });
    }
    if matches!(well.injection, Some(InjectedFluid::Water)) && relperm.water().is_none() {
        return Err(WellError::NoWaterPhase {
            well: well.id.clone(),
        });
    }
    // Before the pressures are looked at, so that it does not depend on whether the well flows now.
    if well.injects() && well.injection.is_none() {
        return Err(WellError::MissingInjectionComposition {
            well: well.id.clone(),
        });
    }
    // Slots: the cell's block (`N`, or `N+1` with water), then BHP.
    macro_rules! sized {
        ($n:literal, $dry:literal, $wet:literal) => {
            if relperm.water().is_some() {
                source_ad::<$n, $wet>(spec, relperm, well, completion, cell, bhp_bar)
            } else {
                source_ad::<$n, $dry>(spec, relperm, well, completion, cell, bhp_bar)
            }
        };
    }
    match spec.component_count() {
        2 => sized!(2, 3, 4),
        3 => sized!(3, 4, 5),
        4 => sized!(4, 5, 6),
        5 => sized!(5, 6, 7),
        6 => sized!(6, 7, 8),
        7 => sized!(7, 8, 9),
        8 => sized!(8, 9, 10),
        9 => sized!(9, 10, 11),
        10 => sized!(10, 11, 12),
        count => Err(WellError::UnsupportedComponentCount { count }),
    }
}

/// Seed a flash-derivative row into the well's slot layout.
///
/// `N` is the component count and `M` the slot count (`N + 1`, or `N + 2` with water), so the row
/// occupies slots `0..N` and the `Sw` and BHP slots stay zero. Writing this over `M` alone is an
/// off-by-one that indexes a length-`N` row with `N + 1` and panics, which is how it was found.
fn seed_cell<const N: usize, const M: usize>(row: &[f64]) -> [f64; M] {
    let mut out = [0.0; M];
    if !row.is_empty() {
        out[0] = dpa_to_dbar(row[0]);
        out[1..N].copy_from_slice(&row[1..N]);
    }
    out
}

/// Seed the **pressure** derivative of the injected stream into the BHP slot.
///
/// The injected fluid is evaluated at `p_conn = bhp + head`, so its density, composition and
/// viscosity all move with the BHP and nothing else. Leaving that out would freeze the injected
/// stream's mobility and give a `dS/dbhp` that finite differences immediately disagree with.
fn seed_bhp<const N: usize, const M: usize>(row: &[f64]) -> [f64; M] {
    let mut out = [0.0; M];
    if !row.is_empty() {
        out[M - 1] = dpa_to_dbar(row[0]);
    }
    out
}

/// AD over the cell's block (`N` primaries, or `N+1` with water) and then `bhp`, in the last slot.
///
/// One evaluation gives both the cell block and the BHP column. Producing them separately is how a
/// BHP derivative ends up disagreeing with the cell derivative it shares every term with.
fn source_ad<const N: usize, const M: usize>(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well: &CompositionalWell,
    completion: &Completion,
    cell: &CellEvaluation,
    bhp_bar: f64,
) -> Result<WellSource, WellError> {
    let water = relperm.water();
    // Cell block size, and the BHP slot after it.
    let b = M - 1;
    debug_assert_eq!(b, N + usize::from(water.is_some()));
    let t = spec.reservoir_temperature_k();

    let mut p_deriv = [0.0; M];
    p_deriv[0] = 1.0;
    let p_cell = Ad::<M>::seeded(cell.pressure_bar, p_deriv);
    // The cell's water saturation in its slot, `N`; only read when there is water.
    let sw = water.map(|_| Ad::<M>::variable(cell.water_saturation, N));

    let mut bhp_deriv = [0.0; M];
    bhp_deriv[b] = 1.0;
    let bhp = Ad::<M>::seeded(bhp_bar, bhp_deriv);
    let p_conn = bhp + completion.head_offset_bar;
    let dp = p_cell - p_conn;

    // The rate has a corner at zero drawdown, where it is zero from either side. Its derivatives
    // there are the flowing side's, so a Newton step that stops on the corner sees the well (#291,
    // #295, *A well's shut-off* in `newton`).
    let injector = well.injects();

    let mut component_flux = vec![Ad::<M>::constant(0.0); b];
    let reservoir_rate;

    if injector && dp.value() <= 0.0 {
        // --- Injector: the prescribed stream, moving at the **perforation cell's** total
        // mobility.
        //
        // The composition and the molar density are the injected stream's: what enters the cell is
        // what the well was told to inject, evaluated at the connection pressure, and nothing
        // about the cell changes that. The *resistance* is the cell's, summed over whatever phases
        // it holds, because that is the rock the stream has to move through.
        //
        // This is the law OPM's `StandardWell` uses and C12 measured it. ResSim originally used
        // the injected stream's own mobility, on the reasoning that its saturations sum to one and
        // so the injectivity cannot vanish for the wrong reason. The total mobility of the cell
        // has that property too — it is a sum over the phases actually present — and it is what an
        // independent simulator does. The difference is not cosmetic: while the perforation cell
        // still holds decane, pure supercritical CO2 is about four times more mobile than the
        // mixture it is displacing, so injecting at the stream's own mobility over-injects by that
        // factor until the cell is swept. Against `flowexp_comp` on `1D_COMP` it showed up as a
        // 27% excess across the interval where the injector switches from rate to BHP control.
        let injection =
            well.injection
                .as_ref()
                .ok_or_else(|| WellError::MissingInjectionComposition {
                    well: well.id.clone(),
                })?;

        let mut lambda = Ad::<M>::constant(0.0);
        for liquid in [true, false] {
            let Some(phase) = cell_phase::<N, M>(spec, relperm, cell, liquid, sw)
                .map_err(WellError::Transport)?
            else {
                continue;
            };
            lambda = lambda + phase.mobility;
        }
        if let (Some(w), Some(sw)) = (water, sw) {
            lambda = lambda + w.relperm.kr_water(sw) / w.properties.viscosity_cp(p_cell);
        }

        // Positive into the cell. The composition carries a BHP derivative and no cell-primary
        // derivative; the mobility carries cell-primary derivatives and none in BHP. Both are
        // right, and keeping them separate is what makes an injector's Jacobian auditable.
        let q = (p_conn - p_cell) * lambda * completion.well_index;
        reservoir_rate = q.value();
        match injection {
            InjectedFluid::Hydrocarbon(z_inj) => {
                let p_conn_pa = bar_to_pa(p_conn.value());
                let inj_state =
                    flash(spec, p_conn_pa, t, z_inj, None).map_err(WellError::InjectionFlash)?;
                let inj_derivatives = flash_derivatives(spec, p_conn_pa, t, z_inj, &inj_state)
                    .map_err(WellError::StreamDerivative)?;
                let c_mixture = mixture_molar_density::<N, M>(&inj_state, &inj_derivatives);
                for (i, flux) in component_flux.iter_mut().take(N).enumerate() {
                    *flux = q * c_mixture * z_inj[i];
                }
            }
            InjectedFluid::Water => {
                let w = water.ok_or_else(|| WellError::NoWaterPhase {
                    well: well.id.clone(),
                })?;
                // At the connection pressure: the BHP derivative comes with it.
                component_flux[N] = q * w.properties.molar_density(p_conn);
            }
        }
    } else if !injector && dp.value() >= 0.0 {
        // --- Producer: the cell's own fluid.
        let mut total_rate = Ad::<M>::constant(0.0);
        for liquid in [true, false] {
            let Some(phase) = cell_phase::<N, M>(spec, relperm, cell, liquid, sw)
                .map_err(WellError::Transport)?
            else {
                continue;
            };
            let q = phase.mobility * dp * completion.well_index;
            total_rate = total_rate + q;
            for (i, flux) in component_flux.iter_mut().take(N).enumerate() {
                // Negative: production removes moles from the cell.
                *flux = *flux - q * phase.molar_density * phase.composition[i];
            }
        }
        if let (Some(w), Some(sw)) = (water, sw) {
            let props = &w.properties;
            let q =
                w.relperm.kr_water(sw) / props.viscosity_cp(p_cell) * dp * completion.well_index;
            total_rate = total_rate + q;
            component_flux[N] = component_flux[N] - q * props.molar_density(p_cell);
        }
        reservoir_rate = 0.0 - total_rate.value();
    } else {
        // Past its shut-off the well is closed: a producer whose cell is below the connection
        // pressure, or an injector whose cell is above it (#295). Flowing the other way would
        // invent a wellbore composition for the one and produce through the other.
        reservoir_rate = 0.0;
    }

    let mut cell_jacobian = vec![vec![0.0; b]; b];
    let mut bhp_derivative = vec![0.0; b];
    for (i, flux) in component_flux.iter().enumerate() {
        cell_jacobian[i].copy_from_slice(&flux.deriv()[..b]);
        bhp_derivative[i] = flux.d(b);
    }

    Ok(WellSource {
        component_moles_per_day: component_flux.iter().map(|f| f.value()).collect(),
        cell_jacobian,
        bhp_derivative,
        bhp_bar,
        reservoir_rate_m3_per_day: reservoir_rate,
        on_bhp_limit: false,
        cell: completion.cell,
        potential_bar: dp.value(),
    })
}

/// Mixture molar density `1 / v_mix` of a flashed stream, with its pressure derivative in the BHP
/// slot.
fn mixture_molar_density<const N: usize, const M: usize>(
    state: &FlashState,
    d: &FlashDerivatives,
) -> Ad<M> {
    match state.phase_state {
        PhaseState::SingleLiquid => Ad::<M>::seeded(
            state.liquid.as_ref().expect("liquid").molar_density,
            seed_bhp::<N, M>(&d.dliquid_molar_density),
        ),
        PhaseState::SingleVapour => Ad::<M>::seeded(
            state.vapour.as_ref().expect("vapour").molar_density,
            seed_bhp::<N, M>(&d.dvapour_molar_density),
        ),
        PhaseState::TwoPhase => {
            let cl = Ad::<M>::seeded(
                state.liquid.as_ref().expect("liquid").molar_density,
                seed_bhp::<N, M>(&d.dliquid_molar_density),
            );
            let cv = Ad::<M>::seeded(
                state.vapour.as_ref().expect("vapour").molar_density,
                seed_bhp::<N, M>(&d.dvapour_molar_density),
            );
            let beta = Ad::<M>::seeded(state.beta, seed_bhp::<N, M>(&d.dbeta));
            let one = Ad::<M>::constant(1.0);
            let v_mix = (one - beta) / cl + beta / cv;
            one / v_mix
        }
    }
}

/// The connected cell's phase properties as AD quantities over the well's slot layout.
struct CellPhase<const M: usize> {
    mobility: Ad<M>,
    molar_density: Ad<M>,
    composition: Vec<Ad<M>>,
}

/// Build one phase's mobility, molar density and composition in the connected cell, or `None` when
/// the phase is absent there. Derivatives land in the cell's primaries.
fn cell_phase<const N: usize, const M: usize>(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    cell: &CellEvaluation,
    liquid: bool,
    water_saturation: Option<Ad<M>>,
) -> Result<Option<CellPhase<M>>, TransportError> {
    let (state, d) = (&cell.flash, &cell.derivatives);
    let present = match (state.phase_state, liquid) {
        (PhaseState::TwoPhase, _) => true,
        (PhaseState::SingleLiquid, true) => true,
        (PhaseState::SingleVapour, false) => true,
        _ => false,
    };
    if !present {
        return Ok(None);
    }

    let props = if liquid {
        state.liquid.as_ref().expect("liquid")
    } else {
        state.vapour.as_ref().expect("vapour")
    };
    let (dc, dcomp) = if liquid {
        (&d.dliquid_molar_density, &d.dx)
    } else {
        (&d.dvapour_molar_density, &d.dy)
    };

    let molar_density = Ad::<M>::seeded(props.molar_density, seed_cell::<N, M>(dc));
    let composition: Vec<Ad<M>> = (0..N)
        .map(|c| {
            let value = if liquid { state.x[c] } else { state.y[c] };
            Ad::<M>::seeded(value, seed_cell::<N, M>(&dcomp[c]))
        })
        .collect();

    // Both curves are keyed on the **liquid** saturation, so one value serves both phases.
    let liquid_saturation = match state.phase_state {
        PhaseState::SingleLiquid => Ad::<M>::constant(1.0),
        PhaseState::SingleVapour => Ad::<M>::constant(0.0),
        PhaseState::TwoPhase => {
            let cl = Ad::<M>::seeded(
                state.liquid.as_ref().expect("liquid").molar_density,
                seed_cell::<N, M>(&d.dliquid_molar_density),
            );
            let cv = Ad::<M>::seeded(
                state.vapour.as_ref().expect("vapour").molar_density,
                seed_cell::<N, M>(&d.dvapour_molar_density),
            );
            let beta = Ad::<M>::seeded(state.beta, seed_cell::<N, M>(&d.dbeta));
            let one = Ad::<M>::constant(1.0);
            let v_mix = (one - beta) / cl + beta / cv;
            let s_v = (beta / cv) / v_mix;
            one - s_v
        }
    };

    let mu_pa_s = lbc_viscosity::<Ad<M>>(
        spec,
        spec.reservoir_temperature_k(),
        &composition,
        molar_density,
    )?;
    let kr = match (relperm.water(), water_saturation) {
        (Some(w), Some(sw)) => hydrocarbon_kr_with_water(w, sw, liquid_saturation, liquid),
        _ => relperm.kr(liquid_saturation, liquid),
    };
    let mobility = kr / (mu_pa_s / PA_S_PER_CP);

    Ok(Some(CellPhase {
        mobility,
        molar_density,
        composition,
    }))
}

/// Largest BHP considered when solving a rate target [bar].
pub(crate) const BHP_SEARCH_MAX_BAR: f64 = 2000.0;
/// Smallest BHP considered [bar].
pub(crate) const BHP_SEARCH_MIN_BAR: f64 = 1.0;
/// Bracketing tolerance on BHP [bar].
const BHP_SOLVE_TOLERANCE_BAR: f64 = 1e-9;

/// Every completion's contribution, plus the well-level totals.
#[derive(Clone, Debug, PartialEq)]
pub struct WellResult {
    /// One entry per completion, in the well's completion order.
    pub completions: Vec<WellSource>,
    /// The BHP used [bar] — shared by every completion.
    pub bhp_bar: f64,
    /// True when a rate target was overridden by its BHP limit.
    pub on_bhp_limit: bool,
}

impl WellResult {
    /// Total component molar rate into the reservoir [mol/day], summed over completions.
    pub fn total_component_moles_per_day(&self, component_count: usize) -> Vec<f64> {
        let mut out = vec![0.0; component_count];
        for source in &self.completions {
            for (i, q) in source.component_moles_per_day.iter().enumerate() {
                out[i] += q;
            }
        }
        out
    }

    /// Total molar rate into the reservoir [mol/day]. Negative for a producer.
    pub fn total_moles_per_day(&self) -> f64 {
        self.completions
            .iter()
            .map(|s| s.total_moles_per_day())
            .sum()
    }

    pub fn is_producing(&self) -> bool {
        self.total_moles_per_day() < 0.0
    }

    /// Place this well's sources into a per-cell source table.
    ///
    /// Additive, so several wells can contribute to one table and two completions of the same well
    /// in one cell accumulate rather than overwrite.
    pub fn add_to_sources(&self, sources: &mut [Vec<f64>]) {
        for source in &self.completions {
            for (i, q) in source.component_moles_per_day.iter().enumerate() {
                sources[source.cell][i] += q;
            }
        }
    }
}

/// Evaluate a well under its control at a given BHP guess.
///
/// A BHP-controlled well ignores the guess and uses its target. A rate-controlled well first asks
/// whether its limit can meet the target; if it cannot (within the control hysteresis), the well
/// is evaluated at the limit with no rate equation. Otherwise the source is evaluated at the
/// guess and returned with the rate row that the Newton system eliminates.
///
/// This runs **one or two** source evaluations per call, never a bisection. That is the C14
/// change: the rate equation is part of the Newton system, so the BHP is a Newton unknown rather
/// than something solved inside every Jacobian evaluation.
pub fn evaluate_well_control(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well: &CompositionalWell,
    cells: &[CellEvaluation],
    bhp_bar: f64,
) -> Result<WellEvaluation, WellError> {
    evaluate_well_control_keeping(spec, relperm, well, cells, bhp_bar, false)
}

/// [`evaluate_well_control`], where a well with `keep_target` set goes to its BHP limit only when
/// the limit falls short of the target, without the 5% switching margin (#313).
pub(super) fn evaluate_well_control_keeping(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well: &CompositionalWell,
    cells: &[CellEvaluation],
    bhp_bar: f64,
    keep_target: bool,
) -> Result<WellEvaluation, WellError> {
    match &well.control {
        WellControl::Bhp { target_bar } => Ok(WellEvaluation {
            result: well_source_at_bhp(spec, relperm, well, cells, *target_bar)?,
            constraint: None,
            limit_surplus: 0.0,
        }),
        WellControl::MolarRate {
            target_mol_per_day,
            bhp_limit_bar,
        } => evaluate_rate_control(
            spec,
            relperm,
            well,
            cells,
            *target_mol_per_day,
            *bhp_limit_bar,
            RateMeasure::Molar,
            bhp_bar,
            keep_target,
        ),
        WellControl::SurfaceRate {
            target_m3_per_day,
            phase,
            bhp_limit_bar,
        } => evaluate_rate_control(
            spec,
            relperm,
            well,
            cells,
            *target_m3_per_day,
            *bhp_limit_bar,
            RateMeasure::Surface(*phase),
            bhp_bar,
            keep_target,
        ),
        WellControl::ShutIn => Ok(WellEvaluation {
            result: WellResult {
                completions: Vec::new(),
                bhp_bar: 0.0,
                on_bhp_limit: false,
            },
            constraint: None,
            limit_surplus: 0.0,
        }),
    }
}

/// The rate equation at a BHP, with no limit check. Used by the control evaluation and by the
/// finite-difference contract test.
pub fn rate_constraint_at_bhp(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well: &CompositionalWell,
    cells: &[CellEvaluation],
    bhp_bar: f64,
    target: f64,
    measure: RateMeasure,
) -> Result<RateConstraint, WellError> {
    let result = well_source_at_bhp(spec, relperm, well, cells, bhp_bar)?;
    rate_constraint_from_result(spec, relperm, &well.id, &result, target, measure)
}

fn rate_constraint_from_result(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well_id: &str,
    result: &WellResult,
    target: f64,
    measure: RateMeasure,
) -> Result<RateConstraint, WellError> {
    let block = relperm.water().is_some() as usize + spec.component_count();
    let (achieved, gradient) = measure.value_and_gradient(spec, relperm, well_id, result)?;

    let mut by_cell: Vec<(usize, Vec<f64>)> = Vec::new();
    for completion in &result.completions {
        let entry = match by_cell
            .iter_mut()
            .find(|(cell, _)| *cell == completion.cell)
        {
            Some((_, row)) => row,
            None => {
                by_cell.push((completion.cell, vec![0.0; block]));
                &mut by_cell.last_mut().expect("just pushed").1
            }
        };
        for i in 0..block {
            let weight = gradient.get(i).copied().unwrap_or(0.0);
            if weight == 0.0 {
                continue;
            }
            for (v, value) in entry.iter_mut().enumerate() {
                *value += weight * completion.cell_jacobian[i][v];
            }
        }
    }

    let mut bhp_derivative = 0.0;
    for completion in &result.completions {
        for (i, weight) in gradient.iter().enumerate() {
            bhp_derivative += weight * completion.bhp_derivative[i];
        }
    }

    Ok(RateConstraint {
        residual: achieved - target,
        bhp_derivative,
        cell_jacobian: by_cell,
        scale: target.abs().max(1.0),
        achieved,
    })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum RateMeasure {
    /// Total component molar rate [mol/day].
    Molar,
    /// Surface volumetric rate in one phase [m³/day].
    Surface(SurfacePhase),
}

impl RateMeasure {
    fn value_and_gradient(
        self,
        spec: &FluidSpecification,
        relperm: &RelativePermeabilityModel,
        well_id: &str,
        result: &WellResult,
    ) -> Result<(f64, Vec<f64>), WellError> {
        let water = relperm.water();
        let width = spec.component_count() + usize::from(water.is_some());
        match self {
            Self::Molar => {
                let components = result.total_component_moles_per_day(width);
                Ok((components.iter().sum(), vec![1.0; width]))
            }
            Self::Surface(phase) => {
                let components = result.total_component_moles_per_day(width);
                surface_measure_with_gradient(spec, relperm, well_id, &components, phase)
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn evaluate_rate_control(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well: &CompositionalWell,
    cells: &[CellEvaluation],
    target: f64,
    bhp_limit_bar: f64,
    measure: RateMeasure,
    bhp_bar: f64,
    keep_target: bool,
) -> Result<WellEvaluation, WellError> {
    check_rate_target(well, target)?;
    let (lo, hi) = rate_bhp_interval(target, bhp_limit_bar);
    let limit_bhp = if target > 0.0 { hi } else { lo };

    let mut at_limit = well_source_at_bhp(spec, relperm, well, cells, limit_bhp)?;
    let (achieved_at_limit, _) = measure.value_and_gradient(spec, relperm, &well.id, &at_limit)?;
    let binds = if keep_target {
        limit_binds_within(0.0, achieved_at_limit, target)
    } else {
        rate_limit_binds(achieved_at_limit, target)
    };
    if lo >= hi || binds {
        // With no room between the limit and the search interval there is no rate to go back to.
        let past = (achieved_at_limit - target) * target.signum();
        let limit_surplus = if lo < hi {
            past.max(0.0) / target.abs()
        } else {
            0.0
        };
        at_limit.on_bhp_limit = true;
        for source in &mut at_limit.completions {
            source.on_bhp_limit = true;
        }
        return Ok(WellEvaluation {
            result: at_limit,
            constraint: None,
            limit_surplus,
        });
    }

    let bhp_bar = bhp_bar.clamp(lo, hi);
    let result = well_source_at_bhp(spec, relperm, well, cells, bhp_bar)?;
    let constraint =
        rate_constraint_from_result(spec, relperm, &well.id, &result, target, measure)?;
    Ok(WellEvaluation {
        result,
        constraint: Some(constraint),
        limit_surplus: 0.0,
    })
}

/// A surface-phase rate and its gradient with respect to the **signed** component mole rates.
fn surface_measure_with_gradient(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well_id: &str,
    components: &[f64],
    phase: SurfacePhase,
) -> Result<(f64, Vec<f64>), WellError> {
    let n = spec.component_count();
    let water = relperm.water();
    let width = n + usize::from(water.is_some());
    if components.len() != width {
        return Err(WellError::SurfaceConditionsNotPinned);
    }
    let mut gradient = vec![0.0; width];

    if phase == SurfacePhase::Water {
        let w = water.ok_or_else(|| WellError::NoWaterPhase {
            well: well_id.to_string(),
        })?;
        gradient[n] = w.properties.surface_volume_m3(1.0);
        return Ok((w.properties.surface_volume_m3(components[n]), gradient));
    }
    if spec.surface().is_none() {
        return Err(WellError::SurfaceConditionsNotPinned);
    }
    let total: f64 = components[..n].iter().sum();
    if total == 0.0 {
        return Ok((0.0, gradient));
    }
    let sign = if total < 0.0 { -1.0 } else { 1.0 };
    let stream: Vec<f64> = components[..n].iter().map(|m| sign * m).collect();
    let (volume, volume_gradient) = surface_volume_and_gradient(spec, well_id, &stream, phase)?;
    gradient[..n].copy_from_slice(&volume_gradient);
    Ok((sign * volume, gradient))
}

/// Surface volume of a non-negative component stream, and `d volume / d stream_i`.
fn surface_volume_and_gradient(
    spec: &FluidSpecification,
    well_id: &str,
    stream: &[f64],
    phase: SurfacePhase,
) -> Result<(f64, Vec<f64>), WellError> {
    let n = spec.component_count();
    let total: f64 = stream.iter().sum();
    if total == 0.0 {
        return Ok((0.0, vec![0.0; n]));
    }
    if spec.separator_stages().is_empty() {
        surface_volume_gradient_single_stage(spec, well_id, stream, phase)
    } else {
        // A liquid-cascade train chains several flashes. Its derivative is not needed by the
        // physical model, only by Newton's convergence rate, so a finite difference of the same
        // public separation is enough here and avoids duplicating the train's internals. The
        // single-stage case — every pinned fluid and every scenario — is analytic.
        let mut gradient = vec![0.0; n];
        let base = surface_volume_of_stream(spec, well_id, stream, phase)?;
        let step_scale = 1e-6 * total.max(1.0) / n as f64;
        for j in 0..n {
            let step = step_scale.max(1e-12 * stream[j].abs().max(1.0));
            let mut up = stream.to_vec();
            let mut down = stream.to_vec();
            up[j] += step;
            down[j] = (down[j] - step).max(0.0);
            let actual = up[j] - down[j];
            if actual == 0.0 {
                continue;
            }
            let upper = surface_volume_of_stream(spec, well_id, &up, phase)?;
            let lower = surface_volume_of_stream(spec, well_id, &down, phase)?;
            gradient[j] = (upper - lower) / actual;
        }
        let _ = base;
        Ok((base, gradient))
    }
}

fn surface_volume_of_stream(
    spec: &FluidSpecification,
    well_id: &str,
    stream: &[f64],
    phase: SurfacePhase,
) -> Result<f64, WellError> {
    let separated = surface_separation(spec, stream).map_err(WellError::Transport)?;
    match phase {
        SurfacePhase::Liquid => Ok(separated.liquid_volume),
        SurfacePhase::Vapour => Ok(separated.vapour_volume),
        SurfacePhase::Total => Ok(separated.liquid_volume + separated.vapour_volume),
        SurfacePhase::Water => Err(WellError::NoWaterPhase {
            well: well_id.to_string(),
        }),
    }
}

fn surface_volume_gradient_single_stage(
    spec: &FluidSpecification,
    well_id: &str,
    stream: &[f64],
    phase: SurfacePhase,
) -> Result<(f64, Vec<f64>), WellError> {
    let n = spec.component_count();
    let total: f64 = stream.iter().sum();
    let z: Vec<f64> = stream.iter().map(|m| m / total).collect();
    let surface = spec
        .surface()
        .ok_or(WellError::SurfaceConditionsNotPinned)?;
    let state = flash(spec, surface.pressure_pa, surface.temperature_k, &z, None)
        .map_err(WellError::SurfaceFlash)?;
    let derivatives =
        flash_derivatives(spec, surface.pressure_pa, surface.temperature_k, &z, &state)
            .map_err(WellError::StreamDerivative)?;

    let two_phase = state.phase_state == PhaseState::TwoPhase;
    let beta = match state.phase_state {
        PhaseState::SingleLiquid => 0.0,
        PhaseState::SingleVapour => 1.0,
        PhaseState::TwoPhase => state.beta,
    };

    let dbeta_dm = |j: usize| -> f64 {
        if !two_phase || derivatives.dbeta.is_empty() {
            return 0.0;
        }
        let mut value = 0.0;
        for (k, z_k) in z.iter().enumerate().take(n - 1) {
            let dz = if j == n - 1 {
                -z_k / total
            } else if j == k {
                (1.0 - z_k) / total
            } else {
                -z_k / total
            };
            value += derivatives.dbeta[1 + k] * dz;
        }
        value
    };

    let density_gradient = |j: usize, liquid: bool| -> f64 {
        let row = if liquid {
            &derivatives.dliquid_molar_density
        } else {
            &derivatives.dvapour_molar_density
        };
        if row.is_empty() {
            return 0.0;
        }
        let mut value = 0.0;
        for (k, z_k) in z.iter().enumerate().take(n - 1) {
            let dz = if j == n - 1 {
                -z_k / total
            } else if j == k {
                (1.0 - z_k) / total
            } else {
                -z_k / total
            };
            value += row[1 + k] * dz;
        }
        value
    };

    let mut volume = 0.0;
    let mut gradient = vec![0.0; n];
    for liquid in [true, false] {
        let included = match phase {
            SurfacePhase::Liquid => liquid,
            SurfacePhase::Vapour => !liquid,
            SurfacePhase::Total => true,
            SurfacePhase::Water => false,
        };
        if !included {
            continue;
        }
        let present = matches!(
            (state.phase_state, liquid),
            (PhaseState::TwoPhase, _)
                | (PhaseState::SingleLiquid, true)
                | (PhaseState::SingleVapour, false)
        );
        if !present {
            continue;
        }
        let props = if liquid {
            state.liquid.as_ref().expect("liquid")
        } else {
            state.vapour.as_ref().expect("vapour")
        };
        let phase_moles = total * if liquid { 1.0 - beta } else { beta };
        let phase_volume = phase_moles / props.molar_density;
        volume += phase_volume;

        for (j, value) in gradient.iter_mut().enumerate() {
            let dbeta = dbeta_dm(j);
            let d_moles = if liquid {
                1.0 - beta - total * dbeta
            } else {
                beta + total * dbeta
            };
            let d_rho = density_gradient(j, liquid);
            *value += d_moles / props.molar_density
                - phase_moles * d_rho / (props.molar_density * props.molar_density);
        }
    }
    let _ = well_id;
    Ok((volume, gradient))
}

/// Every completion at a given BHP, with crossflow rejected.
///
/// The well's overall direction is decided by the sum of the completions' potentials weighted by
/// their well indices — a well whose connections mostly draw is a producer — and any completion
/// flowing against that direction is [`WellError::Crossflow`]. A well none of whose completions
/// flows the way it is meant to ([`CompositionalWell::injects`]) is shut in instead.
pub fn well_source_at_bhp(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well: &CompositionalWell,
    cells: &[CellEvaluation],
    bhp_bar: f64,
) -> Result<WellResult, WellError> {
    #[cfg(test)]
    WELL_SOURCE_EVALUATIONS.with(|count| count.set(count.get() + 1));
    if well.completions.is_empty() {
        return Err(WellError::NoCompletions {
            well: well.id.clone(),
        });
    }

    let mut sources = Vec::with_capacity(well.completions.len());
    for completion in &well.completions {
        sources.push(source_at_bhp(
            spec,
            relperm,
            well,
            completion,
            &cells[completion.cell],
            bhp_bar,
        )?);
    }

    if well.is_multi_completion() {
        // Direction from the index-weighted potential: a completion with a larger well index has
        // more say in which way the well as a whole is flowing.
        let weighted: f64 = well
            .completions
            .iter()
            .zip(&sources)
            .map(|(c, s)| c.well_index * s.potential_bar)
            .sum();
        let producing = weighted > 0.0;

        for (index, (completion, source)) in well.completions.iter().zip(&sources).enumerate() {
            let against = if producing {
                source.potential_bar < 0.0
            } else {
                source.potential_bar > 0.0
            };
            if against {
                return Err(WellError::Crossflow {
                    well: well.id.clone(),
                    completion: index,
                    cell: completion.cell,
                    potential_bar: source.potential_bar,
                });
            }
        }
    }

    Ok(WellResult {
        completions: sources,
        bhp_bar,
        on_bhp_limit: false,
    })
}

/// Evaluate a well under its control, solving for BHP when the control is a rate.
pub fn well_source(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well: &CompositionalWell,
    cells: &[CellEvaluation],
) -> Result<WellResult, WellError> {
    match &well.control {
        WellControl::Bhp { target_bar } => {
            well_source_at_bhp(spec, relperm, well, cells, *target_bar)
        }
        WellControl::MolarRate {
            target_mol_per_day,
            bhp_limit_bar,
        } => solve_for_rate(
            spec,
            relperm,
            well,
            cells,
            *bhp_limit_bar,
            *target_mol_per_day,
            |result, _| Ok(result.total_moles_per_day()),
        ),
        WellControl::SurfaceRate {
            target_m3_per_day,
            phase,
            bhp_limit_bar,
        } => {
            let phase = *phase;
            solve_for_rate(
                spec,
                relperm,
                well,
                cells,
                *bhp_limit_bar,
                *target_m3_per_day,
                move |result, spec| surface_rate(spec, relperm, &well.id, result, phase),
            )
        }
        WellControl::ShutIn => Ok(WellResult {
            completions: Vec::new(),
            bhp_bar: 0.0,
            on_bhp_limit: false,
        }),
    }
}

/// Surface volumetric rate of a well's total stream [m³/day], signed as the stream is.
fn surface_rate(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well_id: &str,
    result: &WellResult,
    phase: SurfacePhase,
) -> Result<f64, WellError> {
    let n = spec.component_count();
    let water = relperm.water();
    let components = result.total_component_moles_per_day(n + usize::from(water.is_some()));
    if phase == SurfacePhase::Water {
        let w = water.ok_or_else(|| WellError::NoWaterPhase {
            well: well_id.to_string(),
        })?;
        return Ok(w.properties.surface_volume_m3(components[n]));
    }
    let rates = surface_rates_from_components(spec, relperm, &components)?;
    Ok(match phase {
        SurfacePhase::Liquid => rates.liquid_m3_per_day,
        SurfacePhase::Vapour => rates.vapour_m3_per_day,
        SurfacePhase::Total => rates.liquid_m3_per_day + rates.vapour_m3_per_day,
        SurfacePhase::Water => 0.0,
    })
}

/// Surface volumetric rates of one well's component stream [m³/day].
///
/// This is the single conversion the rate controls and reporting share. `components` is the sum
/// over completions, signed: positive injects, negative produces. The separator works on a
/// non-negative stream, so a producer's is negated and the sign reapplied afterwards; water is
/// metered separately and never enters the hydrocarbon flash.
pub(crate) fn surface_rates_from_components(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    components: &[f64],
) -> Result<WellSurfaceRates, WellError> {
    let n = spec.component_count();
    let water = relperm.water();
    let width = n + usize::from(water.is_some());
    if components.len() != width {
        return Err(WellError::SurfaceConditionsNotPinned);
    }
    let water_rate = water.map(|w| w.properties.surface_volume_m3(components[n]));
    if spec.surface().is_none() {
        return Err(WellError::SurfaceConditionsNotPinned);
    }

    // The hydrocarbon stream only: water does not enter the separator flash.
    let hydrocarbons = &components[..n];
    let total: f64 = hydrocarbons.iter().sum();
    if total == 0.0 {
        return Ok(WellSurfaceRates {
            liquid_m3_per_day: 0.0,
            vapour_m3_per_day: 0.0,
            water_m3_per_day: water_rate,
        });
    }
    // The separation works on a non-negative stream, so a producer's is negated and the sign
    // reapplied afterwards. Flashing a negative composition would be flashing nothing.
    //
    // The stream flashed here is the **sum over completions**, which is the wellbore mixture as
    // far as surface reporting is concerned. That much mixing is just addition; what V1 does not
    // model is a mixture flowing back *into* the formation, which is why crossflow is rejected.
    let sign = if total < 0.0 { -1.0 } else { 1.0 };
    let stream: Vec<f64> = hydrocarbons.iter().map(|m| sign * m).collect();
    let separated = surface_separation(spec, &stream).map_err(WellError::Transport)?;
    Ok(WellSurfaceRates {
        liquid_m3_per_day: sign * separated.liquid_volume,
        vapour_m3_per_day: sign * separated.vapour_volume,
        water_m3_per_day: water_rate,
    })
}

/// Solve for the BHP that achieves `target` under `measure`, applying the BHP limit.
///
/// `measure` is monotone in BHP — raising the BHP reduces production and increases injection — so a
/// bracketed bisection is unconditionally safe here. Bisection rather than Newton because
/// `measure` may be a surface rate, whose derivative would require differentiating a second flash,
/// and because a well control solve is not where the run's time goes.
fn solve_for_rate<F>(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well: &CompositionalWell,
    cells: &[CellEvaluation],
    bhp_limit_bar: f64,
    target: f64,
    measure: F,
) -> Result<WellResult, WellError>
where
    F: Fn(&WellResult, &FluidSpecification) -> Result<f64, WellError>,
{
    check_rate_target(well, target)?;
    let injecting = target > 0.0;

    // The limit is a maximum for an injector and a minimum for a producer, so it is one end of the
    // search interval and the "hardest achievable" point.
    let (mut lo, mut hi) = rate_bhp_interval(target, bhp_limit_bar);
    if lo >= hi {
        let mut at_limit = well_source_at_bhp(spec, relperm, well, cells, bhp_limit_bar)?;
        at_limit.on_bhp_limit = true;
        return Ok(at_limit);
    }

    // At the limit the well is working as hard as it is allowed to.
    let limit_bhp = if injecting { hi } else { lo };
    let mut at_limit = well_source_at_bhp(spec, relperm, well, cells, limit_bhp)?;
    let achieved_at_limit = measure(&at_limit, spec)?;

    if rate_limit_binds(achieved_at_limit, target) {
        // The target is beyond what the limit allows: revert to BHP control at the limit and
        // report what was achieved, rather than pretending the target was met.
        at_limit.on_bhp_limit = true;
        return Ok(at_limit);
    }

    for _ in 0..200 {
        let mid = 0.5 * (lo + hi);
        let result = well_source_at_bhp(spec, relperm, well, cells, mid)?;
        let value = measure(&result, spec)?;

        if hi - lo < BHP_SOLVE_TOLERANCE_BAR {
            return Ok(result);
        }
        // `measure` increases with BHP for an injector and decreases for a producer.
        let too_little = if injecting {
            value < target
        } else {
            value > target
        };
        if too_little {
            if injecting {
                lo = mid;
            } else {
                hi = mid;
            }
        } else if injecting {
            hi = mid;
        } else {
            lo = mid;
        }
    }

    well_source_at_bhp(spec, relperm, well, cells, 0.5 * (lo + hi))
}
