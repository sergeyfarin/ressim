//! Test-only entry points that take cell primaries.
//!
//! Production code evaluates each cell once per assembly and hands that evaluation to the faces
//! and wells (#263). A unit test of one face or one well starts from primaries, so these carry the
//! production names and evaluate the cells first. A cell that cannot be evaluated is a broken
//! test fixture, not a result, so it panics.

use super::accumulation::{CellEvaluation, evaluate_cell};
use super::flux::{self, FaceFlux, FluxError, Gravity};
use super::relperm::RelativePermeabilityModel;
use super::state::CompositionalCellState;
use super::wells::{
    self, CompositionalWell, RateConstraint, RateMeasure, WellError, WellEvaluation, WellResult,
};
use crate::fluid::specification::FluidSpecification;

fn evaluate(spec: &FluidSpecification, cell: (usize, &CompositionalCellState)) -> CellEvaluation {
    evaluate_cell(spec, cell.0, cell.1).expect("the fixture's cell evaluates")
}

fn evaluate_all(
    spec: &FluidSpecification,
    cells: &[CompositionalCellState],
) -> Vec<CellEvaluation> {
    cells
        .iter()
        .enumerate()
        .map(|cell| evaluate(spec, cell))
        .collect()
}

pub(crate) fn face_flux(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    geom_t: f64,
    gravity: Gravity,
    cell_i: (usize, &CompositionalCellState),
    cell_j: (usize, &CompositionalCellState),
) -> Result<FaceFlux, FluxError> {
    let (i, j) = (evaluate(spec, cell_i), evaluate(spec, cell_j));
    flux::face_flux(spec, relperm, geom_t, gravity, &i, &j)
}

pub(crate) fn well_source(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well: &CompositionalWell,
    cells: &[CompositionalCellState],
) -> Result<WellResult, WellError> {
    wells::well_source(spec, relperm, well, &evaluate_all(spec, cells))
}

pub(crate) fn well_source_at_bhp(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well: &CompositionalWell,
    cells: &[CompositionalCellState],
    bhp_bar: f64,
) -> Result<WellResult, WellError> {
    wells::well_source_at_bhp(spec, relperm, well, &evaluate_all(spec, cells), bhp_bar)
}

pub(crate) fn evaluate_well_control(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well: &CompositionalWell,
    cells: &[CompositionalCellState],
    bhp_bar: f64,
) -> Result<WellEvaluation, WellError> {
    wells::evaluate_well_control(spec, relperm, well, &evaluate_all(spec, cells), bhp_bar)
}

pub(crate) fn rate_constraint_at_bhp(
    spec: &FluidSpecification,
    relperm: &RelativePermeabilityModel,
    well: &CompositionalWell,
    cells: &[CompositionalCellState],
    bhp_bar: f64,
    target: f64,
    measure: RateMeasure,
) -> Result<RateConstraint, WellError> {
    let evaluations = evaluate_all(spec, cells);
    wells::rate_constraint_at_bhp(spec, relperm, well, &evaluations, bhp_bar, target, measure)
}
