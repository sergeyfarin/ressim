//! Well terms of the IMPES pressure equation.
//!
//! Three kinds of completion can enter the pressure matrix as `PI·(p − p_conn)`:
//!
//! - A **BHP-controlled** completion, whose connection pressure `bhp + head` is known.
//! - A **single-completion rate well** when its BHP limit binds. Its piecewise-linear
//!   connection law can be solved in the cell pressure row without an extra BHP unknown
//!   (#209 for producers, #311 for injectors).
//! - A completion of a **multi-completion rate well**. The completions share one BHP, an extra
//!   unknown of the pressure system. For given cell pressures it is exact: the BHP that meets
//!   the target, or the limit when that binds first (#318, #311). The split of the target
//!   between completions is then implicit. It used to be computed from the beginning-of-substep
//!   pressures and held fixed, and with poorly communicating layers that explicit split went
//!   bang-bang: a layer taking 37 m³/day in one substep took none in the next, and the reversals
//!   it drove near the well destroyed water at the saturation clamps, 42 % of pore volume on the
//!   shipped `wf_gravity` tight-`k_v` case (#10).
//!
//! Both kinds of rate well switch to and from their BHP limit inside the solve. A producer's
//! limit is a floor and an injector's a ceiling. One set of formulas serves both, on pressures
//! multiplied by [`flow_sign`].
//!
//! Every kind is **active** only while it flows the way its well does, the same sign test
//! transport and FIM's connection law apply. The pressure equation used to keep a completion
//! flowing the wrong way, crossflowing back into the formation, while transport shut it (#10).

use nalgebra::DVector;
use sprs::CsMat;

use crate::ReservoirSimulator;
use crate::well_control::{ResolvedWellControl, WellControlConfig, WellControlDecision};

/// Re-solves allowed while active completions and BHP-limit switches settle; the last is kept.
pub(crate) const MAX_ACTIVE_SET_PASSES: usize = 8;

/// Sign of a well's reservoir rate, positive out of the formation. Multiplied by it, pressures
/// order the same way for both kinds of well: a completion flows while its cell's pressure is
/// above the BHP, and the BHP limit is a lower bound.
fn flow_sign(injector: bool) -> f64 {
    if injector { -1.0 } else { 1.0 }
}

/// A completion on a known BHP.
#[derive(Clone, Debug)]
struct CompletionTerm {
    cell: usize,
    productivity_index: f64,
    connection_pressure_bar: f64,
    injector: bool,
}

impl CompletionTerm {
    fn flows(&self, cell_pressure_bar: f64) -> bool {
        flow_sign(self.injector) * (cell_pressure_bar - self.connection_pressure_bar) > 0.0
    }
}

/// What one reservoir m³ through a completion counts towards its well's rate target.
#[derive(Clone, Copy)]
enum TargetWeight {
    /// 1 for a reservoir-rate target, or a producer's surface oil [Sm³] at the substep-start
    /// phase split and FVF, which are the ones transport uses.
    Fixed(f64),
    /// An injector's surface volume [Sm³] at the cell pressure being solved for. Transport
    /// converts injection at that pressure, so a surface target is met exactly.
    InjectedSurface,
}

impl TargetWeight {
    fn at(self, sim: &ReservoirSimulator, cell_pressure_bar: f64) -> f64 {
        match self {
            Self::Fixed(weight) => weight,
            Self::InjectedSurface => sim.injected_surface_per_reservoir_volume(cell_pressure_bar),
        }
    }

    /// `∂ln(weight)/∂p` [1/bar].
    fn compressibility(self, sim: &ReservoirSimulator, cell_pressure_bar: f64) -> f64 {
        match self {
            Self::Fixed(_) => 0.0,
            Self::InjectedSurface => sim.injected_fluid_compressibility(cell_pressure_bar),
        }
    }
}

#[derive(Clone, Copy, PartialEq)]
enum WellConstraint {
    Shut,
    Bhp,
    Rate,
}

/// One single-completion well's rate and BHP limits at substep-start mobilities.
struct BoundedWell {
    entry: usize,
    cell: usize,
    injector: bool,
    productivity_index: f64,
    connection_limit_bar: f64,
    bhp_limit_bar: f64,
    /// Reservoir [m³/day] or surface [Sm³/day] rate, matching `target_weight`. Not negative.
    target: f64,
    target_weight: TargetWeight,
    /// Branch used in the initial pressure operator. The volume solve re-evaluates it.
    assembled_constraint: WellConstraint,
}

impl BoundedWell {
    /// The target as an unsigned reservoir rate [m³/day].
    fn target_m3_day(&self, sim: &ReservoirSimulator, pressure: f64) -> f64 {
        self.target / self.target_weight.at(sim, pressure)
    }

    fn constraint(&self, sim: &ReservoirSimulator, pressure: f64) -> WellConstraint {
        let drawdown = flow_sign(self.injector) * (pressure - self.connection_limit_bar);
        let deliverable = self.productivity_index * drawdown;
        if deliverable <= 0.0 {
            WellConstraint::Shut
        } else if deliverable > self.target_m3_day(sim, pressure) {
            WellConstraint::Rate
        } else {
            WellConstraint::Bhp
        }
    }

    /// Slope the pressure operator was assembled with. It holds the target's conversion fixed.
    fn assembled_slope(&self) -> f64 {
        if self.assembled_constraint == WellConstraint::Bhp {
            self.productivity_index
        } else {
            0.0
        }
    }

    /// `∂q/∂p` of the reservoir rate. On a surface injection target it is the fluid's
    /// compressibility times the rate: the same surface volume takes less room at a higher
    /// pressure. At high gas throughput the volume solve fails on a long trial without it.
    fn slope(&self, sim: &ReservoirSimulator, pressure: f64) -> f64 {
        match self.constraint(sim, pressure) {
            WellConstraint::Shut => 0.0,
            WellConstraint::Bhp => self.productivity_index,
            WellConstraint::Rate => {
                self.target_m3_day(sim, pressure)
                    * self.target_weight.compressibility(sim, pressure)
            }
        }
    }
}

/// One completion of a [`SharedBhpWell`].
struct SharedCompletion {
    entry: usize,
    cell: usize,
    productivity_index: f64,
    head_offset_bar: f64,
    target_weight: TargetWeight,
}

/// A rate-controlled well whose completions share one limited BHP (#318, #311).
struct SharedBhpWell {
    completions: Vec<SharedCompletion>,
    injector: bool,
    bhp_limit_bar: f64,
    /// Reservoir [m³/day] or surface [Sm³/day] rate, matching the completions' weights.
    target: f64,
    /// State used in the initial pressure operator. The volume solve re-evaluates it.
    assembled: SharedBhpState,
}

/// The control a [`SharedBhpWell`] is on for one set of cell pressures.
struct SharedBhpState {
    bhp_bar: f64,
    /// At the BHP limit because the limit cannot deliver more than the target.
    limited: bool,
    /// `∂q/∂(p − bhp)` per completion: its productivity index while it flows, otherwise zero.
    slopes: Vec<f64>,
    /// Each completion's [`TargetWeight`] at these pressures.
    weights: Vec<f64>,
}

impl SharedBhpState {
    fn is_shut(&self) -> bool {
        self.slopes.iter().all(|slope| *slope == 0.0)
    }

    fn same_branch(&self, other: &Self) -> bool {
        self.limited == other.limited && self.slopes == other.slopes
    }

    /// The well row's coefficients: its diagonal, then one per completion's cell pressure.
    /// At the limit, or with nothing flowing, the row pins the BHP. The weights are held fixed;
    /// [`SharedBhpWell::newton_row`] adds their own pressure dependence.
    fn row(&self) -> (f64, Vec<f64>) {
        let slopes: Vec<f64> = self
            .weights
            .iter()
            .zip(&self.slopes)
            .map(|(weight, slope)| weight * slope)
            .collect();
        let diagonal: f64 = slopes.iter().sum();
        if self.limited || diagonal <= 0.0 {
            (1.0, vec![0.0; slopes.len()])
        } else {
            (diagonal, slopes.iter().map(|slope| -slope).collect())
        }
    }
}

impl SharedBhpWell {
    /// Cell pressure at the well's datum, where a completion stops flowing.
    fn datum_pressure(completion: &SharedCompletion, pressures: &[f64]) -> f64 {
        pressures[completion.cell] - completion.head_offset_bar
    }

    fn weights(&self, sim: &ReservoirSimulator, pressures: &[f64]) -> Vec<f64> {
        self.completions
            .iter()
            .map(|completion| completion.target_weight.at(sim, pressures[completion.cell]))
            .collect()
    }

    /// The BHP that meets the target at these cell pressures, or the limit when it binds first.
    fn state_at(&self, sim: &ReservoirSimulator, pressures: &[f64]) -> SharedBhpState {
        let sign = flow_sign(self.injector);
        let weights = self.weights(sim, pressures);
        // From here to `bhp`, pressures carry the sign: the well flows down to a lower bound.
        let limit = sign * self.bhp_limit_bar;
        let mut datum_pressures: Vec<(f64, f64)> = self
            .completions
            .iter()
            .zip(&weights)
            .map(|(completion, weight)| {
                (
                    sign * Self::datum_pressure(completion, pressures),
                    weight * completion.productivity_index,
                )
            })
            .collect();
        datum_pressures.sort_by(|a, b| b.0.total_cmp(&a.0));
        let highest = datum_pressures[0].0;
        let at_limit: f64 = datum_pressures
            .iter()
            .map(|(pressure, slope)| slope * (pressure - limit).max(0.0))
            .sum();

        let (bhp, limited) = if self.target == 0.0 {
            // Shut every completion, also one whose flow would not count towards the target.
            (highest.max(limit), highest <= limit)
        } else if at_limit <= self.target {
            (limit, true)
        } else {
            // The rate is piecewise linear in BHP. Add completions from the highest pressure
            // down until the BHP that meets the target shuts the rest. Pressures are taken from
            // the highest, not from the limit, which can be orders of magnitude away.
            let (mut slope_sum, mut weighted_pressure) = (0.0, 0.0);
            let mut bhp = limit;
            for (n, (pressure, slope)) in datum_pressures.iter().enumerate() {
                slope_sum += slope;
                weighted_pressure += slope * (pressure - highest);
                if slope_sum > 0.0 {
                    bhp = highest + (weighted_pressure - self.target) / slope_sum;
                    if datum_pressures.get(n + 1).is_none_or(|next| next.0 <= bhp) {
                        break;
                    }
                }
            }
            (bhp.max(limit), false)
        };
        let slopes = self
            .completions
            .iter()
            .map(|completion| {
                if sign * Self::datum_pressure(completion, pressures) > bhp {
                    completion.productivity_index
                } else {
                    0.0
                }
            })
            .collect();
        SharedBhpState {
            bhp_bar: sign * bhp,
            limited,
            slopes,
            weights,
        }
    }

    /// [`SharedBhpState::row`] with the derivative of each weight included, as
    /// [`BoundedWell::slope`] includes it.
    fn newton_row(
        &self,
        sim: &ReservoirSimulator,
        pressures: &[f64],
        state: &SharedBhpState,
    ) -> (f64, Vec<f64>) {
        let (diagonal, mut coefficients) = state.row();
        if !state.limited && !state.is_shut() {
            for (n, completion) in self.completions.iter().enumerate() {
                let rate =
                    state.slopes[n] * (Self::datum_pressure(completion, pressures) - state.bhp_bar);
                coefficients[n] -= state.weights[n]
                    * rate
                    * completion
                        .target_weight
                        .compressibility(sim, pressures[completion.cell]);
            }
        }
        (diagonal, coefficients)
    }

    /// At the limit with every completion open.
    fn open_at_limit(&self, sim: &ReservoirSimulator, pressures: &[f64]) -> SharedBhpState {
        SharedBhpState {
            bhp_bar: self.bhp_limit_bar,
            limited: true,
            slopes: self
                .completions
                .iter()
                .map(|completion| completion.productivity_index)
                .collect(),
            weights: self.weights(sim, pressures),
        }
    }
}

/// Every well term of one substep's pressure system.
pub(crate) struct WellSystem {
    n_cells: usize,
    terms: Vec<CompletionTerm>,
    active: Vec<bool>,
    /// Entries (indices into `ReservoirSimulator::wells`) whose rate is a fixed source.
    fixed_rate_entries: Vec<usize>,
    bounded_wells: Vec<BoundedWell>,
    shared_bhp_wells: Vec<SharedBhpWell>,
}

impl WellSystem {
    /// Unknowns of the extended system: cell pressures, then one BHP per shared-BHP well.
    pub(crate) fn unknowns(&self) -> usize {
        self.n_cells + self.shared_bhp_wells.len()
    }

    pub(crate) fn has_fixed_rate(&self, entry: usize) -> bool {
        self.fixed_rate_entries.contains(&entry)
    }

    /// Whether this completion's well can switch control within the pressure solve.
    pub(crate) fn solves_constraint(&self, entry: usize) -> bool {
        self.bounded_wells.iter().any(|well| well.entry == entry)
            || self
                .shared_bhp_wells
                .iter()
                .flat_map(|well| &well.completions)
                .any(|completion| completion.entry == entry)
    }

    /// A starting guess for the extended unknown vector.
    pub(crate) fn initial_guess(&self, cell_pressures: &[f64]) -> DVector<f64> {
        let mut x = DVector::<f64>::zeros(self.unknowns());
        for (i, p) in cell_pressures.iter().enumerate() {
            x[i] = *p;
        }
        for (g, well) in self.shared_bhp_wells.iter().enumerate() {
            x[self.n_cells + g] = well.assembled.bhp_bar;
        }
        x
    }

    /// Add the active well terms to a copy of the cell operator.
    ///
    /// `vals`/`rhs` hold the cell rows and `pressures` the cell pressures the assembled well
    /// branches came from. Returns the extended triplets, right-hand side and Jacobi
    /// preconditioner. Well rows are scaled so their diagonal is positive:
    /// `Σ w_k·PI_k·(bhp + head_k − p_k) = −Q`, with `Q` positive out of the formation.
    pub(crate) fn assemble(
        &self,
        sim: &ReservoirSimulator,
        pressures: &[f64],
        rows: &[usize],
        cols: &[usize],
        vals: &[f64],
        rhs: &DVector<f64>,
        diag_positions: &[usize],
    ) -> (Vec<usize>, Vec<usize>, Vec<f64>, DVector<f64>, DVector<f64>) {
        let n = self.unknowns();
        let mut rows = rows.to_vec();
        let mut cols = cols.to_vec();
        let mut vals = vals.to_vec();
        let mut b = DVector::<f64>::zeros(n);
        for i in 0..self.n_cells {
            b[i] = rhs[i];
        }
        for well in &self.bounded_wells {
            match well.assembled_constraint {
                WellConstraint::Shut => {}
                WellConstraint::Bhp => {
                    vals[diag_positions[well.cell]] += well.productivity_index;
                    b[well.cell] += well.productivity_index * well.connection_limit_bar;
                }
                WellConstraint::Rate => {
                    b[well.cell] -=
                        flow_sign(well.injector) * well.target_m3_day(sim, pressures[well.cell]);
                }
            }
        }

        for (term, _) in self.terms.iter().zip(&self.active).filter(|(_, on)| **on) {
            let pi = term.productivity_index;
            vals[diag_positions[term.cell]] += pi;
            b[term.cell] += pi * term.connection_pressure_bar;
        }
        for (g, well) in self.shared_bhp_wells.iter().enumerate() {
            let well_row = self.n_cells + g;
            let state = &well.assembled;
            let (diagonal, coefficients) = state.row();
            let on_rate = !state.limited && !state.is_shut();
            b[well_row] = if on_rate {
                -flow_sign(well.injector) * well.target
            } else {
                state.bhp_bar
            };
            rows.push(well_row);
            cols.push(well_row);
            vals.push(diagonal);
            // Couplings are kept when zero, so the volume solve can switch them on.
            for ((completion, slope), coefficient) in
                well.completions.iter().zip(&state.slopes).zip(coefficients)
            {
                vals[diag_positions[completion.cell]] += slope;
                b[completion.cell] += slope * completion.head_offset_bar;
                rows.push(completion.cell);
                cols.push(well_row);
                vals.push(-slope);
                rows.push(well_row);
                cols.push(completion.cell);
                vals.push(coefficient);
                b[well_row] += coefficient * completion.head_offset_bar;
            }
        }

        let mut diag = vec![0.0f64; n];
        for idx in 0..vals.len() {
            if rows[idx] == cols[idx] {
                diag[rows[idx]] += vals[idx];
            }
        }
        let diag_inv = DVector::from_iterator(
            n,
            diag.iter()
                .map(|d| if d.abs() > f64::EPSILON { 1.0 / d } else { 1.0 }),
        );
        (rows, cols, vals, b, diag_inv)
    }

    /// Re-derive the shared-BHP wells' control and flowing completions. Returns whether to
    /// re-solve. The volume solve evaluates both again, so this need not settle, but it subtracts
    /// the assembled slopes: call this only when `assemble` follows.
    pub(crate) fn update_shared_bhp_wells(
        &mut self,
        sim: &ReservoirSimulator,
        solution: &DVector<f64>,
    ) -> bool {
        let pressures = &solution.as_slice()[..self.n_cells];
        let mut changed = false;
        for well in &mut self.shared_bhp_wells {
            let next = well.state_at(sim, pressures);
            if next.same_branch(&well.assembled) {
                continue;
            }
            // As for a single completion: a long trial on rate can take every completion's cell
            // past the BHP limit, and a shut one can come back past the target. Visit the sloped
            // limit branch between them.
            let jumped = (!well.assembled.limited && next.is_shut())
                || (well.assembled.is_shut() && !next.limited);
            well.assembled = if jumped && well.target > 0.0 {
                well.open_at_limit(sim, pressures)
            } else {
                next
            };
            changed = true;
        }
        changed
    }

    /// Update the single-completion wells' pressure branches. Returns whether to re-solve.
    pub(crate) fn update_bounded_wells(
        &mut self,
        sim: &ReservoirSimulator,
        solution: &DVector<f64>,
    ) -> bool {
        let mut changed = false;
        for well in &mut self.bounded_wells {
            // Both branches give the same zero source for a zero target.
            if well.target == 0.0 {
                continue;
            }
            let current = well.assembled_constraint;
            let next = well.constraint(sim, solution[well.cell]);
            if next != current {
                // Visit the sloped BHP branch between the two constant-rate branches.
                // A long trial on rate can otherwise jump across the whole BHP range.
                well.assembled_constraint = match (current, next) {
                    (WellConstraint::Shut, WellConstraint::Rate)
                    | (WellConstraint::Rate, WellConstraint::Shut) => WellConstraint::Bhp,
                    _ => next,
                };
                changed = true;
            }
        }
        changed
    }

    /// Re-derive which BHP-controlled completions flow. Returns whether the system must be
    /// solved again.
    pub(crate) fn update_active_terms(&mut self, solution: &DVector<f64>) -> bool {
        let mut changed = false;
        for (term, active) in self.terms.iter().zip(&mut self.active) {
            let flows = term.flows(solution[term.cell]);
            changed |= flows != *active;
            *active = flows;
        }
        changed
    }

    /// Apply the rate wells' targets and BHP limits at the pressure used by transport.
    pub(crate) fn constrained_controls(
        &self,
        sim: &ReservoirSimulator,
        pressures: &[f64],
        controls: &mut [Option<ResolvedWellControl>],
    ) {
        for well in &self.bounded_wells {
            if let Some(control) = &mut controls[well.entry] {
                let pressure = pressures[well.cell];
                let rate_controlled = well.constraint(sim, pressure) == WellConstraint::Rate;
                control.bhp_limited = !rate_controlled;
                control.decision = if rate_controlled {
                    WellControlDecision::Rate {
                        q_m3_day: flow_sign(well.injector) * well.target_m3_day(sim, pressure),
                    }
                } else {
                    WellControlDecision::Bhp {
                        bhp_bar: well.bhp_limit_bar,
                    }
                };
            }
        }
        for well in &self.shared_bhp_wells {
            let state = well.state_at(sim, pressures);
            for (completion, slope) in well.completions.iter().zip(&state.slopes) {
                if let Some(control) = &mut controls[completion.entry] {
                    control.bhp_limited = state.limited;
                    control.flowing_bhp = Some(state.bhp_bar);
                    control.decision = if state.limited {
                        WellControlDecision::Bhp {
                            bhp_bar: state.bhp_bar,
                        }
                    } else {
                        let drawdown =
                            SharedBhpWell::datum_pressure(completion, pressures) - state.bhp_bar;
                        WellControlDecision::Rate {
                            q_m3_day: slope * drawdown,
                        }
                    };
                }
            }
        }
    }

    /// Replace the assembled rate-well slopes with the derivatives at the current iterate.
    pub(crate) fn correct_well_slopes(
        &self,
        sim: &ReservoirSimulator,
        pressures: &[f64],
        vals: &mut [f64],
        diag_positions: &[usize],
        diag_inv: &mut DVector<f64>,
    ) {
        for well in &self.bounded_wells {
            let diag = &mut vals[diag_positions[well.cell]];
            *diag += well.slope(sim, pressures[well.cell]) - well.assembled_slope();
            diag_inv[well.cell] = if diag.abs() > f64::EPSILON {
                1.0 / *diag
            } else {
                1.0
            };
        }
        for well in &self.shared_bhp_wells {
            let state = well.state_at(sim, pressures);
            for (n, completion) in well.completions.iter().enumerate() {
                let diag = &mut vals[diag_positions[completion.cell]];
                *diag += state.slopes[n] - well.assembled.slopes[n];
                diag_inv[completion.cell] = if diag.abs() > f64::EPSILON {
                    1.0 / *diag
                } else {
                    1.0
                };
            }
        }
    }

    /// Write the shared-BHP wells' rows and couplings at the current iterate into the
    /// correction matrix. Their BHP is exact at every iterate, so these rows have no residual:
    /// on rate they give the BHP change that keeps the target, at the limit they hold it.
    pub(crate) fn correct_shared_bhp_rows(
        &self,
        sim: &ReservoirSimulator,
        pressures: &[f64],
        matrix: &mut CsMat<f64>,
        diag_inv: &mut DVector<f64>,
    ) {
        for (g, well) in self.shared_bhp_wells.iter().enumerate() {
            let well_row = self.n_cells + g;
            let state = well.state_at(sim, pressures);
            let (diagonal, coefficients) = well.newton_row(sim, pressures, &state);
            let mut set = |row: usize, col: usize, value: f64| {
                *matrix
                    .get_mut(row, col)
                    .expect("pressure operator has every shared-BHP coupling") = value;
            };
            set(well_row, well_row, diagonal);
            diag_inv[well_row] = 1.0 / diagonal;
            for ((completion, slope), coefficient) in
                well.completions.iter().zip(&state.slopes).zip(coefficients)
            {
                set(completion.cell, well_row, -slope);
                set(well_row, completion.cell, coefficient);
            }
        }
    }
}

impl ReservoirSimulator {
    /// Collect the substep's well terms from its resolved controls.
    pub(crate) fn build_well_system(
        &self,
        well_controls: &[Option<ResolvedWellControl>],
    ) -> WellSystem {
        let n_cells = self.nx * self.ny * self.nz;
        let mut terms = Vec::new();
        let mut fixed_rate_entries = Vec::new();
        let mut bounded_wells = Vec::new();
        let mut shared_bhp_wells = Vec::new();

        for (entry, well) in self.wells.iter().enumerate() {
            let Some(control) = well_controls[entry] else {
                continue;
            };
            let cell = self.idx(well.i, well.j, well.k);
            let config = self.well_control_config(well);
            let group = self.well_control_group_indices(well);
            if config.rate_controlled && group.len() > 1 {
                // One system per physical well, built at its first completion.
                if group[0] == entry {
                    shared_bhp_wells.push(self.shared_bhp_well(&group, &config, well_controls));
                }
                continue;
            }
            if config.rate_controlled
                && config.bhp_limit.is_finite()
                && well.productivity_index.is_finite()
                && well.productivity_index > 0.0
            {
                let (target, target_weight) = match config.target_surface_rate_m3_day {
                    Some(0.0) => (0.0, TargetWeight::Fixed(1.0)),
                    Some(surface_rate) if well.injector => {
                        (surface_rate, TargetWeight::InjectedSurface)
                    }
                    Some(target_oil) => {
                        // Transport uses the initial oil fraction and FVF, so freeze the
                        // surface-to-reservoir conversion here as it does for a fixed rate.
                        let state = self.producer_control_state_from_resolved_control(
                            well,
                            control,
                            &self.pressure,
                        );
                        (
                            target_oil * state.oil_fvf / state.oil_fraction,
                            TargetWeight::Fixed(1.0),
                        )
                    }
                    None => (
                        config.target_rate_m3_day.unwrap_or(0.0),
                        TargetWeight::Fixed(1.0),
                    ),
                };
                if target.is_finite() && target >= 0.0 {
                    let mut bounded = BoundedWell {
                        entry,
                        cell,
                        injector: well.injector,
                        productivity_index: well.productivity_index,
                        connection_limit_bar: well.connection_pressure_bar(config.bhp_limit),
                        bhp_limit_bar: config.bhp_limit,
                        target,
                        target_weight,
                        assembled_constraint: WellConstraint::Shut,
                    };
                    bounded.assembled_constraint = bounded.constraint(self, self.pressure[cell]);
                    bounded_wells.push(bounded);
                    continue;
                }
            }
            match control.decision {
                WellControlDecision::Disabled => {}
                WellControlDecision::Bhp { bhp_bar } => {
                    if well.productivity_index.is_finite() && bhp_bar.is_finite() {
                        terms.push(CompletionTerm {
                            cell,
                            productivity_index: well.productivity_index,
                            connection_pressure_bar: well.connection_pressure_bar(bhp_bar),
                            injector: well.injector,
                        });
                    }
                }
                WellControlDecision::Rate { .. } => fixed_rate_entries.push(entry),
            }
        }

        let active = terms
            .iter()
            .map(|term| term.flows(self.pressure[term.cell]))
            .collect();
        WellSystem {
            n_cells,
            terms,
            active,
            fixed_rate_entries,
            bounded_wells,
            shared_bhp_wells,
        }
    }

    /// The shared-BHP system of the rate well whose completions are `group`.
    fn shared_bhp_well(
        &self,
        group: &[usize],
        config: &WellControlConfig,
        well_controls: &[Option<ResolvedWellControl>],
    ) -> SharedBhpWell {
        let completions = group
            .iter()
            .map(|&entry| {
                let well = &self.wells[entry];
                let target_weight = match (config.target_surface_rate_m3_day, well_controls[entry])
                {
                    (Some(_), Some(_)) if well.injector => TargetWeight::InjectedSurface,
                    (Some(_), Some(control)) => {
                        let state = self.producer_control_state_from_resolved_control(
                            well,
                            control,
                            &self.pressure,
                        );
                        TargetWeight::Fixed(state.oil_fraction / state.oil_fvf)
                    }
                    _ => TargetWeight::Fixed(1.0),
                };
                SharedCompletion {
                    entry,
                    cell: self.idx(well.i, well.j, well.k),
                    productivity_index: well.productivity_index,
                    head_offset_bar: well.head_offset_bar,
                    target_weight,
                }
            })
            .collect();
        let mut shared = SharedBhpWell {
            completions,
            injector: self.wells[group[0]].injector,
            bhp_limit_bar: config.bhp_limit,
            target: config
                .target_surface_rate_m3_day
                .or(config.target_rate_m3_day)
                .unwrap_or(0.0)
                .max(0.0),
            assembled: SharedBhpState {
                bhp_bar: config.bhp_limit,
                limited: true,
                slopes: Vec::new(),
                weights: Vec::new(),
            },
        };
        shared.assembled = shared.state_at(self, &self.pressure);
        shared
    }
}
