//! Compositional fluid thermodynamics.
//!
//! This module is the EOS side of the compositional model described in
//! `docs/COMPOSITIONAL_FLUID_EXECUTION_PLAN_2026-09-14.md`. It owns component data, unit
//! conversion, and — as later tasks land — the Peng–Robinson EOS, phase stability, flash and
//! their derivatives.
//!
//! **It owns no simulation state.** Nothing here takes a `ReservoirSimulator`, reads a grid or
//! touches a well. That separation is what lets the thermodynamics be validated against an
//! external oracle on its own, which is the whole premise of the plan's C1–C6 sequence; a
//! function that needed the simulator to evaluate a fugacity could not be checked against
//! `opm/compositional/ptflash_fixtures.json`.
//!
//! Units inside this module are SI — Pa, K, mol, m³, kg/mol — without exception. The reservoir's
//! oil-field units stop at [`units`].
//!
//! The compositional simulator uses this module for the PR EOS, phase stability, PT flash,
//! equilibrium derivatives, LBC viscosity and surface separation. The thermodynamics gate
//! exercises these components independently of the simulator.

// Some standalone thermodynamic entry points are used only by the admission tests.
#![allow(dead_code)]

pub mod derivatives;
pub mod eos;
#[cfg(test)]
pub(crate) mod fixture;
pub mod flash;
pub mod pinned;
pub mod specification;
pub mod stability;
pub mod transport;
pub(crate) mod units;

#[cfg(test)]
mod derivative_tests;
#[cfg(test)]
mod eos_tests;
#[cfg(test)]
mod flash_tests;
#[cfg(test)]
pub(crate) mod spe3_tests;
#[cfg(test)]
mod stability_tests;
#[cfg(test)]
mod sweep_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod transport_tests;
