//! Well terms of the IMPES pressure equation.
//!
//! Four kinds of completion can enter the pressure matrix as `PI·(p − p_conn)`:
//!
//! - A **BHP-controlled** completion, whose connection pressure `bhp + head` is known.
//! - A completion of a **rate-controlled injector with more than one completion**. Its BHP is
//!   an extra unknown of the pressure system, fixed by the well's rate:
//!   `Σ_k PI_k·(p_k − bhp − head_k) = Q`. The split of `Q` between completions is then implicit.
//!   It used to be computed from the beginning-of-substep pressures and held fixed, and with
//!   poorly communicating layers that explicit split went bang-bang: a layer taking 37 m³/day in
//!   one substep took none in the next, and the reversals it drove near the well destroyed water
//!   at the saturation clamps, 42 % of pore volume on the shipped `wf_gravity` tight-`k_v` case
//!   (#10).
//! - A **single-completion rate producer** when its BHP floor binds. Its piecewise-linear
//!   connection law can be solved in the cell pressure row without an extra BHP unknown (#209).
//! - A completion of a **multi-completion rate producer**. It shares the injector's extra BHP
//!   unknown, and the well also switches to and from its BHP floor within the solve (#318).
//!   For given cell pressures the BHP is exact: the one that meets the target, or the floor
//!   when that is higher.
//!
//! Every kind is **active** only while it flows the way its well does, the same sign test
//! transport and FIM's connection law apply. The pressure equation used to keep a completion
//! flowing the wrong way, crossflowing back into the formation, while transport shut it (#10).

use nalgebra::DVector;
use sprs::CsMat;

use crate::ReservoirSimulator;
use crate::well_control::{
    ResolvedWellControl, WellControlConfig, WellControlDecision, WellControlGroupKey,
};

/// Re-solves allowed while active completions and BHP-limit switches settle; the last is kept.
pub(crate) const MAX_ACTIVE_SET_PASSES: usize = 8;

/// Where a completion's BHP comes from.
#[derive(Clone, Copy, Debug, PartialEq)]
enum CompletionBhp {
    Fixed(f64),
    /// Index into [`WellSystem::implicit_wells`].
    Implicit(usize),
}

#[derive(Clone, Debug)]
struct CompletionTerm {
    /// Index into `ReservoirSimulator::wells`.
    entry: usize,
    cell: usize,
    productivity_index: f64,
    head_offset_bar: f64,
    injector: bool,
    bhp: CompletionBhp,
}

#[derive(Clone, Debug)]
struct ImplicitRateWell {
    /// Indices into [`WellSystem::terms`].
    terms: Vec<usize>,
    /// Signed total reservoir rate [m³/day]: positive out of the formation.
    target_m3_day: f64,
    /// The injector's BHP ceiling.
    bhp_limit_bar: f64,
    bhp_bar: f64,
    /// The solved BHP breached the limit this substep, so the well is held at the limit.
    limited: bool,
}

#[derive(Clone, Copy, PartialEq)]
enum ProducerConstraint {
    Shut,
    Bhp,
    Rate,
}

/// One producer's rate and BHP limits with substep-start mobilities and surface conversion.
struct BoundedProducer {
    entry: usize,
    cell: usize,
    productivity_index: f64,
    connection_limit_bar: f64,
    bhp_limit_bar: f64,
    target_m3_day: f64,
    /// Branch used in the initial pressure operator. The volume solve re-evaluates it.
    assembled_constraint: ProducerConstraint,
}

impl BoundedProducer {
    fn constraint(&self, pressure: f64) -> ProducerConstraint {
        let deliverable = self.productivity_index * (pressure - self.connection_limit_bar);
        if deliverable <= 0.0 {
            ProducerConstraint::Shut
        } else if deliverable > self.target_m3_day {
            ProducerConstraint::Rate
        } else {
            ProducerConstraint::Bhp
        }
    }

    fn slope(&self, constraint: ProducerConstraint) -> f64 {
        if constraint == ProducerConstraint::Bhp {
            self.productivity_index
        } else {
            0.0
        }
    }
}

/// One completion of a [`SharedBhpProducer`].
struct SharedCompletion {
    entry: usize,
    cell: usize,
    productivity_index: f64,
    head_offset_bar: f64,
    /// What one reservoir m³ from this completion counts towards the well's target: 1 for a
    /// reservoir-rate target, or its surface oil [Sm³] at the substep-start phase split.
    target_weight: f64,
}

/// A rate-controlled producer whose completions share one BHP with a floor (#318).
struct SharedBhpProducer {
    completions: Vec<SharedCompletion>,
    bhp_limit_bar: f64,
    /// Reservoir [m³/day] or surface oil [Sm³/day] rate, matching the completions' weights.
    target: f64,
    /// State used in the initial pressure operator. The volume solve re-evaluates it.
    assembled: SharedBhpState,
}

/// The control a [`SharedBhpProducer`] is on for one set of cell pressures.
struct SharedBhpState {
    bhp_bar: f64,
    /// At the BHP floor because the floor cannot deliver more than the target.
    limited: bool,
    /// `∂q/∂(p − bhp)` per completion: its productivity index while it flows, otherwise zero.
    slopes: Vec<f64>,
}

impl SharedBhpState {
    fn is_shut(&self) -> bool {
        self.slopes.iter().all(|slope| *slope == 0.0)
    }

    fn same_branch(&self, other: &Self) -> bool {
        self.limited == other.limited && self.slopes == other.slopes
    }
}

impl SharedBhpProducer {
    /// Cell pressure at the well's datum, where a completion stops flowing.
    fn datum_pressure(completion: &SharedCompletion, pressures: &[f64]) -> f64 {
        pressures[completion.cell] - completion.head_offset_bar
    }

    /// The BHP that meets the target at these cell pressures, or the floor when it is higher.
    fn state_at(&self, pressures: &[f64]) -> SharedBhpState {
        let mut datum_pressures: Vec<(f64, f64)> = self
            .completions
            .iter()
            .map(|completion| {
                (
                    Self::datum_pressure(completion, pressures),
                    completion.target_weight * completion.productivity_index,
                )
            })
            .collect();
        datum_pressures.sort_by(|a, b| b.0.total_cmp(&a.0));
        let highest = datum_pressures[0].0;
        let at_limit: f64 = datum_pressures
            .iter()
            .map(|(pressure, slope)| slope * (pressure - self.bhp_limit_bar).max(0.0))
            .sum();

        let (bhp_bar, limited) = if self.target == 0.0 {
            // Shut every completion, also one whose flow would not count towards the target.
            (
                highest.max(self.bhp_limit_bar),
                highest <= self.bhp_limit_bar,
            )
        } else if at_limit <= self.target {
            (self.bhp_limit_bar, true)
        } else {
            // The rate is piecewise linear in BHP. Add completions from the highest pressure
            // down until the BHP that meets the target shuts the rest.
            let (mut slope_sum, mut weighted_pressure) = (0.0, 0.0);
            let mut bhp_bar = self.bhp_limit_bar;
            for (n, (pressure, slope)) in datum_pressures.iter().enumerate() {
                slope_sum += slope;
                weighted_pressure += slope * (pressure - self.bhp_limit_bar);
                if slope_sum > 0.0 {
                    bhp_bar = self.bhp_limit_bar + (weighted_pressure - self.target) / slope_sum;
                    if datum_pressures
                        .get(n + 1)
                        .is_none_or(|next| next.0 <= bhp_bar)
                    {
                        break;
                    }
                }
            }
            (bhp_bar, false)
        };
        let slopes = self
            .completions
            .iter()
            .map(|completion| {
                if Self::datum_pressure(completion, pressures) > bhp_bar {
                    completion.productivity_index
                } else {
                    0.0
                }
            })
            .collect();
        SharedBhpState {
            bhp_bar,
            limited,
            slopes,
        }
    }

    /// At the floor with every completion open.
    fn open_at_limit(&self) -> SharedBhpState {
        SharedBhpState {
            bhp_bar: self.bhp_limit_bar,
            limited: true,
            slopes: self
                .completions
                .iter()
                .map(|completion| completion.productivity_index)
                .collect(),
        }
    }

    /// The well row's coefficients: its diagonal, then one per completion's cell pressure.
    /// At the floor, or with nothing flowing, the row pins the BHP.
    fn row(&self, state: &SharedBhpState) -> (f64, Vec<f64>) {
        let slopes: Vec<f64> = self
            .completions
            .iter()
            .zip(&state.slopes)
            .map(|(completion, slope)| completion.target_weight * slope)
            .collect();
        let diagonal: f64 = slopes.iter().sum();
        if state.limited || diagonal <= 0.0 {
            (1.0, vec![0.0; slopes.len()])
        } else {
            (diagonal, slopes.iter().map(|slope| -slope).collect())
        }
    }
}

/// Every well term of one substep's pressure system.
pub(crate) struct WellSystem {
    n_cells: usize,
    terms: Vec<CompletionTerm>,
    implicit_wells: Vec<ImplicitRateWell>,
    active: Vec<bool>,
    /// Entries (indices into `ReservoirSimulator::wells`) whose rate is a fixed source.
    fixed_rate_entries: Vec<usize>,
    bounded_producers: Vec<BoundedProducer>,
    shared_bhp_producers: Vec<SharedBhpProducer>,
}

impl WellSystem {
    /// Unknowns of the extended system: cell pressures, then one BHP per implicit well and one
    /// per shared-BHP producer.
    pub(crate) fn unknowns(&self) -> usize {
        self.n_cells + self.implicit_wells.len() + self.shared_bhp_producers.len()
    }

    fn shared_row(&self, producer: usize) -> usize {
        self.n_cells + self.implicit_wells.len() + producer
    }

    pub(crate) fn has_fixed_rate(&self, entry: usize) -> bool {
        self.fixed_rate_entries.contains(&entry)
    }

    /// Whether this producer can switch control within the pressure solve.
    pub(crate) fn solves_producer_constraint(&self, entry: usize) -> bool {
        self.bounded_producers
            .iter()
            .any(|well| well.entry == entry)
            || self
                .shared_bhp_producers
                .iter()
                .flat_map(|well| &well.completions)
                .any(|completion| completion.entry == entry)
    }

    fn connection_pressure(&self, term: &CompletionTerm) -> f64 {
        let bhp = match term.bhp {
            CompletionBhp::Fixed(bhp) => bhp,
            CompletionBhp::Implicit(g) => self.implicit_wells[g].bhp_bar,
        };
        bhp + term.head_offset_bar
    }

    fn flows(&self, term: &CompletionTerm, cell_pressure_bar: f64) -> bool {
        let drawdown = cell_pressure_bar - self.connection_pressure(term);
        if term.injector {
            drawdown < 0.0
        } else {
            drawdown > 0.0
        }
    }

    /// A starting guess for the extended unknown vector.
    pub(crate) fn initial_guess(&self, cell_pressures: &[f64]) -> DVector<f64> {
        let mut x = DVector::<f64>::zeros(self.unknowns());
        for (i, p) in cell_pressures.iter().enumerate() {
            x[i] = *p;
        }
        for (g, well) in self.implicit_wells.iter().enumerate() {
            x[self.n_cells + g] = well.bhp_bar;
        }
        for (g, well) in self.shared_bhp_producers.iter().enumerate() {
            x[self.shared_row(g)] = well.assembled.bhp_bar;
        }
        x
    }

    /// Add the active well terms to a copy of the cell operator.
    ///
    /// `vals`/`rhs` hold the cell rows. Returns the extended triplets, right-hand side and
    /// Jacobi preconditioner. Well rows are scaled so their diagonal `Σ PI` is positive:
    /// `Σ PI_k·(bhp + head_k − p_k) = −Q`.
    pub(crate) fn assemble(
        &self,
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
        for well in &self.bounded_producers {
            match well.assembled_constraint {
                ProducerConstraint::Shut => {}
                ProducerConstraint::Bhp => {
                    vals[diag_positions[well.cell]] += well.productivity_index;
                    b[well.cell] += well.productivity_index * well.connection_limit_bar;
                }
                ProducerConstraint::Rate => b[well.cell] -= well.target_m3_day,
            }
        }
        let mut well_diag = vec![0.0f64; self.implicit_wells.len()];

        for (term, _) in self.terms.iter().zip(&self.active).filter(|(_, on)| **on) {
            let pi = term.productivity_index;
            vals[diag_positions[term.cell]] += pi;
            match term.bhp {
                CompletionBhp::Implicit(g) if !self.implicit_wells[g].limited => {
                    let well_row = self.n_cells + g;
                    rows.push(term.cell);
                    cols.push(well_row);
                    vals.push(-pi);
                    b[term.cell] += pi * term.head_offset_bar;
                    rows.push(well_row);
                    cols.push(term.cell);
                    vals.push(-pi);
                    well_diag[g] += pi;
                    b[well_row] -= pi * term.head_offset_bar;
                }
                _ => b[term.cell] += pi * self.connection_pressure(term),
            }
        }
        for (g, well) in self.implicit_wells.iter().enumerate() {
            let well_row = self.n_cells + g;
            rows.push(well_row);
            cols.push(well_row);
            if well.limited || well_diag[g] <= 0.0 {
                // Held at a known BHP: the row just pins the unknown.
                vals.push(1.0);
                b[well_row] = well.bhp_bar;
            } else {
                vals.push(well_diag[g]);
                b[well_row] -= well.target_m3_day;
            }
        }
        for (g, well) in self.shared_bhp_producers.iter().enumerate() {
            let well_row = self.shared_row(g);
            let state = &well.assembled;
            let (diagonal, coefficients) = well.row(state);
            let on_rate = !state.limited && !state.is_shut();
            b[well_row] = if on_rate { -well.target } else { state.bhp_bar };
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

    /// Re-derive the shared-BHP producers' control and flowing completions. Returns whether to
    /// re-solve. The volume solve evaluates both again, so this need not settle, but it subtracts
    /// the assembled slopes: call this only when `assemble` follows.
    pub(crate) fn update_shared_bhp_producers(&mut self, solution: &DVector<f64>) -> bool {
        let mut changed = false;
        for well in &mut self.shared_bhp_producers {
            let next = well.state_at(&solution.as_slice()[..self.n_cells]);
            if next.same_branch(&well.assembled) {
                continue;
            }
            // As for a single completion: a long trial on rate can drain every completion's cell
            // past the floor, and a shut one can refill past the target. Visit the sloped floor
            // branch between them.
            let jumped = (!well.assembled.limited && next.is_shut())
                || (well.assembled.is_shut() && !next.limited);
            well.assembled = if jumped && well.target > 0.0 {
                well.open_at_limit()
            } else {
                next
            };
            changed = true;
        }
        changed
    }

    /// Update the single-completion producers' pressure branches. Returns whether to re-solve.
    pub(crate) fn update_bounded_producers(&mut self, solution: &DVector<f64>) -> bool {
        let mut changed = false;
        for well in &mut self.bounded_producers {
            // Both branches give the same zero source for a zero target.
            if well.target_m3_day == 0.0 {
                continue;
            }
            let current = well.assembled_constraint;
            let next = well.constraint(solution[well.cell]);
            if next != current {
                // Visit the sloped BHP branch between the two constant-rate branches.
                // A long trial on rate can otherwise jump across the whole BHP range.
                well.assembled_constraint = match (current, next) {
                    (ProducerConstraint::Shut, ProducerConstraint::Rate)
                    | (ProducerConstraint::Rate, ProducerConstraint::Shut) => {
                        ProducerConstraint::Bhp
                    }
                    _ => next,
                };
                changed = true;
            }
        }
        changed
    }

    /// Take the solved BHPs, apply BHP-limit switches and re-derive the active set. Returns
    /// whether anything changed, i.e. whether the system must be solved again.
    pub(crate) fn update(&mut self, solution: &DVector<f64>) -> bool {
        let mut changed = false;
        for g in 0..self.implicit_wells.len() {
            let well = &mut self.implicit_wells[g];
            if well.limited {
                continue;
            }
            let bhp = solution[self.n_cells + g];
            if bhp > well.bhp_limit_bar {
                well.limited = true;
                well.bhp_bar = well.bhp_limit_bar;
                changed = true;
            } else {
                well.bhp_bar = bhp;
            }
        }
        for t in 0..self.terms.len() {
            let flows = self.flows(&self.terms[t], solution[self.terms[t].cell]);
            if flows != self.active[t] {
                self.active[t] = flows;
                changed = true;
            }
        }
        changed
    }

    /// Set the implicit BHPs from a Newton iterate without touching the active set.
    pub(crate) fn set_bhps(&mut self, x: &DVector<f64>) {
        for g in 0..self.implicit_wells.len() {
            if !self.implicit_wells[g].limited {
                self.implicit_wells[g].bhp_bar = x[self.n_cells + g];
            }
        }
    }

    /// This substep's controls with every implicit well's completions on its solved BHP.
    pub(crate) fn step_controls(
        &self,
        well_controls: &[Option<ResolvedWellControl>],
    ) -> Vec<Option<ResolvedWellControl>> {
        let mut controls = well_controls.to_vec();
        for well in &self.implicit_wells {
            for &t in &well.terms {
                if let Some(control) = controls[self.terms[t].entry].as_mut() {
                    control.decision = WellControlDecision::Bhp {
                        bhp_bar: well.bhp_bar,
                    };
                    control.bhp_limited = control.bhp_limited || well.limited;
                    control.flowing_bhp = Some(well.bhp_bar);
                }
            }
        }
        controls
    }

    /// Apply the bounded producers' rate and BHP limits at the pressure used by transport.
    pub(crate) fn bounded_producer_controls(
        &self,
        pressures: &[f64],
        controls: &mut [Option<ResolvedWellControl>],
    ) {
        for well in &self.bounded_producers {
            if let Some(control) = &mut controls[well.entry] {
                let rate_controlled =
                    well.constraint(pressures[well.cell]) == ProducerConstraint::Rate;
                control.bhp_limited = !rate_controlled;
                control.decision = if rate_controlled {
                    WellControlDecision::Rate {
                        q_m3_day: well.target_m3_day,
                    }
                } else {
                    WellControlDecision::Bhp {
                        bhp_bar: well.bhp_limit_bar,
                    }
                };
            }
        }
        for well in &self.shared_bhp_producers {
            let state = well.state_at(pressures);
            for (completion, slope) in well.completions.iter().zip(&state.slopes) {
                if let Some(control) = &mut controls[completion.entry] {
                    control.bhp_limited = state.limited;
                    control.flowing_bhp = Some(state.bhp_bar);
                    control.decision = if state.limited {
                        WellControlDecision::Bhp {
                            bhp_bar: state.bhp_bar,
                        }
                    } else {
                        let drawdown = SharedBhpProducer::datum_pressure(completion, pressures)
                            - state.bhp_bar;
                        WellControlDecision::Rate {
                            q_m3_day: slope * drawdown,
                        }
                    };
                }
            }
        }
    }

    /// Replace the assembled producer slopes with the derivatives at the current iterate.
    pub(crate) fn correct_bounded_producer_slopes(
        &self,
        pressures: &[f64],
        vals: &mut [f64],
        diag_positions: &[usize],
        diag_inv: &mut DVector<f64>,
    ) {
        for well in &self.bounded_producers {
            let slope = well.slope(well.constraint(pressures[well.cell]));
            let diag = &mut vals[diag_positions[well.cell]];
            *diag += slope - well.slope(well.assembled_constraint);
            diag_inv[well.cell] = if diag.abs() > f64::EPSILON {
                1.0 / *diag
            } else {
                1.0
            };
        }
        for well in &self.shared_bhp_producers {
            let state = well.state_at(pressures);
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

    /// Write the shared-BHP producers' rows and couplings at the current iterate into the
    /// correction matrix. Their BHP is exact at every iterate, so these rows have no residual:
    /// on rate they give the BHP change that keeps the target, at the floor they hold it.
    pub(crate) fn correct_shared_bhp_rows(
        &self,
        pressures: &[f64],
        matrix: &mut CsMat<f64>,
        diag_inv: &mut DVector<f64>,
    ) {
        for (g, well) in self.shared_bhp_producers.iter().enumerate() {
            let well_row = self.shared_row(g);
            let state = well.state_at(pressures);
            let (diagonal, coefficients) = well.row(&state);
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

    /// Newton residual `Σ q_k − Q` [m³/day] of each implicit well's rate, in unknown order,
    /// where `q_k` is the rate transport applies. A well held at its limit has none.
    pub(crate) fn rate_residuals(
        &self,
        sim: &ReservoirSimulator,
        cell_pressures: &DVector<f64>,
    ) -> Vec<f64> {
        self.implicit_wells
            .iter()
            .map(|well| {
                if well.limited {
                    return 0.0;
                }
                let produced: f64 = well
                    .terms
                    .iter()
                    .map(|&t| {
                        let term = &self.terms[t];
                        sim.completion_rate_for_bhp(
                            &sim.wells[term.entry],
                            cell_pressures[term.cell],
                            well.bhp_bar,
                        )
                        .unwrap_or(0.0)
                    })
                    .sum();
                produced - well.target_m3_day
            })
            .collect()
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
        let mut implicit_wells: Vec<ImplicitRateWell> = Vec::new();
        let mut implicit_keys: Vec<WellControlGroupKey> = Vec::new();
        let mut fixed_rate_entries = Vec::new();
        let mut bounded_producers = Vec::new();
        let mut shared_bhp_producers = Vec::new();

        for (entry, well) in self.wells.iter().enumerate() {
            let Some(control) = well_controls[entry] else {
                continue;
            };
            let cell = self.idx(well.i, well.j, well.k);
            let config = self.well_control_config(well);
            let group = self.well_control_group_indices(well);
            if !well.injector && config.rate_controlled && group.len() > 1 {
                // One system per physical well, built at its first completion.
                if group[0] == entry {
                    shared_bhp_producers.push(self.shared_bhp_producer(
                        &group,
                        &config,
                        well_controls,
                    ));
                }
                continue;
            }
            if !well.injector
                && config.rate_controlled
                && config.bhp_limit.is_finite()
                && well.productivity_index.is_finite()
                && well.productivity_index > 0.0
            {
                // Transport uses the initial oil fraction and FVF, so freeze the
                // surface-to-reservoir conversion here as it does for a fixed rate.
                let target_m3_day = match config.target_surface_rate_m3_day {
                    Some(0.0) => 0.0,
                    Some(target_oil) => {
                        let state = self.producer_control_state_from_resolved_control(
                            well,
                            control,
                            &self.pressure,
                        );
                        target_oil * state.oil_fvf / state.oil_fraction
                    }
                    None => config.target_rate_m3_day.unwrap_or(0.0),
                };
                if target_m3_day.is_finite() && target_m3_day >= 0.0 {
                    let mut bounded = BoundedProducer {
                        entry,
                        cell,
                        productivity_index: well.productivity_index,
                        connection_limit_bar: well.connection_pressure_bar(config.bhp_limit),
                        bhp_limit_bar: config.bhp_limit,
                        target_m3_day,
                        assembled_constraint: ProducerConstraint::Shut,
                    };
                    bounded.assembled_constraint = bounded.constraint(self.pressure[cell]);
                    bounded_producers.push(bounded);
                    continue;
                }
            }
            match control.decision {
                WellControlDecision::Disabled => {}
                WellControlDecision::Bhp { bhp_bar } => {
                    if well.productivity_index.is_finite() && bhp_bar.is_finite() {
                        terms.push(CompletionTerm {
                            entry,
                            cell,
                            productivity_index: well.productivity_index,
                            head_offset_bar: well.head_offset_bar,
                            injector: well.injector,
                            bhp: CompletionBhp::Fixed(bhp_bar),
                        });
                    }
                }
                WellControlDecision::Rate { q_m3_day } => {
                    let key = self.well_control_group_key(well);
                    let completions = self
                        .wells
                        .iter()
                        .enumerate()
                        .filter(|(other, candidate)| {
                            self.well_control_group_key(candidate) == key
                                && matches!(
                                    well_controls[*other].map(|c| c.decision),
                                    Some(WellControlDecision::Rate { .. })
                                )
                        })
                        .count();
                    let bhp_guess = control.flowing_bhp.unwrap_or(well.bhp);
                    if completions < 2
                        || !well.productivity_index.is_finite()
                        || !bhp_guess.is_finite()
                    {
                        fixed_rate_entries.push(entry);
                        continue;
                    }
                    let g = match implicit_keys.iter().position(|k| *k == key) {
                        Some(g) => g,
                        None => {
                            implicit_keys.push(key);
                            implicit_wells.push(ImplicitRateWell {
                                terms: Vec::new(),
                                target_m3_day: 0.0,
                                bhp_limit_bar: self.well_control_config(well).bhp_limit,
                                bhp_bar: bhp_guess,
                                limited: false,
                            });
                            implicit_wells.len() - 1
                        }
                    };
                    implicit_wells[g].terms.push(terms.len());
                    implicit_wells[g].target_m3_day += q_m3_day;
                    terms.push(CompletionTerm {
                        entry,
                        cell,
                        productivity_index: well.productivity_index,
                        head_offset_bar: well.head_offset_bar,
                        injector: well.injector,
                        bhp: CompletionBhp::Implicit(g),
                    });
                }
            }
        }

        let mut system = WellSystem {
            n_cells,
            terms,
            implicit_wells,
            active: Vec::new(),
            fixed_rate_entries,
            bounded_producers,
            shared_bhp_producers,
        };
        system.active = system
            .terms
            .iter()
            .map(|term| system.flows(term, self.pressure[term.cell]))
            .collect();
        system
    }

    /// The shared-BHP system of the rate producer whose completions are `group`.
    fn shared_bhp_producer(
        &self,
        group: &[usize],
        config: &WellControlConfig,
        well_controls: &[Option<ResolvedWellControl>],
    ) -> SharedBhpProducer {
        let completions = group
            .iter()
            .map(|&entry| {
                let well = &self.wells[entry];
                // Transport uses the substep-start phase split and FVF, so the target does too.
                let target_weight = match (config.target_surface_rate_m3_day, well_controls[entry])
                {
                    (Some(_), Some(control)) => {
                        let state = self.producer_control_state_from_resolved_control(
                            well,
                            control,
                            &self.pressure,
                        );
                        state.oil_fraction / state.oil_fvf
                    }
                    _ => 1.0,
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
        let mut producer = SharedBhpProducer {
            completions,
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
            },
        };
        producer.assembled = producer.state_at(&self.pressure);
        producer
    }
}
