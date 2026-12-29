//! Generic (differentiable) inter-cell flux evaluation.
//!
//! Mirrors `assembly::interface_flux_terms` / `interface_flux_contribution`,
//! written once over [`Scalar`] so it produces the plain flux with `f64` and
//! the exact Jacobian with `Ad<6>` — six slots because a face flux depends on
//! both neighboring cells' primary variables: `[p_i, sw_i, hc_i, p_j, sw_j,
//! hc_j]`. One evaluation with this seeding yields all four 3x3 sub-blocks
//! (i-i, i-j, j-i, j-j) of the face's contribution to the Jacobian.
//!
//! What a face reads from one cell depends on that cell alone, so it is evaluated once per cell
//! ([`FaceCellProps`]), with the cell's own three partials, and widened to six at the face.
//!
//! Upwind direction and phase regime are chosen on the *value* of the driving
//! quantity (potential difference, regime classification), matching the
//! existing scalar code's control flow exactly and keeping the frozen-regime,
//! frozen-upwind behavior expected within one Newton iteration.

#![allow(dead_code)]

use crate::ReservoirSimulator;
use crate::ad::{Ad, Scalar};
use crate::fim::properties::{CellProps, cell_props_generic};
use crate::fim::state::HydrocarbonState;
use crate::mobility::PhaseMobilitiesGeneric;

/// Per-face flux terms in standard-condition rate units (before multiplying by
/// `dt_days`), generic over `S`.
pub(crate) struct FaceFluxTermsGeneric<S> {
    pub(crate) flux_sc_day: [S; 3],
}

/// One neighboring cell's primary-variable inputs to a face flux evaluation.
#[derive(Clone, Copy)]
pub(crate) struct FaceCellInput<S> {
    pub(crate) p: S,
    pub(crate) sw: S,
    pub(crate) hydrocarbon_var: S,
    pub(crate) regime: HydrocarbonState,
    pub(crate) depth: f64,
    pub(crate) drsdt0_base_rs: Option<f64>,
}

/// Everything a face flux reads from one of its two cells.
///
/// It depends on that cell alone, so the assembler evaluates it once per cell and every face of
/// the cell reads the same value.
pub(crate) struct FaceCellProps<S> {
    p: S,
    depth: f64,
    /// `[water, oil, gas]` mass densities; `None` with gravity off, where nothing reads them.
    densities: Option<[S; 3]>,
    pcw: S,
    pcog: S,
    mobility: PhaseMobilitiesGeneric<S>,
    inverse_bw: S,
    rs: S,
    bo: S,
    bg: S,
}

/// Test-only count of cell evaluations on this thread (#265). Each [`Site`](cell_evaluation_count::Site)
/// is noted inside the function that evaluates, not in the assembler's loop, so an evaluation is
/// counted whoever asks for it.
#[cfg(test)]
pub(crate) mod cell_evaluation_count {
    use std::cell::Cell;

    #[derive(Clone, Copy)]
    pub(crate) enum Site {
        /// [`face_cell_props`], whoever calls it.
        FaceProps,
        /// `cell_accumulation_generic`, which evaluates a cell for its accumulation alone, where the
        /// assembler takes the accumulation from the properties its faces read.
        SeparateAccumulation,
    }

    thread_local! {
        static COUNTS: Cell<[usize; 2]> = const { Cell::new([0; 2]) };
    }

    pub(crate) fn note(site: Site) {
        COUNTS.with(|counts| {
            let mut next = counts.get();
            next[site as usize] += 1;
            counts.set(next);
        });
    }

    /// Returns the `[face props, separate accumulation]` counts since the last call and clears them.
    pub(crate) fn take() -> [usize; 2] {
        COUNTS.with(|counts| counts.replace([0; 2]))
    }
}

/// Evaluate [`FaceCellProps`] from a cell's pressure, water saturation and derived properties.
pub(crate) fn face_cell_props<S: Scalar>(
    sim: &ReservoirSimulator,
    p: S,
    sw: S,
    depth: f64,
    props: &CellProps<S>,
) -> FaceCellProps<S> {
    #[cfg(test)]
    cell_evaluation_count::note(cell_evaluation_count::Site::FaceProps);
    FaceCellProps {
        p,
        depth,
        densities: sim.gravity_enabled.then(|| {
            [
                sim.water_density_generic(p),
                sim.oil_density_generic(p, props.rs),
                sim.gas_density_generic(p),
            ]
        }),
        pcw: sim.pc.capillary_pressure_generic(sw, &sim.scal),
        pcog: gas_oil_capillary_pressure_generic(sim, props.sg),
        mobility: sim.phase_mobilities_for_state_generic(sw, props.sg, p, props.rs),
        inverse_bw: sim.water_inverse_fvf_generic(p),
        rs: props.rs,
        bo: props.bo,
        bg: props.bg,
    }
}

fn face_cell_props_from_input<S: Scalar>(
    sim: &ReservoirSimulator,
    cell: &FaceCellInput<S>,
) -> FaceCellProps<S> {
    let props = cell_props_generic(
        sim,
        cell.regime,
        cell.p,
        cell.sw,
        cell.hydrocarbon_var,
        cell.drsdt0_base_rs,
    );
    face_cell_props(sim, cell.p, cell.sw, cell.depth, &props)
}

/// Generic mirror of `assembly::interface_flux_terms`'s flux computation.
/// `geom_t` is the precomputed `DARCY_METRIC_FACTOR * geometric_transmissibility`
/// (purely geometric, independent of the current unknowns).
pub(crate) fn face_flux_terms_generic<S: Scalar>(
    sim: &ReservoirSimulator,
    geom_t: f64,
    i: &FaceCellInput<S>,
    j: &FaceCellInput<S>,
) -> FaceFluxTermsGeneric<S> {
    face_flux_from_props(
        geom_t,
        &face_cell_props_from_input(sim, i),
        &face_cell_props_from_input(sim, j),
        |x| x,
        |x| x,
    )
}

/// The face flux from its two cells' properties.
///
/// `C` is the scalar a cell was evaluated in and `S` the one the face needs; `lift_i` and
/// `lift_j` convert between them. They are the identity for a residual, and place each cell's
/// three partials in its own half of the six for a Jacobian.
fn face_flux_from_props<C: Scalar, S: Scalar>(
    geom_t: f64,
    i: &FaceCellProps<C>,
    j: &FaceCellProps<C>,
    lift_i: impl Fn(C) -> S,
    lift_j: impl Fn(C) -> S,
) -> FaceFluxTermsGeneric<S> {
    let gravity_head = |phase: usize| match (&i.densities, &j.densities) {
        (Some(rho_i), Some(rho_j)) => {
            gravity_head_generic(i.depth, j.depth, lift_i(rho_i[phase]), lift_j(rho_j[phase]))
        }
        _ => S::from_f64(0.0),
    };

    let dp = lift_i(i.p) - lift_j(j.p);
    let dphi_w = dp - (lift_i(i.pcw) - lift_j(j.pcw)) - gravity_head(0);
    let dphi_o = dp - gravity_head(1);
    let dphi_g = dp + (lift_i(i.pcog) - lift_j(j.pcog)) - gravity_head(2);

    // Upwind selection: branch on the value of the potential difference,
    // matching `interface_flux_terms`'s `dphi >= 0.0` convention exactly.
    let (mobility_w, inverse_bw) = if dphi_w.value() >= 0.0 {
        (lift_i(i.mobility.water), lift_i(i.inverse_bw))
    } else {
        (lift_j(j.mobility.water), lift_j(j.inverse_bw))
    };

    let (mobility_o, bo_o, rs_o) = if dphi_o.value() >= 0.0 {
        (lift_i(i.mobility.oil), lift_i(i.bo), lift_i(i.rs))
    } else {
        (lift_j(j.mobility.oil), lift_j(j.bo), lift_j(j.rs))
    };

    let (mobility_g, bg_g) = if dphi_g.value() >= 0.0 {
        (lift_i(i.mobility.gas), lift_i(i.bg))
    } else {
        (lift_j(j.mobility.gas), lift_j(j.bg))
    };

    let q_w_sc_day = mobility_w * dphi_w * geom_t * inverse_bw;
    let q_o_res_day = mobility_o * dphi_o * geom_t;
    let q_o_sc_day = q_o_res_day / bo_o.max_floor(1e-9);
    let q_g_free_sc_day = mobility_g * dphi_g * geom_t / bg_g.max_floor(1e-9);
    let q_g_dissolved_sc_day = q_o_sc_day * rs_o;
    let q_g_sc_day = q_g_free_sc_day + q_g_dissolved_sc_day;

    FaceFluxTermsGeneric {
        flux_sc_day: [q_w_sc_day, q_o_sc_day, q_g_sc_day],
    }
}

fn gravity_head_generic<S: Scalar>(depth_i: f64, depth_j: f64, rho_i: S, rho_j: S) -> S {
    let density_avg = (rho_i + rho_j) * 0.5;
    density_avg * (9.80665 * (depth_i - depth_j) * 1e-5)
}

fn gas_oil_capillary_pressure_generic<S: Scalar>(sim: &ReservoirSimulator, sg: S) -> S {
    match (&sim.pc_og, &sim.scal_3p) {
        (Some(pc), Some(rock)) => pc.capillary_pressure_og_generic(sg, rock),
        _ => S::from_f64(0.0),
    }
}

/// Assemble the four 3x3 Jacobian sub-blocks of one face's contribution to the
/// residual, in the partials `[p_i, sw_i, hc_i, p_j, sw_j, hc_j]`.
///
/// Convention (matching `assembly::interface_flux_contribution`): cell `i`'s
/// three equations receive `+flux_sc_day * dt_days`; cell `j`'s receive the
/// negation. Returns `(block_ii, block_ij, block_ji, block_jj)` where
/// `block_xy[eq][var]` is `d(residual_x[eq]) / d(unknown_y[var])`.
#[allow(clippy::type_complexity)]
pub(crate) fn face_flux_jacobian_blocks(
    geom_t: f64,
    dt_days: f64,
    i: &FaceCellProps<Ad<3>>,
    j: &FaceCellProps<Ad<3>>,
) -> ([[f64; 3]; 3], [[f64; 3]; 3], [[f64; 3]; 3], [[f64; 3]; 3]) {
    let terms = face_flux_from_props(geom_t, i, j, |x| x.embed::<6>(0), |x| x.embed::<6>(3));

    let mut block_ii = [[0.0; 3]; 3];
    let mut block_ij = [[0.0; 3]; 3];
    let mut block_ji = [[0.0; 3]; 3];
    let mut block_jj = [[0.0; 3]; 3];

    for (eq, flux) in terms.flux_sc_day.iter().enumerate() {
        let d = flux.deriv();
        for v in 0..3 {
            block_ii[eq][v] = d[v] * dt_days;
            block_ij[eq][v] = d[3 + v] * dt_days;
            block_ji[eq][v] = -d[v] * dt_days;
            block_jj[eq][v] = -d[3 + v] * dt_days;
        }
    }

    (block_ii, block_ij, block_ji, block_jj)
}

/// [`face_flux_jacobian_blocks`] for two cells whose properties are not at hand, as in a test or
/// an audit of one face.
#[cfg(test)]
#[allow(clippy::type_complexity)]
pub(crate) fn face_flux_jacobian_blocks_from_inputs(
    sim: &ReservoirSimulator,
    geom_t: f64,
    dt_days: f64,
    i: &FaceCellInput<f64>,
    j: &FaceCellInput<f64>,
) -> ([[f64; 3]; 3], [[f64; 3]; 3], [[f64; 3]; 3], [[f64; 3]; 3]) {
    let evaluate = |cell: &FaceCellInput<f64>| {
        let seeded = FaceCellInput {
            p: Ad::<3>::variable(cell.p, 0),
            sw: Ad::<3>::variable(cell.sw, 1),
            hydrocarbon_var: Ad::<3>::variable(cell.hydrocarbon_var, 2),
            regime: cell.regime,
            depth: cell.depth,
            drsdt0_base_rs: cell.drsdt0_base_rs,
        };
        face_cell_props_from_input(sim, &seeded)
    };
    face_flux_jacobian_blocks(geom_t, dt_days, &evaluate(i), &evaluate(j))
}

/// Plain-`f64` face residual contribution `[i_water, i_oil, i_gas, j_water,
/// j_oil, j_gas]`.
pub(crate) fn face_flux_residual(
    geom_t: f64,
    dt_days: f64,
    i: &FaceCellProps<f64>,
    j: &FaceCellProps<f64>,
) -> [f64; 6] {
    let f = face_flux_from_props(geom_t, i, j, |x| x, |x| x).flux_sc_day;
    [
        f[0] * dt_days,
        f[1] * dt_days,
        f[2] * dt_days,
        -f[0] * dt_days,
        -f[1] * dt_days,
        -f[2] * dt_days,
    ]
}

/// [`face_flux_residual`] for two cells whose properties are not at hand: one face of the residual
/// breakdown, or a numerical-Jacobian comparison.
pub(crate) fn face_flux_residual_f64(
    sim: &ReservoirSimulator,
    geom_t: f64,
    dt_days: f64,
    i: &FaceCellInput<f64>,
    j: &FaceCellInput<f64>,
) -> [f64; 6] {
    face_flux_residual(
        geom_t,
        dt_days,
        &face_cell_props_from_input(sim, i),
        &face_cell_props_from_input(sim, j),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ReservoirSimulator;
    use crate::fim::numjac::{assert_jacobian_matches, central_difference_jacobian};
    use crate::pvt::{PvtRow, PvtTable};

    fn three_phase_sim(gravity: bool, capillary: bool) -> ReservoirSimulator {
        let mut sim = ReservoirSimulator::new(2, 1, 1, 0.2);
        sim.set_three_phase_mode_enabled(true);
        sim.set_gravity_enabled(gravity);
        sim.pvt_table = Some(PvtTable::new(
            vec![
                PvtRow {
                    p_bar: 100.0,
                    rs_m3m3: 10.0,
                    bo_m3m3: 1.1,
                    mu_o_cp: 1.2,
                    bg_m3m3: 0.01,
                    mu_g_cp: 0.02,
                },
                PvtRow {
                    p_bar: 200.0,
                    rs_m3m3: 20.0,
                    bo_m3m3: 1.0,
                    mu_o_cp: 1.1,
                    bg_m3m3: 0.005,
                    mu_g_cp: 0.02,
                },
            ],
            sim.pvt.c_o,
        ));
        sim.set_three_phase_rel_perm_props(
            0.1, 0.1, 0.05, 0.05, 0.15, 2.0, 2.0, 2.0, 1.0, 1.0, 1.0,
        )
        .unwrap();
        if capillary {
            sim.set_gas_oil_capillary_params(2.0, 2.0).unwrap();
        }
        sim
    }

    fn input(p: f64, sw: f64, hc: f64, regime: HydrocarbonState, depth: f64) -> FaceCellInput<f64> {
        FaceCellInput {
            p,
            sw,
            hydrocarbon_var: hc,
            regime,
            depth,
            drsdt0_base_rs: None,
        }
    }

    /// One face-flux gate: AD-derived 4-block Jacobian must match the central-
    /// difference reference for the packed 6-unknown / 6-equation face system.
    fn flux_gate(gravity: bool, capillary: bool, i: FaceCellInput<f64>, j: FaceCellInput<f64>) {
        let sim = three_phase_sim(gravity, capillary);
        let geom_t = 3.5_f64;
        let dt_days = 0.4_f64;

        let (bii, bij, bji, bjj) =
            face_flux_jacobian_blocks_from_inputs(&sim, geom_t, dt_days, &i, &j);
        let mut analytic = vec![vec![0.0; 6]; 6];
        for eq in 0..3 {
            for v in 0..3 {
                analytic[eq][v] = bii[eq][v];
                analytic[eq][3 + v] = bij[eq][v];
                analytic[3 + eq][v] = bji[eq][v];
                analytic[3 + eq][3 + v] = bjj[eq][v];
            }
        }

        let x0 = [i.p, i.sw, i.hydrocarbon_var, j.p, j.sw, j.hydrocarbon_var];
        let residual = |x: &[f64]| {
            let i2 = FaceCellInput {
                p: x[0],
                sw: x[1],
                hydrocarbon_var: x[2],
                ..i
            };
            let j2 = FaceCellInput {
                p: x[3],
                sw: x[4],
                hydrocarbon_var: x[5],
                ..j
            };
            face_flux_residual_f64(&sim, geom_t, dt_days, &i2, &j2).to_vec()
        };
        let numerical = central_difference_jacobian(&x0, 6, residual);

        assert_jacobian_matches(&analytic, &numerical, 1e-6, 1e-9);
    }

    #[test]
    fn flux_gate_no_gravity_no_capillary_i_upwind() {
        // p_i > p_j -> flow from i to j, cell i upwind for all phases.
        flux_gate(
            false,
            false,
            input(160.0, 0.3, 0.1, HydrocarbonState::Saturated, 0.0),
            input(140.0, 0.25, 0.08, HydrocarbonState::Saturated, 0.0),
        );
    }

    #[test]
    fn flux_gate_no_gravity_no_capillary_j_upwind() {
        // p_j > p_i -> flow from j to i, cell j upwind for all phases.
        flux_gate(
            false,
            false,
            input(140.0, 0.25, 0.08, HydrocarbonState::Saturated, 0.0),
            input(160.0, 0.3, 0.1, HydrocarbonState::Saturated, 0.0),
        );
    }

    #[test]
    fn flux_gate_with_gravity_and_capillary() {
        flux_gate(
            true,
            true,
            input(160.0, 0.3, 0.1, HydrocarbonState::Saturated, 1000.0),
            input(150.0, 0.25, 0.08, HydrocarbonState::Saturated, 1010.0),
        );
    }

    #[test]
    fn flux_gate_undersaturated_cells() {
        flux_gate(
            false,
            false,
            input(160.0, 0.3, 12.0, HydrocarbonState::Undersaturated, 0.0),
            input(150.0, 0.25, 11.0, HydrocarbonState::Undersaturated, 0.0),
        );
    }

    /// The generic f64 flux path must reproduce `assembly::interface_flux_terms`
    /// on a real grid, so the AD path shares a single source of truth with the
    /// existing residual (mirrors the Phase 1 accumulation parity check).
    #[test]
    fn generic_f64_flux_matches_assembly_interface_flux_terms() {
        use crate::fim::assembly::{self, DARCY_METRIC_FACTOR};
        use crate::fim::state::{FimCellState, FimState};

        let sim = three_phase_sim(true, true);
        let state = FimState {
            cells: vec![
                FimCellState {
                    pressure_bar: 160.0,
                    sw: 0.3,
                    hydrocarbon_var: 0.1,
                    regime: HydrocarbonState::Saturated,
                },
                FimCellState {
                    pressure_bar: 150.0,
                    sw: 0.25,
                    hydrocarbon_var: 0.08,
                    regime: HydrocarbonState::Saturated,
                },
            ],
            well_bhp: Vec::new(),
            perforation_primaries: Vec::new(),
        };

        let derived_0 = state.derive_cell(&sim, 0);
        let derived_1 = state.derive_cell(&sim, 1);
        let legacy =
            assembly::interface_flux_terms(&sim, &state, 0, 1, 'x', 0, 0, &derived_0, &derived_1)
                .expect("nonzero transmissibility");

        let geom_t = DARCY_METRIC_FACTOR * sim.geometric_transmissibility(0, 1, 'x');
        let i = input(
            160.0,
            0.3,
            0.1,
            HydrocarbonState::Saturated,
            sim.depth_at_k(0),
        );
        let j = input(
            150.0,
            0.25,
            0.08,
            HydrocarbonState::Saturated,
            sim.depth_at_k(0),
        );
        let generic = face_flux_terms_generic(&sim, geom_t, &i, &j);

        for phase in 0..3 {
            assert!(
                (legacy.flux_sc_day[phase] - generic.flux_sc_day[phase]).abs() < 1e-12,
                "phase {phase}: legacy={} generic={}",
                legacy.flux_sc_day[phase],
                generic.flux_sc_day[phase]
            );
        }
    }

    /// The middle of the two-phase relperm-table segment that contains `target`.
    ///
    /// The two-phase FIM path interpolates Corey through `fim_corey_table_points`
    /// equally spaced knots (#59), so `dk/dSw` jumps at every knot. A central
    /// difference that straddles a knot averages the two segment slopes while AD
    /// takes one, and the gate then fails on the fixture, not on the flux (#193:
    /// `Sw = 0.15` is knot 16 of the 257-knot default). Snapping to a segment
    /// midpoint keeps the probe inside one segment whatever the knot count.
    fn mid_segment_sw(sim: &ReservoirSimulator, target: f64) -> f64 {
        let points = sim.fim_corey_table_points;
        if points < 2 {
            return target;
        }
        let lo = sim.scal.s_wc;
        let step = (1.0 - sim.scal.s_or - lo) / ((points - 1) as f64);
        lo + (((target - lo) / step).floor() + 0.5) * step
    }

    /// AD-vs-numerical gate for the TWO-PHASE flux path (`three_phase_mode =
    /// false`) -- every prior flux gate used a three-phase fixture; this is
    /// the untested branch relevant to `water-pressure`-style scenarios.
    #[test]
    fn flux_gate_two_phase_with_capillary() {
        let sim = ReservoirSimulator::new(2, 1, 1, 0.2);
        assert!(!sim.three_phase_mode);
        let geom_t = 3.5_f64;
        let dt_days = 0.4_f64;

        // Off the relperm-table knots; see `mid_segment_sw`.
        let sw_i = mid_segment_sw(&sim, 0.15);
        let sw_j = mid_segment_sw(&sim, 0.12);
        let i = input(310.0, sw_i, 0.0, HydrocarbonState::Saturated, 0.0);
        let j = input(290.0, sw_j, 0.0, HydrocarbonState::Saturated, 0.0);

        let (bii, bij, bji, bjj) =
            face_flux_jacobian_blocks_from_inputs(&sim, geom_t, dt_days, &i, &j);
        let mut analytic = vec![vec![0.0; 6]; 6];
        for eq in 0..3 {
            for v in 0..3 {
                analytic[eq][v] = bii[eq][v];
                analytic[eq][3 + v] = bij[eq][v];
                analytic[3 + eq][v] = bji[eq][v];
                analytic[3 + eq][3 + v] = bjj[eq][v];
            }
        }

        let x0 = [i.p, i.sw, i.hydrocarbon_var, j.p, j.sw, j.hydrocarbon_var];
        let residual = |x: &[f64]| {
            let i2 = FaceCellInput {
                p: x[0],
                sw: x[1],
                hydrocarbon_var: x[2],
                ..i
            };
            let j2 = FaceCellInput {
                p: x[3],
                sw: x[4],
                hydrocarbon_var: x[5],
                ..j
            };
            face_flux_residual_f64(&sim, geom_t, dt_days, &i2, &j2).to_vec()
        };
        let numerical = central_difference_jacobian(&x0, 6, residual);

        assert_jacobian_matches(&analytic, &numerical, 1e-6, 1e-9);
    }

    /// #265: a cell evaluated once with its own three partials, then widened at the face, gives the
    /// same bits as carrying all six partials through every property.
    #[test]
    fn cell_partials_widened_at_the_face_equal_six_partials_throughout() {
        use HydrocarbonState::{Saturated, Undersaturated};
        let geom_t = 3.5_f64;
        let dt_days = 0.4_f64;
        let mut two_phase = ReservoirSimulator::new(2, 1, 1, 0.2);
        two_phase.set_gravity_enabled(true);
        let cases = [
            // Either cell upwind, with and without gravity and capillary pressure.
            (
                three_phase_sim(false, false),
                input(160.0, 0.3, 0.1, Saturated, 0.0),
                input(140.0, 0.25, 0.08, Saturated, 0.0),
            ),
            (
                three_phase_sim(true, true),
                input(150.0, 0.25, 0.08, Saturated, 1010.0),
                input(160.0, 0.3, 0.1, Saturated, 1000.0),
            ),
            (
                three_phase_sim(true, true),
                input(160.0, 0.3, 12.0, Undersaturated, 1000.0),
                input(150.0, 0.25, 0.08, Saturated, 1001.0),
            ),
            (
                two_phase,
                input(310.0, 0.31, 0.0, Saturated, 1000.0),
                input(290.0, 0.12, 0.0, Saturated, 1001.0),
            ),
        ];
        for (idx, (sim, i, j)) in cases.iter().enumerate() {
            let seed = |cell: &FaceCellInput<f64>, offset: usize| FaceCellInput {
                p: Ad::<6>::variable(cell.p, offset),
                sw: Ad::<6>::variable(cell.sw, offset + 1),
                hydrocarbon_var: Ad::<6>::variable(cell.hydrocarbon_var, offset + 2),
                regime: cell.regime,
                depth: cell.depth,
                drsdt0_base_rs: cell.drsdt0_base_rs,
            };
            let six = face_flux_terms_generic(sim, geom_t, &seed(i, 0), &seed(j, 3)).flux_sc_day;
            let (ii, ij, ji, jj) =
                face_flux_jacobian_blocks_from_inputs(sim, geom_t, dt_days, i, j);
            assert!(six.iter().any(|flux| flux.value() != 0.0), "case {idx}");
            for eq in 0..3 {
                for var in 0..3 {
                    let (own, other) = (six[eq].d(var) * dt_days, six[eq].d(3 + var) * dt_days);
                    assert_eq!(ii[eq][var], own, "case {idx} ii[{eq}][{var}]");
                    assert_eq!(ij[eq][var], other, "case {idx} ij[{eq}][{var}]");
                    assert_eq!(ji[eq][var], -own, "case {idx} ji[{eq}][{var}]");
                    assert_eq!(jj[eq][var], -other, "case {idx} jj[{eq}][{var}]");
                }
            }
        }
    }

    /// WATER-015 source-parity gate for Flow's TPFA linearizer contract.
    ///
    /// Flow seeds only the current ("interior") cell, adds that derivative as one
    /// global matrix column to both residual rows, and later visits the opposite
    /// orientation to assemble the neighbor column.  Its scalar exterior mobility
    /// is therefore not a dropped derivative.  The two focused passes must equal
    /// ResSim's single six-variable face AD evaluation, including rounded SWOF.
    #[test]
    fn water015_two_focused_tpfa_passes_equal_paired_face_ad() {
        let mut sim = ReservoirSimulator::new(2, 1, 1, 0.2);
        sim.set_fim_opm_water_heavy_swof(true);
        sim.set_gravity_enabled(true);
        let geom_t = 3.5_f64;
        let dt_days = 1.0_f64;
        let i = input(342.0, 0.44, 0.0, HydrocarbonState::Saturated, 1000.0);
        let j = input(318.0, 0.27, 0.0, HydrocarbonState::Saturated, 1001.0);

        let paired = face_flux_jacobian_blocks_from_inputs(&sim, geom_t, dt_days, &i, &j);

        let focused = |focus_i: bool| {
            let lift = |cell: FaceCellInput<f64>, offset: usize| FaceCellInput {
                p: Ad::<3>::variable(cell.p, offset),
                sw: Ad::<3>::variable(cell.sw, offset + 1),
                hydrocarbon_var: Ad::<3>::variable(cell.hydrocarbon_var, offset + 2),
                regime: cell.regime,
                depth: cell.depth,
                drsdt0_base_rs: cell.drsdt0_base_rs,
            };
            let constant = |cell: FaceCellInput<f64>| FaceCellInput {
                p: Ad::<3>::constant(cell.p),
                sw: Ad::<3>::constant(cell.sw),
                hydrocarbon_var: Ad::<3>::constant(cell.hydrocarbon_var),
                regime: cell.regime,
                depth: cell.depth,
                drsdt0_base_rs: cell.drsdt0_base_rs,
            };
            let (i_ad, j_ad) = if focus_i {
                (lift(i, 0), constant(j))
            } else {
                (constant(i), lift(j, 0))
            };
            let flux = face_flux_terms_generic(&sim, geom_t, &i_ad, &j_ad);
            let mut positive = [[0.0; 3]; 3];
            let mut negative = [[0.0; 3]; 3];
            for (eq, value) in flux.flux_sc_day.iter().enumerate() {
                for var in 0..3 {
                    positive[eq][var] = value.d(var) * dt_days;
                    negative[eq][var] = -positive[eq][var];
                }
            }
            (positive, negative)
        };

        let (row_i_col_i, row_j_col_i) = focused(true);
        let (row_i_col_j, row_j_col_j) = focused(false);
        assert_eq!(row_i_col_i, paired.0);
        assert_eq!(row_i_col_j, paired.1);
        assert_eq!(row_j_col_i, paired.2);
        assert_eq!(row_j_col_j, paired.3);
    }
}
