//! Newton solve and the trial-update policy (compositional plan, C10).
//!
//! # The linear solve
//!
//! Each iteration solves the row-scaled block-sparse system on the route [`LinearOptions`] names
//! (see [`super::linear`]): by default sparse LU on small systems and FGMRES with the
//! compositional CPR preconditioner on large ones, or either explicitly, or the dense LU oracle
//! the plan asked C10 to start with. Every iteration's
//! [`LinearSolveReport`] is kept in [`NewtonReport::linear_history`], measured identically on
//! every route, so a direct-vs-iterative comparison reads the same observables from both.
//!
//! # The update policy
//!
//! Newton gives a direction; the state has a domain. Pressure must stay positive and the overall
//! composition must stay on the simplex, **including its dependent coordinate**:
//!
//! ```text
//! z_(N-1) = 1 - sum(z_0..z_(N-2))     so    dz_(N-1) = -sum(dz_0..dz_(N-2))
//! ```
//!
//! so a step that leaves every independent coordinate non-negative can still drive the dependent
//! one below zero. The fraction-to-boundary bound below includes it, which is the plan's explicit
//! requirement and is easy to miss because the dependent coordinate has no column to inspect.
//!
//! **One scale factor for the whole step.** A per-cell factor would shorten some cells' steps and
//! not others, which changes the Newton *direction* rather than its length — and a changed
//! direction is no longer the direction the Jacobian was computed for. Taking the global minimum
//! keeps the direction exactly and only shortens the step.
//!
//! Nothing is clamped or renormalized after the step. That is the same requirement stated
//! differently: clamping one coordinate of a computed direction produces a step nobody solved for.
//! The one change to the direction is made before the bound, on a coordinate at exactly zero, and
//! only to a part the bound already judges numerically zero (see *A component at exactly zero*).
//! The one change to where a step starts is made at roundoff, below.
//!
//! The one reading at roundoff (#159): when the independent coordinates sum to one, the dependent
//! component is absent, and a step that is analytically zero for it can still round the large
//! independent coordinates so their sum lands an ulp above one. `1 - sum` within that roundoff
//! band reads as zero (see `CompositionalCellState::dependent_z`).
//!
//! The band bounds one step's rounding, though, and a stored state already carries the rounding
//! of every step before it: steps that are analytically zero for the dependent component walk its
//! value, and from the band's edge the next one's rounding lands past it (#174). So each trial
//! starts from the composition the cell reads as. Where `1 - sum` lies within the band, of either
//! sign, its value is moved into the largest independent coordinate before a step that changes
//! the composition is added, a change of a few ulps that leaves the sum one as nearly as one
//! rounding allows; the trial then carries one step's rounding, not all of them. An absent
//! dependent (`1 - sum` below zero) always starts from zero, the value the solver read, so growth
//! from that face is not spent on the stored rounding. A present one starts from zero unless that
//! trial's dependent would fall below its band; then the step starts from the stored value, which
//! the step bound measured a depletion against, and takes the trial it took before #174. Preferring
//! the anchored trial is what keeps the rounding from walking. Three values are kept as stored: a
//! cell whose step leaves its composition unchanged adds no rounding to it, nor does a step whose
//! ordinary trial leaves a present `1 - sum` exactly where it was (a value that does not move
//! cannot walk), and with one independent coordinate a positive `1 - z` is exact and is the
//! composition. A cell whose
//! `1 - sum` is outside the band, which is every cell with a resolvable dependent component, steps
//! by exactly `tau * d`, bit for bit, and so does every cell that is not re-anchored. The accepted
//! state is never changed; only the trial built from it is.
//!
//! # Water saturation (V1b, #46)
//!
//! With water, `Sw` is bounded the same way: it may not go negative, and it may not reach one,
//! because a cell with no hydrocarbon pore volume is outside the model (see [`super::water`]).
//! Both bounds join the same single fraction-to-boundary factor.
//!
//! The upper bound is the one whose margin can round away (#179): just below one, `Sw` plus 99%
//! of its distance to one rounds to exactly one. There the bound aims at the point from which a
//! sum rounds to one rather than at one itself, so the trial lands on a representable value below
//! one. That check runs at the scale the step will take, after every other bound (the step's cap
//! at one, the other cells and the wells), so a trial admissible at that scale keeps it, bit for
//! bit, and only one that would round to exactly one is shortened.
//!
//! Every face's margin can also round away when the scale itself falls below the normal f64 range
//! (#200): the scale is then a small multiple of the smallest positive f64, and its rounding
//! takes the whole 1%. After the water check, a scale in that range has each cell's trial
//! evaluated as the step forms it, and is halved until every trial is admissible
//! ([`rounded_trial_bound`]). A scale in the normal range is not touched, bit for bit.
//!
//! # A component at exactly zero
//!
//! An absent component must be able to become present — a well can inject it. So a positive
//! direction on a zero coordinate is unconstrained, and only a **negative** one is a problem,
//! because there is nothing there to remove. That case is reported as a named admissibility
//! failure rather than quietly clamped, because a materially negative direction on an empty
//! component means the residual for that component was not what it should have been.
//!
//! A negative direction no larger than [`ZERO_COMPONENT_DIRECTION_TOLERANCE`] is numerically zero,
//! and the step treats it as zero (#170): `step_direction` sets it to zero before the bound, so the
//! bound and the step agree. Applying it instead would land the trial at `tau * d < 0`, which
//! `commit` rejects whatever `tau` and whatever `dt`. The same holds for `Sw = 0`. For an absent
//! dependent component the direction is `-sum(dz)`, so the cell's positive independent entries are
//! scaled down together until that sum is zero; no entry changes sign and no bound gets tighter.
//! A direction that meets none of these is used bit for bit.
//!
//! # A rate-controlled well's BHP (#163, #175)
//!
//! A rate-controlled well's BHP is a Newton unknown, eliminated from the linear system and
//! recovered afterwards from its rate row. It has two edges, and they are handled differently
//! because crossing them means different things.
//!
//! **The BHP limit is a change of control.** Past it the well is no longer the rate-controlled
//! well the Jacobian describes, so the step stops where the BHP reaches the limit, and the BHP
//! lands **on** it: no [`FRACTION_TO_BOUNDARY`] margin, because the limit is a pressure the well
//! runs at, not a degenerate state. Stopping 1% short let a well that the linearization kept
//! pushing outward creep onto its limit, each step 1% of the remaining gap, until the gap rounded
//! to zero and the bound collapsed (#175). A well already on its limit whose update still points
//! past it is held there, on BHP control at the limit, and the direction is solved again, so the
//! cells step with the well as it will run. The next assembly decides the control afresh from
//! the stepped cells, as it always does.
//!
//! **The completions' connection pressures are the edge of the well model, not of the control.**
//! A producer flows from every completion only below its lowest connection pressure, an injector
//! into every completion only above its highest. Past that edge a single completion carries no
//! flow, so the rate row's `d(rate)/d(bhp)` is exactly zero and cannot be eliminated (#163), and a
//! multi-completion well crossflows, which the well model rejects. Nothing about the cells'
//! direction is wrong there, only the nonlinear BHP update overshot, so the cells keep their step
//! and the stepped BHP alone is put [`FRACTION_TO_BOUNDARY`] of the way from where it was to the
//! edge ([`admissible_rate_bhp`]); the next iteration's linearization corrects it.
//!
//! What is unchanged is defined by which bounds activate. The old well bound limited the step 99%
//! of the way to *three* BHPs: the control limit and both ends of the absolute search interval
//! (`BHP_SEARCH_MIN_BAR`, `BHP_SEARCH_MAX_BAR`). An iteration on which none of those was active
//! (at its cell-limited scale, the step took no rate-controlled BHP 99% or more of the way to any
//! of them) and on which the stepped BHP flows at every completion is the iteration it was before
//! #163/#175: the same scale and the same BHP, bit for bit. Where the old bound was active at the
//! control limit, the step now lands on the limit, a scale `1 / 0.99` longer, or the well is held
//! and the direction re-solved. Where it was active at a search end, the cells now take their
//! whole step and only the BHP is clamped: a producer moving from 1999 to 2001 bar was scaled to
//! 0.495 and is now not scaled at all. Where the BHP would have crossed a completion, it is now
//! clipped. From that iteration on the Newton path is a different one. Both paths converge to the
//! Newton tolerance, which bounds each one's scaled residual and nothing else: how far a pressure,
//! a water cut or any other output moves between them is a separate measurement (SPE5's, in
//! `docs/SPE5_VALIDATION.md`). A run is bit-identical only if no iteration of it activated any of
//! these bounds.
//!
//! # A well's shut-off (#291, #295)
//!
//! A producer held at a BHP stops flowing when its cell falls to the connection pressure
//! `bhp + head`. The rate has a corner there: below it the rate and all its derivatives are zero.
//! A step that draws the cell down to the BHP can land just below the corner, where the next
//! linearization sees no well and the withdrawn moles send the pressure far back up. Newton then
//! alternated between the two sides until its budget ran out.
//!
//! So once a step has taken a well's cell back above its shut-off, a later step in the same solve
//! that would do it again is shortened to land the cell **on** the shut-off. The source there has
//! the flowing side's derivatives ([`super::wells`]), so the next iteration sees the well. If the
//! cell belongs below, that iteration takes it there and the well stays shut off.
//!
//! A well with several completions has reopened where the last one it is shut off from does, and a
//! stop that would leave any well flowing from one completion and shut off from another is passed
//! over ([`shut_off_stop`]). Nothing here keeps a well out of crossflow when the whole step takes
//! only some of its cells across their edges, in either direction: that is still rejected.
//!
//! An injector is the mirror image: it stops flowing when its cell rises to the connection
//! pressure, and the same rule lands the cell on it from above. It differs in two things: the first
//! crossing, and what happens when many wells open in one step.
//!
//! A producer's first crossing is left alone because some solves need the jump. Oil cells near
//! their bubble point that are stopped on the first one flip between liquid and two-phase instead
//! of converging. It also keeps every solve that never crosses twice on the path it took before
//! #291, bit for bit, unless an iterate lands on zero drawdown exactly. An injector's is stopped
//! like any other: `comp_newton_injector_shut_off_survey` has solves that fail without it, and none
//! with one completion that need the jump.
//!
//! Stopping at every injector's first crossing would cost an iteration for each one that opens, and
//! about 17 of them would use up the budget. So the first stop of a solve is at the first injector
//! to open, and a later one is at the last. Stopping at the last from the start fails more often
//! for two injectors whose BHPs are far apart (`comp_newton_staggered_injector_survey` and the
//! survey above).

use crate::fluid::specification::FluidSpecification;

use super::accumulation::{CellEvaluation, evaluate_cell};
use super::assembly::{AssemblyError, AssemblyResult, Face, assemble_keeping_targets};
use super::layout::{CellPrimary, CompositionalLayout};
use super::linear::{self, LinearFailure, LinearOptions, LinearSolveReport};
use super::relperm::RelativePermeabilityModel;
use super::state::{CompositionalCellState, CompositionalState, RockView, StateError, TrialState};
use super::wells::{
    CompositionalWell, WellControl, initial_bhp_guesses, rate_bhp_interval, solved_bhp_guesses,
};

/// How close to the domain boundary a step is allowed to land.
///
/// A step that lands exactly on `z_i = 0` puts the next flash on the boundary of its own domain,
/// where the stability test has the least to work with. Stopping just short costs one more Newton
/// iteration and avoids evaluating thermodynamics at a degenerate composition.
pub const FRACTION_TO_BOUNDARY: f64 = 0.99;

/// Below this, a direction on an exactly-zero component counts as numerically zero rather than as
/// an attempt to remove material that is not there.
pub const ZERO_COMPONENT_DIRECTION_TOLERANCE: f64 = 1e-12;

/// Why a Newton solve did not produce an accepted state.
#[derive(Clone, Debug, PartialEq)]
pub enum NewtonError {
    /// Assembly failed — typically a flash that could not converge at some cell's primaries.
    Assembly(AssemblyError),
    /// The linear solve produced no usable correction.
    Linear(LinearFailure),
    /// The iteration budget ran out with the residual still above tolerance.
    NotConverged {
        iterations: usize,
        scaled_residual: f64,
    },
    /// A trial state was inadmissible in a way the step bound cannot fix.
    Inadmissible { cell: usize, reason: &'static str },
    /// The fraction-to-boundary bound was zero, so no admissible step exists. `site` is the cell
    /// whose bound reached zero, or `None` when no domain bound did (only the test-only step
    /// damping can do that).
    StepBoundCollapsed { site: Option<CollapsedBoundSite> },
    /// The direction wants to remove material from a component that has none.
    NegativeDirectionOnAbsentComponent {
        cell: usize,
        component: usize,
        direction: f64,
    },
    /// The trial could not be committed.
    State(StateError),
}

impl core::fmt::Display for NewtonError {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        match self {
            Self::Assembly(e) => write!(f, "assembly failed: {e}"),
            Self::Linear(e) => write!(f, "{e}"),
            Self::NotConverged {
                iterations,
                scaled_residual,
            } => write!(
                f,
                "Newton did not converge in {iterations} iterations \
                 (scaled residual {scaled_residual:e})"
            ),
            Self::Inadmissible { cell, reason } => {
                write!(f, "cell {cell}: trial state is inadmissible: {reason}")
            }
            Self::StepBoundCollapsed { site } => {
                if let Some(CollapsedBoundSite::Cell(cell)) = site {
                    write!(f, "cell {cell}: ")?;
                }
                write!(
                    f,
                    "the step bound collapsed to zero; no admissible step exists"
                )
            }
            Self::NegativeDirectionOnAbsentComponent {
                cell,
                component,
                direction,
            } => write!(
                f,
                "cell {cell}: the Newton direction removes {direction:e} from component \
                 {component}, which holds nothing"
            ),
            Self::State(e) => write!(f, "{e}"),
        }
    }
}

/// Where a collapsed step bound was set, as [`NewtonError::StepBoundCollapsed`] reports it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CollapsedBoundSite {
    /// A cell, by its index.
    Cell(usize),
}

/// What set a fraction-to-boundary step bound.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StepBoundSite {
    /// A cell's pressure, composition or water saturation.
    Cell(usize),
}

/// A fraction-to-boundary bound and the site that set it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct StepBound {
    /// The largest admissible step fraction, in `[0, 1]`.
    pub(super) tau: f64,
    /// The first site whose bound is `tau`, or `None` when nothing bounded the step below one.
    pub(super) site: Option<StepBoundSite>,
}

impl StepBound {
    const UNBOUNDED: Self = Self {
        tau: 1.0,
        site: None,
    };

    /// Tighten the bound to `tau` when that is smaller. A NaN `tau` leaves it unchanged, as
    /// `f64::min` would.
    fn limit(&mut self, tau: f64, site: StepBoundSite) {
        if tau < self.tau {
            self.tau = tau;
            self.site = Some(site);
        }
    }

    /// The tighter of two bounds; `self` on a tie.
    fn min(self, other: Self) -> Self {
        if other.tau < self.tau { other } else { self }
    }

    fn clamped(self) -> Self {
        Self {
            tau: self.tau.clamp(0.0, 1.0),
            site: self.site,
        }
    }
}

/// One trial evaluated by the test-only backtracking line search (#116).
#[derive(Clone, Debug, PartialEq)]
pub struct LineSearchTrial {
    /// Step fraction of the Newton direction this trial evaluated.
    pub tau: f64,
    /// Scaled residual at the trial, or `None` when the trial could not be assembled.
    pub scaled_residual: Option<f64>,
    /// Cells whose flashed phase state differs from the current iterate's assembly.
    pub phase_changes: Vec<usize>,
    /// Whether this trial met the decrease test and was taken.
    pub accepted: bool,
}

/// The current iterate and direction when the experimental line search runs out of trials.
#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub(super) struct FailedLineSearch {
    pub(super) current: CompositionalState,
    direction: Vec<f64>,
    tau_bound: f64,
}

#[cfg(test)]
impl FailedLineSearch {
    /// Reconstruct a diagnostic trial from the same iterate and direction as the search.
    pub(super) fn trial_at(&self, layout: &CompositionalLayout, tau: f64) -> CompositionalState {
        assert!((0.0..=self.tau_bound).contains(&tau));
        apply_step(layout, &self.current, &self.direction, tau)
            .commit()
            .expect("admissible line-search diagnostic trial")
    }
}

/// What a Newton solve did, whether or not it succeeded.
#[derive(Clone, Debug, PartialEq)]
pub struct NewtonReport {
    pub iterations: usize,
    /// The BHP each well started the solve at, in the order the wells were given.
    pub starting_well_bhp: Vec<f64>,
    /// Scaled residual norm after each iteration, so a stall is visible as a shape rather than a
    /// single number.
    pub residual_history: Vec<f64>,
    /// Step scale factor applied at each iteration. Persistent values below one mean the update is
    /// being held back by the domain, not by the physics.
    pub step_scale_history: Vec<f64>,
    /// One entry per iteration that evaluated a step: the test-only line search's trials, in
    /// order. Empty in production builds and when the line search is off.
    pub line_search_history: Vec<Vec<LineSearchTrial>>,
    #[cfg(test)]
    pub(super) failed_line_search: Option<FailedLineSearch>,
    /// Smallest linear pivot seen, across iterations. Only the dense route exposes its pivots;
    /// on the others this stays infinite.
    pub min_pivot: f64,
    /// One report per linear solve, in iteration order.
    pub linear_history: Vec<LinearSolveReport>,
    /// Every cell's evaluation at the accepted state, from the assembly that accepted it. Empty
    /// when the solve failed. [`super::timestep::CompositionalRun`] moves it out on commit, so a
    /// step report does not carry it.
    pub accepted_evaluations: Vec<CellEvaluation>,
    /// Each well's component rate [mol/day] at the **accepted** state, in the order the wells were
    /// given.
    ///
    /// The rate a well actually ran at is a result of the solve, not an input to it. Accumulating
    /// production from a rate evaluated before the step — or re-evaluated after it — is off by
    /// however much the rate moved during the step, which for a BHP well against a pressurizing
    /// cell is not small.
    pub accepted_well_rates: Vec<Vec<f64>>,
    /// Each well's BHP at the accepted state, in the order the wells were given.
    pub accepted_well_bhp: Vec<f64>,
    /// Whether each rate-controlled well ran at its BHP limit in the accepted solve, in the order
    /// the wells were given. Always `false` for a BHP-controlled or shut-in well.
    pub accepted_well_on_bhp_limit: Vec<bool>,
    /// How far each well on its BHP limit in the accepted solve delivers past its rate target, as a
    /// fraction of it. Above the tolerance only when no solution on the target was found (#313).
    pub accepted_limit_surplus: Vec<f64>,
    /// The continuations tried to put wells on their limits back on their targets, in order (#313).
    /// [`Self::iterations`] counts their work and the `accepted_*` fields are from the last accepted
    /// one. The histories above are the step's own solve alone, so a rejected continuation cannot
    /// be read as its outcome.
    pub continuations: Vec<ContinuationReport>,
}

/// One continuation of a converged solve ([`NewtonReport::continuations`]).
#[derive(Clone, Debug, PartialEq)]
pub struct ContinuationReport {
    /// The wells held to their targets, by index.
    pub held_to_target: Vec<usize>,
    /// Whether it converged, and so replaced the answer it started from.
    pub accepted: bool,
    /// Its own histories and iteration count. Its accepted results are moved to the step's report.
    pub report: NewtonReport,
}

/// Convergence and iteration settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct NewtonOptions {
    /// Scaled residual below which the step is accepted; see
    /// [`AssemblyResult::scaled_residual_norm`] for what it counts.
    pub tolerance: f64,
    pub max_iterations: usize,
    /// Which linear solve each iteration uses, and its settings.
    pub linear: LinearOptions,
    /// Where a rate-controlled well's BHP unknown starts.
    pub well_bhp_start: WellBhpStart,
}

/// The first BHP a Newton solve gives a rate-controlled well.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WellBhpStart {
    /// The control's own guess ([`super::wells::initial_bhp_guesses`]), independent of history,
    /// so a retry starts where a fresh step does. The timestep loop falls back to it when a solve
    /// from [`Self::SolvedRate`] fails.
    ControlGuess,
    /// The BHP that meets the well's target at the starting cells
    /// ([`super::wells::solved_bhp_guesses`]), or the control's guess where that has no answer.
    /// Also independent of history. The default (#275).
    #[default]
    SolvedRate,
    /// The BHP the well was last accepted at ([`NewtonProblem::accepted_well_bhp`]), when one is
    /// known and finite; the control's guess otherwise. A BHP-controlled or shut-in well always
    /// starts at its control's value. Experimental (#116): it lets a step whose cells are already
    /// converged start without the well correction that can push a near-critical cell across its
    /// phase switch.
    LastAccepted,
}

impl Default for NewtonOptions {
    fn default() -> Self {
        Self {
            // Derived from C8's scaling rather than borrowed: a row is divided by its component's
            // own previous inventory, so this is "every component's mole balance closes to one
            // part in 1e8 of what that component holds". Deliberately not a black-oil number.
            tolerance: 1e-8,
            max_iterations: 20,
            linear: LinearOptions::default(),
            well_bhp_start: WellBhpStart::default(),
        }
    }
}

/// Everything a Newton solve needs that does not change during it.
pub struct NewtonProblem<'a> {
    pub spec: &'a FluidSpecification,
    pub layout: &'a CompositionalLayout,
    pub rock: RockView<'a>,
    pub relperm: &'a RelativePermeabilityModel,
    pub faces: &'a [Face],
    /// Wells, evaluated at every Newton iterate. See `assembly`'s module docs for why they are not
    /// a source term.
    pub wells: &'a [super::wells::CompositionalWell],
    /// Previous accepted inventory, one row per cell. Constant for the whole timestep.
    pub previous_moles: &'a [Vec<f64>],
    /// Sources in mol/day, positive for injection.
    pub sources: &'a [Vec<f64>],
    pub dt_days: f64,
    /// Each well's last accepted BHP, in the well order, when the caller has one. Read only under
    /// [`WellBhpStart::LastAccepted`].
    pub accepted_well_bhp: Option<&'a [f64]>,
}

/// The BHPs a Newton solve starts from, per [`NewtonOptions::well_bhp_start`]. `evaluations` are of
/// `state`; without a full set [`WellBhpStart::SolvedRate`] is the control's guess, and the first
/// assembly refuses a set that does not cover the grid.
fn starting_well_bhp(
    problem: &NewtonProblem<'_>,
    state: &CompositionalState,
    evaluations: Option<&[CellEvaluation]>,
    options: &NewtonOptions,
) -> Vec<f64> {
    let start = options.well_bhp_start;
    if start == WellBhpStart::SolvedRate
        && let Some(evaluations) = evaluations
        && evaluations.len() == state.cells().len()
    {
        return solved_bhp_guesses(
            problem.spec,
            problem.relperm,
            problem.wells,
            state.cells(),
            evaluations,
            options.tolerance,
        );
    }
    let mut guesses = initial_bhp_guesses(problem.wells, state.cells());
    if start == WellBhpStart::LastAccepted
        && let Some(accepted) = problem.accepted_well_bhp
        && accepted.len() == guesses.len()
    {
        for ((guess, well), last) in guesses.iter_mut().zip(problem.wells).zip(accepted) {
            if well.control.is_rate() && last.is_finite() && *last > 0.0 {
                // The cells may have moved since it was accepted: keep it on the flowing side, as
                // the control's own guess is.
                *guess = admissible_rate_bhp(well, state.cells(), *last, *last);
            }
        }
    }
    guesses
}

/// The direction the step takes: the solved one, with each numerically zero negative direction on
/// an exactly-zero coordinate made exactly zero (#170).
///
/// A negative direction on a coordinate at zero is either material, which is reported as
/// [`NewtonError::NegativeDirectionOnAbsentComponent`], or no larger than
/// [`ZERO_COMPONENT_DIRECTION_TOLERANCE`], which is numerically zero. The step bound cannot act on
/// the second kind (any positive `tau` takes the coordinate below zero), so the step must not apply
/// it either: a trial at `tau * d < 0` is one `commit` rejects, at every `tau` and every `dt`.
///
/// Materiality is judged on the **solved** direction, for every zero coordinate of a cell, before
/// anything is changed. Zeroing one coordinate's direction moves the dependent one's, and a
/// direction this function made is not one the solve produced.
///
/// Then the cell's zero coordinates are projected together:
///
/// - An independent coordinate or `Sw` at zero keeps its zero: that entry becomes `0`.
/// - The dependent coordinate has no entry; its direction is `-sum(dz)`. When it is at zero and,
///   after the independent entries above are zeroed, that sum is positive, the cell's positive
///   independent entries are scaled down together until the sum is zero. Only positive entries
///   shrink, so no entry changes sign and no bound gets tighter. The shrink is the solved dependent
///   direction plus the zeroed entries, each within the tolerance.
///
/// Every other entry, and every entry of a direction that meets none of these, is returned
/// unchanged, bit for bit.
pub(super) fn step_direction(
    layout: &CompositionalLayout,
    state: &CompositionalState,
    direction: &[f64],
) -> Result<Vec<f64>, NewtonError> {
    let n = layout.component_count();
    let mut out = direction.to_vec();
    for cell in 0..layout.cell_count() {
        let c = state.cell(cell);
        let columns = (0..(n - 1))
            .map(|k| column(layout, cell, CellPrimary::Composition(k)))
            .collect::<Result<Vec<_>, _>>()?;
        let water = if layout.has_water() {
            Some(column(layout, cell, CellPrimary::WaterSaturation)?)
        } else {
            None
        };
        let dependent_absent = c.dependent_z() == 0.0;

        // Materiality, on the solved direction only.
        let material = |direction: f64| direction < -ZERO_COMPONENT_DIRECTION_TOLERANCE;
        let reported = |component: usize, direction: f64| {
            Err(NewtonError::NegativeDirectionOnAbsentComponent {
                cell,
                component,
                direction,
            })
        };
        let mut d_dependent = 0.0;
        for (k, &col) in columns.iter().enumerate() {
            let dz = direction[col];
            d_dependent -= dz;
            if c.independent_z()[k] == 0.0 && material(dz) {
                return reported(k, dz);
            }
        }
        if dependent_absent && material(d_dependent) {
            return reported(n - 1, d_dependent);
        }
        if let Some(col) = water
            && c.water_saturation == 0.0
            && material(direction[col])
        {
            return reported(n, direction[col]);
        }

        // Projection: every remaining negative direction on a zero coordinate is numerically zero.
        for (k, &col) in columns.iter().enumerate() {
            if c.independent_z()[k] == 0.0 && out[col] < 0.0 {
                out[col] = 0.0;
            }
        }
        if dependent_absent {
            let mut d_projected = 0.0;
            for &col in &columns {
                d_projected -= out[col];
            }
            if d_projected < 0.0 {
                // `sum(dz) = -d_projected > 0`, so the positive entries sum to at least that and
                // `keep` lies in `[0, 1)`.
                let positive: f64 = columns
                    .iter()
                    .map(|&col| out[col])
                    .filter(|d| *d > 0.0)
                    .sum();
                let keep = 1.0 + d_projected / positive;
                for &col in &columns {
                    if out[col] > 0.0 {
                        out[col] *= keep;
                    }
                }
            }
        }
        if let Some(col) = water
            && c.water_saturation == 0.0
            && out[col] < 0.0
        {
            out[col] = 0.0;
        }
    }
    Ok(out)
}

/// The cell direction the step takes, and the BHP corrections that go with it.
///
/// A rate-controlled well's BHP correction is recovered from its eliminated constraint row,
/// `(-r - J_wc dx) / a`, so it must be recovered from the `dx` the step takes: the one
/// [`step_direction`] returns, not the solved one. Recovering it from the solved direction would
/// pair a BHP correction with a cell correction that does not satisfy its constraint, and the step
/// bound would combine the two. When `step_direction` changes nothing, both are the same bits.
pub(super) fn step_updates(
    layout: &CompositionalLayout,
    state: &CompositionalState,
    assembled: &AssemblyResult,
    solved: &[f64],
) -> Result<(Vec<f64>, Vec<f64>), NewtonError> {
    let direction = step_direction(layout, state, solved)?;
    let bhp_updates = assembled
        .recover_well_updates(&direction)
        .map_err(NewtonError::Assembly)?;
    Ok((direction, bhp_updates))
}

/// The column of a primary the state carries, or a named inadmissibility when the layout has none.
fn column(
    layout: &CompositionalLayout,
    cell: usize,
    primary: CellPrimary,
) -> Result<usize, NewtonError> {
    layout
        .cell_unknown(cell, primary)
        .map_err(|_| NewtonError::Inadmissible {
            cell,
            reason: "the layout has no column for a primary the state carries",
        })
}

/// The largest `tau` in `[0, 1]` for which the whole step stays strictly inside the domain, and the
/// cell that set it. Zero means no admissible step exists: a bound like `-z / dz` can underflow.
/// Each bound is [`FRACTION_TO_BOUNDARY`] of the way to its face, a margin that covers relative
/// roundoff only; [`water_rounding_bound`] and [`rounded_trial_bound`] check the rounded trial at
/// the scale the step takes.
///
/// `direction` is the one [`step_direction`] returned, which has already reported a material
/// negative direction on a coordinate at zero and zeroed a numerically zero one. A coordinate at
/// zero is therefore not bounded here: what can remain on it is the dependent direction's roundoff
/// after that zeroing, and bounding it would collapse `tau` to zero.
pub(super) fn fraction_to_boundary(
    layout: &CompositionalLayout,
    state: &CompositionalState,
    direction: &[f64],
) -> Result<StepBound, NewtonError> {
    let n = layout.component_count();
    let mut bound = StepBound::UNBOUNDED;

    for cell in 0..layout.cell_count() {
        let c = state.cell(cell);
        let site = StepBoundSite::Cell(cell);

        // Pressure must stay strictly positive.
        let dp = direction[column(layout, cell, CellPrimary::Pressure)?];
        if dp < 0.0 {
            let limit = -c.pressure_bar / dp;
            bound.limit(FRACTION_TO_BOUNDARY * limit, site);
        }

        // Independent coordinates, and the dependent one, which has no column of its own.
        let mut d_dependent = 0.0;
        for k in 0..(n - 1) {
            let z = c.independent_z()[k];
            let dz = direction[column(layout, cell, CellPrimary::Composition(k))?];
            d_dependent -= dz;
            if dz < 0.0 && z != 0.0 {
                bound.limit(FRACTION_TO_BOUNDARY * (-z / dz), site);
            }
        }

        let z_last = c.dependent_z();
        if d_dependent < 0.0 && z_last != 0.0 {
            bound.limit(FRACTION_TO_BOUNDARY * (-z_last / d_dependent), site);
        }

        // Water saturation stays in [0, 1): water may not go negative, and the hydrocarbons may
        // not vanish.
        if layout.has_water() {
            let sw = c.water_saturation;
            let dsw = direction[column(layout, cell, CellPrimary::WaterSaturation)?];
            if dsw < 0.0 {
                if sw != 0.0 {
                    bound.limit(FRACTION_TO_BOUNDARY * (-sw / dsw), site);
                }
            } else if dsw > 0.0 {
                bound.limit(FRACTION_TO_BOUNDARY * ((1.0 - sw) / dsw), site);
            }
        }
    }

    Ok(bound.clamped())
}

/// `bound`, tightened where the step it scales would round a water saturation to exactly one
/// (#179). `bound` is the scale the step will take: the [`fraction_to_boundary`] bound already
/// combined with every other bound, so a trial that is admissible at that scale is never shortened.
///
/// Within about 50 representable values of one, `sw + 0.99 * (1 - sw)` is less than half the
/// spacing below one away from it and rounds to exactly one, which `commit` rejects. A cell whose
/// trial `sw + tau * dsw`, rounded as [`apply_step`] rounds it, reaches one is bounded instead by
/// [`FRACTION_TO_BOUNDARY`] of the room to `1 - u/2`, `u` being that spacing, the point from
/// which a sum rounds to one. With the relative roundoff of the division and the product, that
/// step still ends below `1 - u/2`, so the sum rounds to at most the largest value below one.
/// Rounding is monotone, so a smaller scale keeps every cell checked at the larger one below one
/// too, as it does for the test-only damping and line search, which only shorten the step further.
/// A scale below the normal range carries an absolute roundoff the relative margin does not
/// cover; [`rounded_trial_bound`], which runs next, checks the trial there (#200).
pub(super) fn water_rounding_bound(
    layout: &CompositionalLayout,
    state: &CompositionalState,
    direction: &[f64],
    bound: StepBound,
) -> Result<StepBound, NewtonError> {
    let mut bound = bound;
    if !layout.has_water() {
        return Ok(bound);
    }
    let tau = bound.tau;
    for cell in 0..layout.cell_count() {
        let sw = state.cell(cell).water_saturation;
        let dsw = direction[column(layout, cell, CellPrimary::WaterSaturation)?];
        if dsw > 0.0 && sw + tau * dsw >= 1.0 {
            // Only reached for `sw` in `[0.5, 1)`, where `1 - sw` is exact (Sterbenz) and a
            // multiple of `u = 2^-53`, so subtracting `u/2 = EPSILON/4` is exact too.
            let room = (1.0 - sw) - f64::EPSILON / 4.0;
            bound.limit(
                FRACTION_TO_BOUNDARY * (room / dsw),
                StepBoundSite::Cell(cell),
            );
        }
    }
    Ok(bound)
}

/// `bound`, tightened until every cell's trial at that scale is one `commit` accepts, when that
/// scale is below the normal f64 range (#200). `bound` is the scale the step will take: every other
/// bound, [`water_rounding_bound`] included, has already been combined into it, so a trial that is
/// admissible at that scale is never shortened.
///
/// Each face bound is [`FRACTION_TO_BOUNDARY`] of the way to its face, and the 1% margin covers
/// relative roundoff only. When the scale falls below the normal f64 range, the quotient and the
/// product that form it round to a multiple of the smallest positive f64, an absolute error that
/// for a scale below about 50 of those multiples takes the whole margin and can land the trial on
/// or past the face: a pressure of zero, a negative independent `z` or `Sw`, `Sw` rounded to one,
/// or a dependent `z` below its roundoff band. So each cell's trial is evaluated exactly as
/// [`apply_step`] forms it and validated as `commit` validates it, and while it is not admissible
/// the scale is halved. A pressure that would land exactly on zero is halved too, not collapsed:
/// zero is a failed Newton iteration, and half the scale is still a step.
///
/// A scale in the normal range is returned unchanged, bit for bit, even when its trial is not
/// admissible: that is not this rounding, and `commit` reports it as before. (An absent dependent
/// component whose stored composition sat at the edge of its roundoff band was one such trial
/// until each trial started from the composition the cell reads as, #174.)
///
/// A cell whose direction holds a non-finite entry is not checked either: its trial is not a
/// rounding of an admissible one. For every other cell the trial at a zero scale is the cell
/// itself, which is admissible, so the halving ends, within the 53 halvings that take the largest
/// subnormal scale to zero. Halving one cell's scale can, through the rounding of a dependent `z`
/// whose independent directions differ in sign, change a cell already checked, so the pass
/// repeats until no cell tightens; the scale only falls, so it ends too. A zero scale is the
/// collapsed bound the Newton loop reports, as for any bound that underflows.
pub(super) fn rounded_trial_bound(
    layout: &CompositionalLayout,
    state: &CompositionalState,
    direction: &[f64],
    bound: StepBound,
) -> Result<StepBound, NewtonError> {
    let mut bound = bound;
    if bound.tau >= f64::MIN_POSITIVE {
        return Ok(bound);
    }
    let mut checked = Vec::with_capacity(layout.cell_count());
    for cell in 0..layout.cell_count() {
        let mut finite = direction[column(layout, cell, CellPrimary::Pressure)?].is_finite();
        for k in 0..layout.independent_composition_count() {
            finite &= direction[column(layout, cell, CellPrimary::Composition(k))?].is_finite();
        }
        if layout.has_water() {
            finite &= direction[column(layout, cell, CellPrimary::WaterSaturation)?].is_finite();
        }
        if finite {
            checked.push(cell);
        }
    }
    let admissible = |cell: usize, tau: f64| {
        let mut trial = state.cell(cell).clone();
        step_cell(layout, cell, &mut trial, direction, tau);
        trial.validate(cell).is_ok()
    };
    loop {
        let mut tightened = false;
        for &cell in &checked {
            while bound.tau > 0.0 && !admissible(cell, bound.tau) {
                bound.tau *= 0.5;
                bound.site = Some(StepBoundSite::Cell(cell));
                tightened = true;
            }
        }
        if !tightened {
            return Ok(bound);
        }
    }
}

/// Where a rate-controlled well's BHP goes after a Newton step: `stepped`, kept inside the
/// control's interval and on the flowing side of every completion at the stepped `cells`. `from`
/// is the BHP the step started at. See *A rate-controlled well's BHP* in the module docs.
///
/// A BHP-controlled or shut-in well, a control with an empty interval (the assembly then holds
/// the well at its limit) and a non-finite `stepped` are returned unchanged.
pub(super) fn admissible_rate_bhp(
    well: &CompositionalWell,
    cells: &[CompositionalCellState],
    from: f64,
    stepped: f64,
) -> f64 {
    let Some((target, limit)) = well.control.rate_target_and_limit() else {
        return stepped;
    };
    let (lo, hi) = rate_bhp_interval(target, limit);
    if !(lo < hi) || !stepped.is_finite() {
        return stepped;
    }
    let bhp = stepped.clamp(lo, hi);
    let injector = target > 0.0;
    // Whether the well flows the right way through every completion at `bhp`, judged by the
    // potential the source term evaluates, `p_cell - (bhp + head)`, and by nothing else: within an
    // ulp or two of the edge that expression and the rounded `p_cell - head` can disagree either
    // way, and past the edge `d(rate)/d(bhp)` is zero. The test is strict although a well has the
    // flowing derivative on the edge itself (#291, #295): one that starts with no drawdown has no
    // margin against the cells' next step. Rounding is monotone, so
    // the potential never increases with the BHP: a producer's flowing BHPs run from the bottom of
    // the interval up to some point, an injector's from some point to the top.
    let flows = |bhp: f64| {
        well.completions.iter().all(|completion| {
            let dp = cells[completion.cell].pressure_bar - (bhp + completion.head_offset_bar);
            if injector { dp < 0.0 } else { dp > 0.0 }
        })
    };
    if flows(bhp) {
        return bhp;
    }
    // The flowing end of the interval: the limit for a producer, the top for an injector. If even
    // it does not flow, no BHP in the interval does, and the limit is returned for the assembly
    // to report.
    let end = if injector { hi } else { lo };
    let anchor = if flows(from) {
        from
    } else if flows(end) {
        end
    } else {
        return end;
    };
    // Aim 99% of the way from the anchor to the edge, `p_cell - head` at its extreme over the
    // completions, never past the stepped BHP and never behind the anchor.
    let connections = well
        .completions
        .iter()
        .map(|completion| cells[completion.cell].pressure_bar - completion.head_offset_bar);
    let aim = if injector {
        let edge = connections.fold(f64::NEG_INFINITY, f64::max);
        (anchor - FRACTION_TO_BOUNDARY * (anchor - edge)).clamp(bhp, anchor)
    } else {
        let edge = connections.fold(f64::INFINITY, f64::min);
        (anchor + FRACTION_TO_BOUNDARY * (edge - anchor)).clamp(anchor, bhp)
    };
    if flows(aim) {
        return aim;
    }
    // The aim rounded onto the edge: bisect between the anchor, which flows, and the aim, which
    // does not, for the flowing BHP nearest the aim. Each pass halves the gap, so this ends in at
    // most a few dozen passes within one binade.
    let (mut flowing, mut stalled) = (anchor, aim);
    loop {
        let mid = flowing + 0.5 * (stalled - flowing);
        if mid == flowing || mid == stalled {
            return flowing;
        }
        if flows(mid) {
            flowing = mid;
        } else {
            stalled = mid;
        }
    }
}

/// The BHPs after a fraction `tau` of the Newton direction, each rate-controlled one put where its
/// well can run at the stepped `cells` ([`admissible_rate_bhp`]).
fn stepped_well_bhp(
    wells: &[CompositionalWell],
    eliminations: &[super::assembly::WellElimination],
    current: &[f64],
    updates: &[f64],
    tau: f64,
    cells: &[CompositionalCellState],
) -> Vec<f64> {
    let mut bhp = current.to_vec();
    for (index, elimination) in eliminations.iter().enumerate() {
        let well = &wells[elimination.well];
        let from = current[elimination.well];
        let update = updates[index];
        // A step that reaches the limit lands on it exactly, not an ulp to either side, so the
        // next iteration can tell that the well is on it.
        let stepped = match (
            limit_step_fraction(well, from, update),
            well.control.rate_target_and_limit(),
        ) {
            (Some(reach), Some((target, limit))) if tau >= reach => {
                let (lo, hi) = rate_bhp_interval(target, limit);
                if target > 0.0 { hi } else { lo }
            }
            _ => from + tau * update,
        };
        bhp[elimination.well] = admissible_rate_bhp(well, cells, from, stepped);
    }
    bhp
}

/// Test-only (#116): backtrack along the fraction-to-boundary step until the full scaled residual
/// decreases. Every trial is assembled with the attempt's fixed carried-`K` hint, so an evaluation
/// cannot change the operator the next trial sees.
#[cfg(test)]
#[allow(clippy::too_many_arguments)]
fn line_search(
    problem: &NewtonProblem<'_>,
    current: &CompositionalState,
    current_norm: f64,
    direction: &[f64],
    bhp_updates: &[f64],
    assembled: &AssemblyResult,
    initial_tau: f64,
    iteration: usize,
    trials: &mut Vec<LineSearchTrial>,
    keep_target: &[bool],
) -> Result<(CompositionalState, Vec<f64>, f64, f64, AssemblyResult), NewtonError> {
    let mut tau = initial_tau;
    for _ in 0..=MAX_LINE_SEARCH_HALVINGS {
        let candidate = apply_step(problem.layout, current, direction, tau)
            .commit()
            .ok()
            .and_then(|state| {
                let bhp = stepped_well_bhp(
                    problem.wells,
                    &assembled.well_eliminations,
                    &assembled.well_bhp,
                    bhp_updates,
                    tau,
                    state.cells(),
                );
                assemble_at(problem, &state, &bhp, None, keep_target)
                    .ok()
                    .map(|trial| {
                        let norm = trial.scaled_residual_norm(problem.layout);
                        (state, bhp, norm, trial)
                    })
            });
        match candidate {
            Some((state, bhp, norm, trial)) => {
                let accepted = norm <= current_norm * (1.0 - LINE_SEARCH_DECREASE * tau);
                let phase_changes = trial
                    .inventories
                    .iter()
                    .enumerate()
                    .filter(|(cell, inventory)| {
                        inventory.phase_state != assembled.inventories[*cell].phase_state
                    })
                    .map(|(cell, _)| cell)
                    .collect();
                trials.push(LineSearchTrial {
                    tau,
                    scaled_residual: Some(norm),
                    phase_changes,
                    accepted,
                });
                if accepted {
                    return Ok((state, bhp, norm, tau, trial));
                }
            }
            None => trials.push(LineSearchTrial {
                tau,
                scaled_residual: None,
                phase_changes: Vec::new(),
                accepted: false,
            }),
        }
        tau *= 0.5;
    }
    Err(NewtonError::NotConverged {
        iterations: iteration,
        // The failed search did not move: the reported residual is the iterate's, not the best
        // rejected trial's (which is necessarily above it and can be infinite if nothing
        // assembled).
        scaled_residual: current_norm,
    })
}

/// Apply a scaled direction to produce a trial.
pub(super) fn apply_step(
    layout: &CompositionalLayout,
    state: &CompositionalState,
    direction: &[f64],
    tau: f64,
) -> TrialState {
    let mut trial = state.begin_trial();
    for cell in 0..layout.cell_count() {
        step_cell(layout, cell, trial.cell_mut(cell), direction, tau);
    }
    trial
}

/// Step cell `cell`'s primaries in `target` by `tau` along `direction`: the arithmetic
/// [`apply_step`] applies, which [`rounded_trial_bound`] checks. A dependent coordinate within its
/// roundoff band is re-anchored first where that is admissible (#174; see *The one reading at
/// roundoff* in the module docs).
fn step_cell(
    layout: &CompositionalLayout,
    cell: usize,
    target: &mut CompositionalCellState,
    direction: &[f64],
    tau: f64,
) {
    // A dependent coordinate within its roundoff band is that rounding, not a composition, so a
    // step that changes the composition starts from the composition that sums to one instead of
    // carrying it (#174). An absent dependent always does: it grows from the zero the solver read.
    // A present one does unless the ordinary trial leaves it exactly where it was, which adds no
    // rounding to it, or the anchored trial falls below its band; in both cases the step starts
    // from the stored value, which `fraction_to_boundary` measured a depletion against. A step that
    // leaves the composition alone adds no rounding to it either, so the stored composition is
    // kept.
    let moves_composition = (0..target.independent_z().len())
        .any(|k| entry(layout, cell, direction, CellPrimary::Composition(k)) != 0.0);
    if moves_composition
        && let Some(deficit) = target.dependent_roundoff()
        && deficit != 0.0
    {
        let mut ordinary = target.clone();
        add_step(layout, cell, &mut ordinary, direction, tau);
        if deficit > 0.0 && ordinary.raw_dependent_z() == deficit {
            *target = ordinary;
            return;
        }
        let mut anchored = target.clone();
        anchored.anchor_dependent(deficit);
        add_step(layout, cell, &mut anchored, direction, tau);
        *target = if deficit < 0.0 || anchored.dependent_z() >= 0.0 {
            anchored
        } else {
            ordinary
        };
        return;
    }
    add_step(layout, cell, target, direction, tau);
}

/// `direction`'s entry for `primary` in cell `cell`. Every column exists by construction of the
/// layout; `fraction_to_boundary` has already resolved each of them, so a miss here is a
/// programming error and reads as no step.
fn entry(
    layout: &CompositionalLayout,
    cell: usize,
    direction: &[f64],
    primary: CellPrimary,
) -> f64 {
    layout
        .cell_unknown(cell, primary)
        .map_or(0.0, |column| direction[column])
}

/// Add `tau` times `direction` to cell `cell`'s primaries in `target`.
fn add_step(
    layout: &CompositionalLayout,
    cell: usize,
    target: &mut CompositionalCellState,
    direction: &[f64],
    tau: f64,
) {
    let at = |primary: CellPrimary| tau * entry(layout, cell, direction, primary);
    target.pressure_bar += at(CellPrimary::Pressure);
    for (k, z) in target.independent_z_mut().iter_mut().enumerate() {
        *z += at(CellPrimary::Composition(k));
    }
    if layout.has_water() {
        target.water_saturation += at(CellPrimary::WaterSaturation);
    }
}

/// Test-only (#116): extra multiplier applied to Newton's fraction-to-boundary step. One in every
/// non-test build; the failing-call diagnostic sets it to measure a damped step.
#[cfg(not(test))]
#[inline]
fn step_damping_for_test() -> f64 {
    1.0
}

#[cfg(test)]
thread_local! {
    static STEP_DAMPING: core::cell::Cell<f64> = const { core::cell::Cell::new(1.0) };
}

#[cfg(test)]
fn step_damping_for_test() -> f64 {
    STEP_DAMPING.with(|cell| cell.get())
}

/// Test-only (#116): run `f` with Newton's step multiplied by `factor`, then restore it.
#[cfg(test)]
pub(crate) fn with_step_damping_for_test<T>(factor: f64, f: impl FnOnce() -> T) -> T {
    let previous = STEP_DAMPING.with(|cell| cell.replace(factor));
    let out = f();
    STEP_DAMPING.with(|cell| cell.set(previous));
    out
}

/// Maximum number of halvings in the test-only Newton line search (#116).
#[cfg(test)]
const MAX_LINE_SEARCH_HALVINGS: usize = 20;

/// Required relative decrease at a line-search trial (#116). The flash's own line search accepts a
/// plain decrease; this Armijo-style margin keeps a "decrease" that is only roundoff from being
/// taken as progress.
#[cfg(test)]
const LINE_SEARCH_DECREASE: f64 = 1e-4;

/// Test-only (#116): whether Newton backtracks along its fraction-to-boundary step until the
/// assembled scaled residual decreases. Off in every non-test build.
#[cfg(not(test))]
#[inline]
fn line_search_enabled_for_test() -> bool {
    false
}

#[cfg(test)]
thread_local! {
    static LINE_SEARCH: core::cell::Cell<bool> = const { core::cell::Cell::new(false) };
}

#[cfg(test)]
fn line_search_enabled_for_test() -> bool {
    LINE_SEARCH.with(|cell| cell.get())
}

/// Test-only (#116): run `f` with the backtracking line search switched `on` or off on this thread,
/// and restore the previous setting afterwards.
#[cfg(test)]
pub(crate) fn with_line_search_for_test<T>(on: bool, f: impl FnOnce() -> T) -> T {
    let previous = LINE_SEARCH.with(|cell| cell.replace(on));
    let out = f();
    LINE_SEARCH.with(|cell| cell.set(previous));
    out
}

/// Solve one timestep's nonlinear system from `state`.
///
/// Returns the accepted state and a report, or a typed failure and the report of what happened
/// before it. **Nothing outside the returned state is mutated**: the caller's state, the previous
/// inventory and the sources are all untouched, so a failure leaves the timestep exactly where it
/// started.
pub fn solve_newton(
    problem: &NewtonProblem<'_>,
    state: &CompositionalState,
    options: NewtonOptions,
) -> (Result<CompositionalState, NewtonError>, NewtonReport) {
    solve_newton_observed(problem, state, None, options, None)
}

/// One Newton iterate as [`solve_newton_observed`] hands it to an observer: the iterate and its
/// assembly, before the convergence test and the update.
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct NewtonIterate<'a> {
    /// One-based, as in [`NewtonReport::iterations`]: a continuation counts on from the solve before
    /// it.
    pub iteration: usize,
    /// Which continuation this belongs to, one-based as they are tried; `None` in the step's own
    /// solve (#313).
    pub continuation: Option<usize>,
    pub state: &'a CompositionalState,
    pub assembled: &'a AssemblyResult,
}

/// Test-only (#116): the cold-recheck acceptance rule for carried-K recovery.
///
/// Warm convergence alone is not enough: the cold evaluation must be converged independently,
/// and the scaled residual-vector difference must fit the same tolerance.
#[cfg(test)]
pub(crate) fn cold_acceptance_ok(
    warm_norm: f64,
    cold_norm: f64,
    vector_difference: f64,
    tolerance: f64,
) -> bool {
    warm_norm <= tolerance
        && cold_norm <= tolerance
        && (warm_norm - cold_norm).abs() <= tolerance
        && vector_difference <= tolerance
}

/// Test-only (#116): maximum scaled per-cell/well residual difference between two assemblies.
#[cfg(test)]
pub(crate) fn scaled_residual_vector_difference(
    warm: &AssemblyResult,
    cold: &AssemblyResult,
    layout: &CompositionalLayout,
) -> Option<f64> {
    let n = layout.cell_block_size();
    let mut worst = 0.0f64;
    for cell in 0..layout.cell_count() {
        let difference: Vec<f64> = (0..n)
            .map(|row| warm.residual[cell * n + row] - cold.residual[cell * n + row])
            .collect();
        worst = worst.max(warm.scaling[cell].scaled_residual_norm(&difference));
    }
    if warm.well_eliminations.len() != cold.well_eliminations.len() {
        return None;
    }
    for warm_well in &warm.well_eliminations {
        let Some(cold_well) = cold
            .well_eliminations
            .iter()
            .find(|cold_well| cold_well.well == warm_well.well)
        else {
            return None;
        };
        if cold_well.id != warm_well.id || warm_well.scale <= 0.0 {
            return None;
        }
        worst = worst.max(((warm_well.residual - cold_well.residual) / warm_well.scale).abs());
    }
    Some(worst)
}

/// [`solve_newton`], with what a caller can add to it.
///
/// `evaluations` is every cell's evaluation at exactly `state`, when the caller already has them:
/// the first assembly then flashes no cell (#284). They cannot change the iteration.
///
/// `observer` is called with every assembled iterate. Diagnostic only (#116): it reads, it cannot
/// change the iteration, so a run with an observer is bit-identical to one without.
///
/// Inside the 5% switching margin a well can converge on its BHP limit although it would meet its
/// target at another BHP. The target wins (#313): the solve continues from there with that well held
/// to its target, and keeps the answer on the limit only if that does not converge. Several such
/// wells are tried together first, then one by one from the last answer, so that one well without a
/// solution on its target does not keep another off its own. Whenever one succeeds, those refused
/// before it are tried again, because the state they were refused at is gone. A well left past its
/// target has therefore been tried from the accepted state itself. When wells compete, so that only
/// some of them can be on target, the lowest well ID has priority, not the first in the list.
pub(crate) fn solve_newton_observed(
    problem: &NewtonProblem<'_>,
    state: &CompositionalState,
    evaluations: Option<&[CellEvaluation]>,
    options: NewtonOptions,
    mut observer: Option<&mut dyn FnMut(&NewtonIterate<'_>)>,
) -> (Result<CompositionalState, NewtonError>, NewtonReport) {
    let (outcome, mut report) = solve_newton_from(
        problem,
        state,
        evaluations,
        options,
        observer.as_mut().map(|observe| &mut **observe as _),
        None,
    );
    let Ok(mut accepted) = outcome else {
        return (outcome, report);
    };

    let mut kept = vec![false; problem.wells.len()];
    // Every pass but the last keeps at least one more well on its target, so there are at most as
    // many passes as wells, and one more.
    loop {
        let mut past: Vec<usize> = (0..problem.wells.len())
            .filter(|&well| report.accepted_limit_surplus[well] > options.tolerance && !kept[well])
            .collect();
        if past.is_empty() {
            return (Ok(accepted), report);
        }
        // Wells can compete: with one on its target, another may have no solution on its own. The ID
        // decides who goes first, so that the order the wells are listed in does not.
        past.sort_by(|&a, &b| problem.wells[a].id.cmp(&problem.wells[b].id));
        // Hold `wells` to their targets too, and take the answer if there is one.
        let mut hold = |wells: &[usize], report: &mut NewtonReport| {
            let mut keep_target = kept.clone();
            for &well in wells {
                keep_target[well] = true;
            }
            let (outcome, mut continued) = solve_newton_from(
                problem,
                &accepted,
                Some(&report.accepted_evaluations),
                options,
                observer.as_mut().map(|observe| &mut **observe as _),
                Some(Continuation {
                    keep_target: &keep_target,
                    well_bhp: &report.accepted_well_bhp,
                    number: report.continuations.len() + 1,
                    iterations_before: report.iterations,
                }),
            );
            report.iterations += continued.iterations;
            report.min_pivot = report.min_pivot.min(continued.min_pivot);
            let held_to_target = (0..keep_target.len()).filter(|&w| keep_target[w]).collect();
            let converged = outcome.is_ok();
            if let Ok(on_target) = outcome {
                accepted = on_target;
                kept = keep_target;
                report.take_accepted_from(&mut continued);
            }
            report.continuations.push(ContinuationReport {
                held_to_target,
                accepted: converged,
                report: continued,
            });
            converged
        };
        if hold(&past, &mut report) {
            continue;
        }
        // Alone, a single well would only repeat that.
        let alone = if past.len() > 1 { &past[..] } else { &[] };
        if !alone.iter().any(|&well| hold(&[well], &mut report)) {
            return (Ok(accepted), report);
        }
    }
}

impl NewtonReport {
    /// Move the accepted results of a continuation that converged into this report.
    fn take_accepted_from(&mut self, continued: &mut Self) {
        use core::mem::take;
        self.accepted_evaluations = take(&mut continued.accepted_evaluations);
        self.accepted_well_rates = take(&mut continued.accepted_well_rates);
        self.accepted_well_bhp = take(&mut continued.accepted_well_bhp);
        self.accepted_well_on_bhp_limit = take(&mut continued.accepted_well_on_bhp_limit);
        self.accepted_limit_surplus = take(&mut continued.accepted_limit_surplus);
    }
}

/// Where [`solve_newton_from`] picks up a solve that converged with a well on its limit (#313).
struct Continuation<'a> {
    /// The wells held to their targets.
    keep_target: &'a [bool],
    /// Every well's BHP in the converged solve.
    well_bhp: &'a [f64],
    /// One-based, among the step's continuations.
    number: usize,
    /// The iterations the step has taken before this one.
    iterations_before: usize,
}

/// One Newton solve from `state`: a step's own, or the continuation of one that has converged.
fn solve_newton_from(
    problem: &NewtonProblem<'_>,
    state: &CompositionalState,
    evaluations: Option<&[CellEvaluation]>,
    options: NewtonOptions,
    mut observer: Option<&mut dyn FnMut(&NewtonIterate<'_>)>,
    continuation: Option<Continuation<'_>>,
) -> (Result<CompositionalState, NewtonError>, NewtonReport) {
    let keep_target = continuation.as_ref().map_or(&[][..], |c| c.keep_target);
    let mut report = NewtonReport {
        iterations: 0,
        residual_history: Vec::new(),
        step_scale_history: Vec::new(),
        line_search_history: Vec::new(),
        #[cfg(test)]
        failed_line_search: None,
        min_pivot: f64::INFINITY,
        linear_history: Vec::new(),
        starting_well_bhp: Vec::new(),
        accepted_evaluations: Vec::new(),
        accepted_well_rates: Vec::new(),
        accepted_well_bhp: Vec::new(),
        accepted_well_on_bhp_limit: Vec::new(),
        accepted_limit_surplus: Vec::new(),
        continuations: Vec::new(),
    };
    #[cfg(test)]
    {
        crate::fluid::flash::reset_carried_k_for_test();
        if crate::fluid::flash::seed_recovery_enabled_for_test() {
            // Attempt-owned hint: initialize once from the accepted state under this attempt, then
            // keep it fixed for every Newton iteration. Rejected attempts and restarts recompute
            // the same hint from the same state.
            crate::fluid::flash::begin_flash_round_for_test();
            for cell_index in 0..state.cells().len() {
                let cell = state.cell(cell_index);
                let _ = crate::fluid::flash::flash_for_cell(
                    cell_index,
                    problem.spec,
                    crate::fluid::units::bar_to_pa(cell.pressure_bar),
                    problem.spec.reservoir_temperature_k(),
                    &cell.overall_composition(),
                    None,
                );
            }
            crate::fluid::flash::commit_flash_round_for_test();
        }
    }
    // The evaluations hold for `state` alone, so the first assembly takes them and no other sees
    // them.
    let mut starting_evaluations = evaluations;
    // Test-only (#116): a carried-K flash depends on the attempt's hint, so an evaluation made
    // without it does not stand in for one.
    #[cfg(test)]
    if crate::fluid::flash::seed_recovery_enabled_for_test() {
        starting_evaluations = None;
    }
    let mut current = state.clone();
    // Solving a well's rate needs its cells evaluated, which the first assembly would do anyway. A
    // cell that cannot be evaluated is left for that assembly to report.
    let own_evaluations: Option<Vec<CellEvaluation>> = (starting_evaluations.is_none()
        && options.well_bhp_start == WellBhpStart::SolvedRate
        && problem.wells.iter().any(|well| well.control.is_rate()))
    .then(|| {
        let cells = current.cells().iter().enumerate();
        cells
            .map(|(index, cell)| evaluate_cell(problem.spec, index, cell))
            .collect::<Result<_, _>>()
            .ok()
    })
    .flatten();
    if own_evaluations.is_some() {
        starting_evaluations = own_evaluations.as_deref();
    }
    let mut current_bhp = match &continuation {
        Some(continuation) => continuation.well_bhp.to_vec(),
        None => starting_well_bhp(problem, &current, starting_evaluations, &options),
    };
    report.starting_well_bhp.clone_from(&current_bhp);
    // Test-only (#116): the winning line-search trial was assembled before the step, so reuse
    // that assembly at the next iteration instead of assembling the same state twice.
    #[cfg(test)]
    let mut pending_assembly: Option<(AssemblyResult, f64)> = None;
    // The wells whose next reopening is stopped at the shut-off: injectors from the start,
    // producers once they have reopened. See *A well's shut-off* in the module docs.
    let mut stop_reopening: Vec<bool> = problem.wells.iter().map(|well| well.injects()).collect();
    // Whether a step of this solve has stopped at a shut-off.
    let mut stopped = false;

    for iteration in 1..=options.max_iterations {
        report.iterations = iteration;

        #[cfg(test)]
        let pending = pending_assembly.take();
        #[cfg(not(test))]
        let pending: Option<(AssemblyResult, f64)> = None;
        let (assembled, norm) = match pending {
            Some((assembled, norm)) => (assembled, norm),
            None => {
                let known = starting_evaluations.take();
                let assembled =
                    match assemble_at(problem, &current, &current_bhp, known, keep_target) {
                        Ok(a) => a,
                        Err(e) => return (Err(NewtonError::Assembly(e)), report),
                    };
                let norm = assembled.scaled_residual_norm(problem.layout);
                (assembled, norm)
            }
        };
        report.residual_history.push(norm);
        if let Some(observe) = observer.as_mut() {
            observe(&NewtonIterate {
                iteration: iteration + continuation.as_ref().map_or(0, |c| c.iterations_before),
                continuation: continuation.as_ref().map(|c| c.number),
                state: &current,
                assembled: &assembled,
            });
        }

        // The solved start meets the rate rows before anything has moved. A step that takes less
        // than the tolerance of a cell's inventory would then be accepted as it stands, while the
        // caller books its production, with the same sign on every step. So a solve with an active
        // rate row always takes one update, as it did from the guess. A continuation takes one too:
        // a target far below one unit is within the rate row's absolute tolerance of the limit it
        // is meant to leave (#313).
        let nothing_moved = iteration == 1
            && (options.well_bhp_start == WellBhpStart::SolvedRate || continuation.is_some())
            && !assembled.well_eliminations.is_empty();
        if norm <= options.tolerance && !nothing_moved {
            // A carried-K recovery is admissible only if a cold re-evaluation at the same
            // primaries agrees. Otherwise the accepted state (and the inventory/reporting flash
            // after it) would depend on the seed history and could not be reproduced from a
            // restart. Test-only: seed recovery is off in production.
            #[cfg(test)]
            if crate::fluid::flash::seed_recovery_enabled_for_test() {
                let cold = crate::fluid::flash::with_seed_recovery_for_test(false, || {
                    assemble_at(problem, &current, &current_bhp, None, keep_target)
                });
                match cold {
                    Ok(cold) => {
                        let cold_norm = cold.scaled_residual_norm(problem.layout);
                        let Some(vector_difference) =
                            scaled_residual_vector_difference(&assembled, &cold, problem.layout)
                        else {
                            // The active well-rate equations changed between warm and cold.
                            // Matching rows by position would silently drop or mispair them.
                            return (
                                Err(NewtonError::NotConverged {
                                    iterations: iteration,
                                    scaled_residual: f64::INFINITY,
                                }),
                                report,
                            );
                        };
                        if !cold_acceptance_ok(
                            norm,
                            cold_norm,
                            vector_difference,
                            options.tolerance,
                        ) {
                            return (
                                Err(NewtonError::NotConverged {
                                    iterations: iteration,
                                    scaled_residual: cold_norm.max(vector_difference),
                                }),
                                report,
                            );
                        }
                    }
                    Err(error) => return (Err(NewtonError::Assembly(error)), report),
                }
            }
            report.accepted_evaluations = assembled.evaluations;
            report.accepted_well_rates = assembled.well_rates;
            report.accepted_well_bhp = assembled.well_bhp;
            report.accepted_well_on_bhp_limit = assembled.well_on_bhp_limit;
            report.accepted_limit_surplus = assembled.well_limit_surplus;
            return (Ok(current), report);
        }

        // Solve for the direction. A rate-controlled well already on its BHP limit whose update
        // points past it is held at that limit and the direction solved again (#175), until no
        // such well remains; each pass holds at least one more well, so there are at most as many
        // passes as wells.
        let mut held_assembly: Option<AssemblyResult> = None;
        let mut held = vec![false; problem.wells.len()];
        let (rhs, bhp_updates, bound, shut_off) = loop {
            let system = held_assembly.as_ref().unwrap_or(&assembled);
            let solved = match solve_direction(problem, &options, system, &mut report) {
                Ok(solved) => solved,
                Err(e) => return (Err(e), report),
            };
            let (rhs, bhp_updates) = match step_updates(problem.layout, &current, system, &solved) {
                Ok(updates) => updates,
                Err(e) => return (Err(e), report),
            };
            let on_limit = wells_on_their_limit(
                problem.wells,
                &system.well_eliminations,
                &system.well_bhp,
                &bhp_updates,
            );
            if on_limit.is_empty() {
                let cell_bound = match fraction_to_boundary(problem.layout, &current, &rhs) {
                    Ok(bound) => bound,
                    Err(e) => return (Err(e), report),
                };
                // Every well left has room before its limit, so its bound is positive and the
                // bound can only collapse at a cell.
                let well_bound = StepBound {
                    tau: well_limit_bound(
                        problem.wells,
                        &system.well_eliminations,
                        &system.well_bhp,
                        &bhp_updates,
                    ),
                    site: None,
                };
                let domain_bound = cell_bound.min(well_bound);
                let shut_offs: Vec<ShutOff> = well_shut_offs(problem.wells, system).collect();
                let shut_off = shut_off_stop(
                    problem.layout,
                    &shut_offs,
                    &stop_reopening,
                    stopped,
                    &current,
                    &rhs,
                    domain_bound.tau,
                );
                let shut_off_bound = StepBound {
                    tau: shut_off.as_ref().map_or(1.0, |stop| stop.tau),
                    site: None,
                };
                // The rounding checks run at the scale the step will take, after every other
                // bound, so they shorten only a trial that would otherwise round onto or past a
                // face: the water-saturation one near one (#179), then every face below the
                // normal range (#200).
                let bound = match water_rounding_bound(
                    problem.layout,
                    &current,
                    &rhs,
                    domain_bound.min(shut_off_bound),
                )
                .and_then(|bound| rounded_trial_bound(problem.layout, &current, &rhs, bound))
                {
                    Ok(bound) => bound,
                    Err(e) => return (Err(e), report),
                };
                break (rhs, bhp_updates, bound, shut_off);
            }
            for well in on_limit {
                held[well] = true;
            }
            let held_wells = wells_held_at_limit(problem.wells, &held);
            let held_problem = NewtonProblem {
                wells: &held_wells,
                ..*problem
            };
            // Only the well controls differ, so the cells are not flashed again.
            let known = Some(assembled.evaluations.as_slice());
            match assemble_at(&held_problem, &current, &current_bhp, known, keep_target) {
                Ok(system) => held_assembly = Some(system),
                Err(e) => return (Err(NewtonError::Assembly(e)), report),
            }
        };
        let system = held_assembly.as_ref().unwrap_or(&assembled);
        let tau_bound = bound.tau * step_damping_for_test();
        // Record the pre-line-search bound first: a failed step must still report the scale it
        // attempted, as it did before the line-search experiment.
        report.step_scale_history.push(tau_bound);
        if tau_bound <= 0.0 {
            return (
                // A bound that is still positive was collapsed by the test-only damping, which
                // no cell set.
                Err(NewtonError::StepBoundCollapsed {
                    site: (bound.tau <= 0.0).then_some(bound.site).flatten().map(
                        |site| match site {
                            StepBoundSite::Cell(cell) => CollapsedBoundSite::Cell(cell),
                        },
                    ),
                }),
                report,
            );
        }

        #[cfg_attr(not(test), allow(unused_mut))]
        let mut line_search_trials = Vec::new();
        #[cfg(test)]
        let stepped = if line_search_enabled_for_test() {
            match line_search(
                problem,
                &current,
                norm,
                &rhs,
                &bhp_updates,
                system,
                tau_bound,
                iteration,
                &mut line_search_trials,
                keep_target,
            ) {
                Ok((state, bhp, trial_norm, tau, trial_assembly)) => {
                    pending_assembly = Some((trial_assembly, trial_norm));
                    Some((state, bhp, tau))
                }
                Err(error) => {
                    report.line_search_history.push(line_search_trials);
                    report.failed_line_search = Some(FailedLineSearch {
                        current,
                        direction: rhs,
                        tau_bound,
                    });
                    return (Err(error), report);
                }
            }
        } else {
            None
        };
        #[cfg(not(test))]
        let stepped: Option<(CompositionalState, Vec<f64>, f64)> = None;

        let (next_state, next_bhp, applied_tau) = match stepped {
            Some(step) => step,
            None => {
                let mut trial = apply_step(problem.layout, &current, &rhs, tau_bound);
                // Rounding must not leave a cell an ulp below the edge the step lands it on. When a
                // rounding check shortened the step further, it does not land there.
                if let Some(stop) = shut_off.filter(|stop| stop.tau == tau_bound) {
                    stopped = true;
                    for (cell, edge) in stop.edges {
                        let cell = trial.cell_mut(cell);
                        cell.pressure_bar = if stop.side > 0.0 {
                            cell.pressure_bar.max(edge)
                        } else {
                            cell.pressure_bar.min(edge)
                        };
                    }
                }
                match trial.commit() {
                    Ok(state) => {
                        let next_bhp = stepped_well_bhp(
                            problem.wells,
                            &system.well_eliminations,
                            &system.well_bhp,
                            &bhp_updates,
                            tau_bound,
                            state.cells(),
                        );
                        (state, next_bhp, tau_bound)
                    }
                    Err(e) => return (Err(NewtonError::State(e)), report),
                }
            }
        };
        if let Some(last) = report.step_scale_history.last_mut() {
            *last = applied_tau;
        }
        report.line_search_history.push(line_search_trials);
        for shut_off in well_shut_offs(problem.wells, system) {
            stop_reopening[shut_off.well] |= shut_off.edges.iter().any(|&(cell, edge)| {
                shut_off.side * (current.cell(cell).pressure_bar - edge) < 0.0
                    && shut_off.side * (next_state.cell(cell).pressure_bar - edge) > 0.0
            });
        }
        current = next_state;
        current_bhp = next_bhp;
    }

    let last = report.residual_history.last().copied().unwrap_or(f64::NAN);
    (
        Err(NewtonError::NotConverged {
            iterations: options.max_iterations,
            scaled_residual: last,
        }),
        report,
    )
}

/// Solve one iteration's reduced, row-scaled linear system for the cell direction, recording the
/// solve in `report`.
fn solve_direction(
    problem: &NewtonProblem<'_>,
    options: &NewtonOptions,
    assembled: &AssemblyResult,
    report: &mut NewtonReport,
) -> Result<Vec<f64>, NewtonError> {
    // Eliminate the active rate-control BHPs before the linear solve. The reduced system is
    // still the cell block, so the linear route and CPR see the matrix shape they always did;
    // the BHP correction is recovered from the same constraint row afterwards.
    let (mut matrix, mut residual) = assembled
        .reduce_well_unknowns()
        .map_err(NewtonError::Assembly)?;

    // Scale the rows before solving. The unscaled system spans many orders of magnitude
    // between a large component and a trace one, and pivoting on it would select pivots by
    // inventory rather than by conditioning.
    let n = problem.layout.cell_block_size();
    let row_scale: Vec<f64> = assembled
        .scaling
        .iter()
        .flat_map(|s| s.row_scale.iter().copied())
        .collect();
    matrix.scale_rows(&row_scale);
    let rhs: Vec<f64> = residual
        .drain(..)
        .zip(&row_scale)
        .map(|(r, s)| -r / s)
        .collect();
    let accumulation_blocks: Vec<Vec<f64>> = assembled
        .accumulation_blocks
        .iter()
        .enumerate()
        .map(|(cell, block)| {
            let mut scaled = block.clone();
            for i in 0..n {
                let s = row_scale[cell * n + i];
                for entry in &mut scaled[i * n..(i + 1) * n] {
                    *entry /= s;
                }
            }
            scaled
        })
        .collect();

    let (solved, linear_report) =
        linear::solve(&options.linear, &matrix, &accumulation_blocks, &rhs);
    if let Some(p) = linear_report.min_pivot {
        report.min_pivot = report.min_pivot.min(p);
    }
    report.linear_history.push(linear_report);
    solved.map_err(NewtonError::Linear)
}

/// How far along `dbhp` a rate-controlled well's BHP can move before it reaches its control's
/// limit: the BHP limit itself for a producer moving down or an injector moving up, or `None` when
/// the well is not rate-controlled, is moving away from its limit, or `dbhp` is not finite. Zero
/// when the BHP is already on (or past) the limit.
///
/// No [`FRACTION_TO_BOUNDARY`] margin: the limit is a pressure the well can run at and the
/// assembly evaluates there anyway. Stopping short of it let the BHP creep onto it, each step
/// 1% of the remaining gap, until the gap rounded to zero (#175); a step that reaches the limit
/// lands on it, and the next iteration holds the well there.
pub(super) fn limit_step_fraction(well: &CompositionalWell, bhp: f64, dbhp: f64) -> Option<f64> {
    let (target, limit) = well.control.rate_target_and_limit()?;
    if !dbhp.is_finite() {
        return None;
    }
    let (lo, hi) = rate_bhp_interval(target, limit);
    if target > 0.0 && dbhp > 0.0 {
        Some(((hi - bhp) / dbhp).max(0.0))
    } else if target <= 0.0 && dbhp < 0.0 {
        Some(((bhp - lo) / -dbhp).max(0.0))
    } else {
        None
    }
}

/// The largest step fraction, in `[0, 1]`, that keeps every eliminated well's BHP inside its
/// limit ([`limit_step_fraction`]).
fn well_limit_bound(
    wells: &[CompositionalWell],
    eliminations: &[super::assembly::WellElimination],
    current_bhp: &[f64],
    updates: &[f64],
) -> f64 {
    eliminations
        .iter()
        .zip(updates)
        .filter_map(|(elimination, &dbhp)| {
            limit_step_fraction(
                &wells[elimination.well],
                current_bhp[elimination.well],
                dbhp,
            )
        })
        .fold(1.0, f64::min)
}

/// Where a well shuts off: for each of its completions, the cell and the connection pressure
/// `bhp + head` at the BHP the well is held at in this iteration. A producer stops flowing when the
/// cell is below that pressure, an injector when it is above.
struct ShutOff {
    well: usize,
    /// `1` for a producer, which flows above its edges; `-1` for an injector, which flows below.
    side: f64,
    edges: Vec<(usize, f64)>,
}

/// The shut-off of every well whose BHP is fixed in `system`: one on BHP control, or a
/// rate-controlled one at its limit. A rate-controlled well off its limit moves its BHP to keep
/// flowing ([`admissible_rate_bhp`]).
fn well_shut_offs<'a>(
    wells: &'a [CompositionalWell],
    system: &'a AssemblyResult,
) -> impl Iterator<Item = ShutOff> + 'a {
    wells
        .iter()
        .enumerate()
        .filter(|(index, well)| {
            !matches!(well.control, WellControl::ShutIn)
                && !system
                    .well_eliminations
                    .iter()
                    .any(|elimination| elimination.well == *index)
        })
        .map(|(index, well)| ShutOff {
            well: index,
            side: if well.injects() { -1.0 } else { 1.0 },
            edges: well
                .completions
                .iter()
                .map(|c| (c.cell, system.well_bhp[index] + c.head_offset_bar))
                .collect(),
        })
}

/// Where a step stops short to land a well on its shut-off.
struct ShutOffStop {
    tau: f64,
    side: f64,
    edges: Vec<(usize, f64)>,
}

/// Where to stop a step along `direction`, at most `tau` long, that would reopen a well in
/// `stop_reopening`; `None` when it reopens none of them, or when there is nowhere to stop.
///
/// A well reopens when the step takes every cell it is shut off from up to that cell's edge, and it
/// has reopened at the last of them. The step stops where the first such well has. Once a step of
/// the solve has `stopped`, it stops where the last such **injector** has instead, so that many
/// injectors opening at different points of a step cost one iteration and not one each. Any stop
/// leaves the other wells part way through the same step, though, and one that then flows from one
/// completion while shut off from another is rejected as crossflow. So a stop that does that to any
/// well is passed over for the next place at which a well has reopened.
fn shut_off_stop(
    layout: &CompositionalLayout,
    shut_offs: &[ShutOff],
    stop_reopening: &[bool],
    stopped: bool,
    state: &CompositionalState,
    direction: &[f64],
    tau: f64,
) -> Option<ShutOffStop> {
    let start = |cell: usize| state.cell(cell).pressure_bar;
    let step = |cell: usize| entry(layout, cell, direction, CellPrimary::Pressure);
    let mut stops: Vec<(usize, ShutOffStop)> = shut_offs
        .iter()
        .filter_map(|shut_off| {
            let mut edges = shut_off.edges.clone();
            let side = shut_off.side;
            edges.retain(|&(cell, edge)| side * (start(cell) - edge) < 0.0);
            let last = edges.iter().try_fold(0.0_f64, |last, &(cell, edge)| {
                (side * (start(cell) + tau * step(cell) - edge) > 0.0)
                    .then(|| last.max((edge - start(cell)) / step(cell)))
            })?;
            (!edges.is_empty()).then_some((
                shut_off.well,
                ShutOffStop {
                    tau: last,
                    side,
                    edges,
                },
            ))
        })
        .collect();
    let reopening = |side: f64| {
        stops
            .iter()
            .filter(move |(well, stop)| stop_reopening[*well] && stop.side == side)
            .map(|(_, stop)| stop.tau)
    };
    let producers = reopening(1.0).reduce(f64::min);
    let injectors = reopening(-1.0).reduce(if stopped { f64::max } else { f64::min });
    let first = producers.into_iter().chain(injectors).reduce(f64::min)?;
    stops.sort_by(|(_, a), (_, b)| a.tau.total_cmp(&b.tau));
    stops
        .into_iter()
        .filter(|(_, stop)| stop.tau >= first)
        .find(|(well, stop)| {
            !shut_offs.iter().any(|shut_off| {
                let drawdowns = || {
                    shut_off.edges.iter().map(|&(cell, edge)| {
                        let drawdown = shut_off.side * (start(cell) + stop.tau * step(cell) - edge);
                        // The stop puts this well's own shut-off cells on their edges or past them.
                        if shut_off.well == *well && shut_off.side * (start(cell) - edge) < 0.0 {
                            drawdown.max(0.0)
                        } else {
                            drawdown
                        }
                    })
                };
                drawdowns().any(|d| d > 0.0) && drawdowns().any(|d| d < 0.0)
            })
        })
        .map(|(_, stop)| stop)
}

/// The eliminated wells already on their limit whose BHP update points past it: the ones whose
/// [`limit_step_fraction`] is zero. In well-slice order.
fn wells_on_their_limit(
    wells: &[CompositionalWell],
    eliminations: &[super::assembly::WellElimination],
    current_bhp: &[f64],
    updates: &[f64],
) -> Vec<usize> {
    eliminations
        .iter()
        .zip(updates)
        .filter(|(elimination, dbhp)| {
            limit_step_fraction(
                &wells[elimination.well],
                current_bhp[elimination.well],
                **dbhp,
            ) == Some(0.0)
        })
        .map(|(elimination, _)| elimination.well)
        .collect()
}

/// `wells`, with each one marked in `held` put on BHP control at its rate control's limit, as the
/// control evaluation holds a well whose limit binds.
pub(super) fn wells_held_at_limit(
    wells: &[CompositionalWell],
    held: &[bool],
) -> Vec<CompositionalWell> {
    wells
        .iter()
        .zip(held)
        .map(|(well, &held)| {
            let mut well = well.clone();
            if held && let Some((target, limit)) = well.control.rate_target_and_limit() {
                let (lo, hi) = rate_bhp_interval(target, limit);
                well.control = WellControl::Bhp {
                    target_bar: if target > 0.0 { hi } else { lo },
                };
                // On BHP control the stream gives the direction, not the target's sign.
                if target < 0.0 {
                    well.injection = None;
                }
            }
            well
        })
        .collect()
}

#[cfg(test)]
pub(crate) fn assemble_for_test(
    problem: &NewtonProblem<'_>,
    state: &CompositionalState,
    well_bhp: &[f64],
) -> Result<AssemblyResult, AssemblyError> {
    assemble_at(problem, state, well_bhp, None, &[])
}

fn assemble_at(
    problem: &NewtonProblem<'_>,
    state: &CompositionalState,
    well_bhp: &[f64],
    evaluations: Option<&[CellEvaluation]>,
    keep_target: &[bool],
) -> Result<AssemblyResult, AssemblyError> {
    assemble_keeping_targets(
        problem.spec,
        problem.layout,
        &problem.rock,
        problem.relperm,
        state,
        problem.faces,
        problem.wells,
        problem.previous_moles,
        problem.sources,
        problem.dt_days,
        well_bhp,
        evaluations,
        keep_target,
    )
}

/// Which primary a column addresses, for a diagnostic that names what moved.
pub fn describe_column(
    layout: &CompositionalLayout,
    column: usize,
) -> Option<(usize, CellPrimary)> {
    layout.split_cell_unknown(column)
}
