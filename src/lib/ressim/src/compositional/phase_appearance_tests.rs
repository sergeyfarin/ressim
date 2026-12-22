//! #218: does the second phase appear where and when it should as producer BHP is varied across
//! the saturation pressure? (`comp_depletion_appearance_*`)
//!
//! One closed cell, single-phase liquid at 150 bar, one producer on BHP control, swept over the
//! BHP ladder in `opm/compositional/depletion/appearance/study.json`. Until the second phase
//! appears the cell's composition cannot change, so it must appear at the saturation pressure of
//! the initial mixture at every BHP below it, and never at a BHP above it. Two oracles, both OPM:
//!
//! 1. `saturation_pressure.json`: the bisected PTFlash stability test. Static; no transport code.
//! 2. `reference.json`: `flowexp_comp` on the same ladder at the same timesteps.
//!
//! Every variant runs on two fluids. `deck` is the committed deck's, which #218 studies. `pinned`
//! is `pinned-ternary`, whose critical constants are rounder; it is the only ternary the worker
//! accepts, so it is what the browser can run. Both go through the same worker payload. Results
//! and verdicts: `docs/COMPOSITIONAL_VALIDATION.md` → #218.

use super::api::{CaseConfig, CompositionalCase, Snapshot, WellControlConfig};
use super::reference_tests::deck_fluid;
use crate::fluid::flash::{FlashState, PhaseState, flash};
use crate::fluid::specification::FluidSpecification;
use crate::fluid::units::bar_to_pa;
use serde::Deserialize;
use serde_json::{Value, json};

/// The ladder. One file for the engine, the worker, the decks and the judge.
#[derive(Debug, Deserialize)]
struct Study {
    schema: String,
    payload: Value,
    /// Every batch's steps are divided by each of these.
    levels: Vec<usize>,
    variants: Vec<Variant>,
}

#[derive(Debug, Deserialize)]
struct Variant {
    key: String,
    bhp_bar: f64,
    batches: Vec<Batch>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
struct Batch {
    steps: usize,
    dt_days: f64,
}

/// Which critical constants a run uses.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Fluid {
    Deck,
    Pinned,
}

impl Fluid {
    const ALL: [Self; 2] = [Self::Deck, Self::Pinned];

    fn key(self) -> &'static str {
        match self {
            Self::Deck => "deck",
            Self::Pinned => "pinned",
        }
    }
}

/// One accepted engine step.
struct Row {
    snapshot: Snapshot,
    /// The reservoir flash at the accepted state.
    state: FlashState,
    /// The step ended at a report time.
    report: bool,
    attempts: usize,
    newton_iterations: usize,
}

struct Run {
    initial: Snapshot,
    rows: Vec<Row>,
    /// Why the run stopped short of its horizon.
    failure: Option<String>,
}

impl Run {
    /// Index of the first accepted step with a second phase.
    fn appearance(&self) -> Option<usize> {
        self.rows
            .iter()
            .position(|r| r.state.phase_state == PhaseState::TwoPhase)
    }

    /// `|initial + cumulative well moles - inventory| / initial`, worst component and step.
    fn worst_closure(&self) -> f64 {
        let mut worst = 0.0f64;
        for row in &self.rows {
            for (i, initial) in self.initial.inventory.iter().enumerate() {
                let expected = initial + row.snapshot.cumulative_well_moles[0][i];
                worst = worst.max((expected - row.snapshot.inventory[i]).abs() / initial);
            }
        }
        worst
    }
}

fn case_for(study: &Study, variant: &Variant, fluid: Fluid) -> CompositionalCase {
    let mut config: CaseConfig =
        serde_json::from_value(study_payload(study, variant.bhp_bar)).expect("the study payload");
    assert!(matches!(
        config.wells[0].control,
        WellControlConfig::Bhp { .. }
    ));
    // The clock and controls are the variant's; nothing else in the payload varies.
    config.schedule.clear();
    let mut case = CompositionalCase::new(config).expect("the study case must be accepted");
    if fluid == Fluid::Deck {
        case.set_spec_for_test(deck_fluid());
    }
    case
}

fn study_payload(study: &Study, bhp_bar: f64) -> Value {
    let mut payload = study.payload.clone();
    payload["wells"][0]["target_bar"] = json!(bhp_bar);
    payload
}

/// Run one variant with every batch step split `split` ways, on the report clock
/// `CompositionalSession.run` uses, so the pinned runs replay the worker's exactly.
fn run(study: &Study, variant: &Variant, fluid: Fluid, split: usize) -> Run {
    let mut case = case_for(study, variant, fluid);
    let mut out = Run {
        initial: case.snapshot(),
        rows: Vec::new(),
        failure: None,
    };
    for batch in &variant.batches {
        let dt_days = batch.dt_days / split as f64;
        let start = case.time_days();
        for step in 0..batch.steps * split {
            let target = start + (step + 1) as f64 * dt_days;
            let mut remaining = target - case.time_days();
            while remaining > dt_days * 1e-9 {
                let outcome = case.step(remaining);
                if !outcome.succeeded() {
                    out.failure = Some(format!(
                        "at {} d: {:?}",
                        outcome.time_days, outcome.failure
                    ));
                    return out;
                }
                remaining = target - case.time_days();
                let snapshot = case.snapshot();
                let state = flash_at(
                    case.spec_for_test(),
                    snapshot.pressure[0],
                    &[
                        snapshot.composition[0][0],
                        snapshot.composition[1][0],
                        snapshot.composition[2][0],
                    ],
                );
                out.rows.push(Row {
                    snapshot,
                    state,
                    report: remaining <= dt_days * 1e-9,
                    attempts: outcome.attempts,
                    newton_iterations: outcome.newton_iterations,
                });
            }
        }
    }
    out
}

fn flash_at(spec: &FluidSpecification, pressure_bar: f64, z: &[f64; 3]) -> FlashState {
    flash(
        spec,
        bar_to_pa(pressure_bar),
        spec.reservoir_temperature_k(),
        z,
        None,
    )
    .expect("the study's states must flash")
}

fn row_json(row: &Row) -> Value {
    let s = &row.snapshot;
    json!({
        "report": row.report,
        "attempts": row.attempts,
        "newton_iterations": row.newton_iterations,
        "beta": row.state.beta,
        "x": row.state.x,
        "y": row.state.y,
        "equilibrium_residual": row.state.equilibrium_residual,
        "snapshot": s,
    })
}

/// Write every run as `native.json` for `tools/compositional_phase_appearance/judge.py`.
#[test]
#[ignore = "writes the #218 run records; set PHASE_APPEARANCE_STUDY and PHASE_APPEARANCE_OUT"]
fn comp_phase_appearance_write_records() {
    let path = std::env::var("PHASE_APPEARANCE_STUDY").expect("set PHASE_APPEARANCE_STUDY");
    let out = std::env::var("PHASE_APPEARANCE_OUT").expect("set PHASE_APPEARANCE_OUT");
    let raw = std::fs::read_to_string(path).expect("read the study");
    let study: Study = serde_json::from_str(&raw).expect("the study must parse");
    assert_eq!(study.schema, "ressim-phase-appearance-study/1");
    let mut runs = Vec::new();
    for fluid in Fluid::ALL {
        for variant in &study.variants {
            for &split in &study.levels {
                let started = std::time::Instant::now();
                let r = run(&study, variant, fluid, split);
                let wall_ms = started.elapsed().as_secs_f64() * 1e3;
                eprintln!(
                    "{} {} /{split}: {} steps, appearance {:?}, closure {:.2e}, {:?}",
                    fluid.key(),
                    variant.key,
                    r.rows.len(),
                    r.appearance().map(|i| (
                        r.rows[i].snapshot.time_days,
                        r.rows[i].snapshot.pressure[0]
                    )),
                    r.worst_closure(),
                    r.failure
                );
                runs.push(json!({
                    "fluid": fluid.key(),
                    "variant": variant.key,
                    "split": split,
                    "initial": r.initial,
                    "rows": r.rows.iter().map(row_json).collect::<Vec<_>>(),
                    "failure": r.failure,
                    "wall_ms": wall_ms,
                }));
            }
        }
    }
    std::fs::write(out, serde_json::to_string(&json!({ "runs": runs })).unwrap()).unwrap();
}
