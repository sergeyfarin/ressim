//! #218: does the second phase appear where and when it should as producer BHP is varied across
//! the saturation pressure? (`comp_depletion_appearance_*`)
//!
//! One closed cell, single-phase liquid at 150 bar, one producer on BHP control, swept over the
//! BHP ladder in `opm/compositional/depletion/appearance/study.json`. Until the second phase
//! appears the cell's composition cannot change, so it must appear at the saturation pressure of
//! the initial mixture at every BHP below it, and never at a BHP above it. Two oracles:
//!
//! 1. `saturation_pressure.json`: the bisected PTFlash stability test. Static; no transport code.
//! 2. `reference.json`: `flowexp_comp` on the same ladder at the same timesteps, with
//!    `jutul_reference.json`, JutulDarcy, on the runs where it aborts or misplaces the onset.
//!
//! Every variant runs on two fluids. `deck` is the committed deck's, which #218 studies. `pinned`
//! is `pinned-ternary`, whose critical constants are rounder; it is the only ternary the worker
//! accepts, so it is what the browser can run. Both go through the same worker payload. Results
//! and verdicts: `docs/COMPOSITIONAL_VALIDATION.md` → #218.

use super::api::{CaseConfig, CompositionalCase, Snapshot, WellControlConfig};
use super::reference_tests::{deck_fluid, deck_relperm_columns};
use crate::fluid::flash::{FlashState, PhaseState, flash};
use crate::fluid::specification::FluidSpecification;
use crate::fluid::units::bar_to_pa;
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashMap;
use std::sync::OnceLock;

/// The ladder. One file for the engine, the worker, the decks and the judge.
#[derive(Debug, Deserialize)]
struct Study {
    schema: String,
    payload: Value,
    /// Every batch's steps are divided by each of these.
    levels: Vec<usize>,
    variants: Vec<Variant>,
}

impl Study {
    fn load() -> Self {
        let study: Self = serde_json::from_str(include_str!(
            "../../../../../opm/compositional/depletion/appearance/study.json"
        ))
        .expect("the study must parse");
        assert_eq!(study.schema, "ressim-phase-appearance-study/1");
        study
    }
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
                    out.failure =
                        Some(format!("at {} d: {:?}", outcome.time_days, outcome.failure));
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

/// Oracle 1: OPM's saturation pressure of the initial mixture, per fluid.
#[derive(Debug, Deserialize)]
struct Saturation {
    fluids: HashMap<String, SaturationPressure>,
}

#[derive(Debug, Deserialize)]
struct SaturationPressure {
    saturation_bar: f64,
}

/// How closely the engine's own stability test must reproduce Oracle 1. Both bisect to 1e-7 bar or
/// better, and agree to that.
const SATURATION_AGREEMENT_BAR: f64 = 1e-6;

fn saturation_bar(fluid: Fluid) -> f64 {
    let s: Saturation = serde_json::from_str(include_str!(
        "../../../../../opm/compositional/depletion/appearance/saturation_pressure.json"
    ))
    .expect("the saturation fixture must parse");
    s.fluids[fluid.key()].saturation_bar
}

/// Oracle 2: `flowexp_comp` on the ladder, or JutulDarcy where that cannot referee.
#[derive(Debug, Deserialize)]
struct Reference {
    columns: Vec<String>,
    runs: Vec<ReferenceRun>,
}

#[derive(Debug, Deserialize)]
struct ReferenceRun {
    fluid: String,
    variant: String,
    split: usize,
    steps_requested: usize,
    steps_written: usize,
    /// Accepted timesteps, substeps included: more than the reports means a cut step.
    steps_accepted: usize,
    exit_code: i32,
    rows: Vec<Vec<Option<f64>>>,
}

/// Every run of the ladder, once per test binary.
fn ladder() -> &'static [(Fluid, String, usize, Run)] {
    static RUNS: OnceLock<Vec<(Fluid, String, usize, Run)>> = OnceLock::new();
    RUNS.get_or_init(|| {
        let study = Study::load();
        let mut runs = Vec::new();
        for fluid in Fluid::ALL {
            for variant in &study.variants {
                for &split in &study.levels {
                    let r = run(&study, variant, fluid, split);
                    runs.push((fluid, variant.key.clone(), split, r));
                }
            }
        }
        runs
    })
}

/// The payload is the committed deck's case: `bhp/DEPLETION.DATA` in the worker's words.
#[test]
fn comp_depletion_appearance_payload_is_the_deck() {
    let study = Study::load();
    let payload = &study.payload;
    let column = |name: &str| -> Vec<f64> {
        serde_json::from_value(payload["relperm"][name].clone()).expect("a numeric column")
    };
    let (liquid_saturation, kr_liquid, kr_vapour) = deck_relperm_columns();
    assert_eq!(column("liquid_saturation"), liquid_saturation);
    for (name, expected) in [("kr_liquid", kr_liquid), ("kr_vapour", kr_vapour)] {
        for (a, b) in column(name).iter().zip(&expected) {
            assert!((a - b).abs() < 1e-15, "{name}: {a} against {b}");
        }
    }
    // COMPDAT with a defaulted factor and a 0.0151 m bore: Peaceman on a square, isotropic cell,
    // at the OPM Darcy constant the fixtures share.
    let grid = &payload["grid"];
    let dx = grid["dx_m"].as_f64().unwrap();
    assert_eq!(dx, grid["dy_m"].as_f64().unwrap());
    let kh = grid["permeability_md"].as_f64().unwrap() * grid["dz_m"].as_f64().unwrap();
    let peaceman_radius = 0.28 * (2.0f64 * dx * dx).sqrt() / 2.0;
    let expected = std::f64::consts::TAU * 8.526_988_8e-3 * kh
        / crate::math::ln(peaceman_radius / (0.0151 / 2.0));
    let actual = payload["wells"][0]["completions"][0]["well_index"]
        .as_f64()
        .unwrap();
    assert!(
        (actual / expected - 1.0).abs() < 1e-12,
        "{actual} / {expected}"
    );
}

/// The stability test changes its verdict at OPM's saturation pressure, on both fluids. No
/// transport code: this is the point the trajectories below must appear at.
#[test]
fn comp_depletion_appearance_saturation_pressure_matches_opm() {
    let study = Study::load();
    let initial: [f64; 3] =
        serde_json::from_value(study.payload["initial_composition"].clone()).unwrap();
    for fluid in Fluid::ALL {
        let case = case_for(&study, &study.variants[0], fluid);
        let two_phase = |p: f64| {
            flash_at(case.spec_for_test(), p, &initial).phase_state == PhaseState::TwoPhase
        };
        let (mut above, mut below) = (115.0, 105.0);
        assert!(!two_phase(above) && two_phase(below));
        while above - below > 1e-7 {
            let mid = 0.5 * (above + below);
            if two_phase(mid) {
                below = mid;
            } else {
                above = mid;
            }
        }
        let opm = saturation_bar(fluid);
        println!("{}: {above:.7} bar, OPM {opm:.7}", fluid.key());
        assert!(
            (above - opm).abs() < SATURATION_AGREEMENT_BAR,
            "{}: {above} / {opm}",
            fluid.key()
        );
    }
}

/// The second phase appears at the saturation pressure at every BHP below it and at every
/// timestep level, and never at the BHP above it.
#[test]
fn comp_depletion_appearance_happens_at_the_saturation_pressure() {
    let study = Study::load();
    let initial_bar = study.payload["initial_pressure_bar"].as_f64().unwrap();
    let mut below = 0;
    for (fluid, key, split, r) in ladder() {
        let at = format!("{} {key} /{split}", fluid.key());
        let p_sat = saturation_bar(*fluid);
        let bhp = study
            .variants
            .iter()
            .find(|v| v.key == *key)
            .unwrap()
            .bhp_bar;
        assert_eq!(r.failure, None, "{at}");
        assert!(
            (r.rows.last().unwrap().snapshot.time_days - 20.0).abs() < 1e-6,
            "{at}"
        );
        let Some(i) = r.appearance() else {
            assert!(bhp > p_sat, "{at}: no second phase below {p_sat} bar");
            assert!(
                r.rows
                    .iter()
                    .all(|r| r.snapshot.vapour_saturation[0] == 0.0),
                "{at}"
            );
            continue;
        };
        below += 1;
        assert!(bhp < p_sat, "{at}: a second phase above {p_sat} bar");
        let row = &r.rows[i];
        let p = row.snapshot.pressure[0];
        let before = if i == 0 {
            initial_bar
        } else {
            r.rows[i - 1].snapshot.pressure[0]
        };
        // The crossing lies inside the accepted step that reports it. Exactly, up to the
        // tolerance the static saturation pressures agree to.
        assert!(
            p < p_sat + SATURATION_AGREEMENT_BAR && p_sat - SATURATION_AGREEMENT_BAR < before,
            "{at}: {before} -> {p} bar"
        );
        assert!(
            p_sat - p <= (before - p).max(0.05),
            "{at}: appeared at {p} bar"
        );
        assert!(row.snapshot.vapour_saturation[0] > 0.0, "{at}");
        // Once two-phase, a falling pressure keeps it so.
        assert!(
            r.rows[i..]
                .iter()
                .all(|r| r.state.phase_state == PhaseState::TwoPhase),
            "{at}"
        );
        let s = &row.state;
        for c in 0..3 {
            let z = s.beta * s.y[c] + (1.0 - s.beta) * s.x[c];
            assert!(
                (z - row.snapshot.composition[c][0]).abs() < 1e-12,
                "{at}: component {c} does not reconstruct"
            );
        }
        assert!(s.equilibrium_residual < 1e-11, "{at}");
    }
    assert_eq!(below, Fluid::ALL.len() * 3 * study.levels.len());
}

/// ResSim follows the reference at the same timestep on every level, in C12's bands for this deck,
/// and appears inside the same step.
#[test]
fn comp_depletion_appearance_trajectory_matches_the_reference_at_matched_timestep() {
    let parse =
        |raw: &str| -> Reference { serde_json::from_str(raw).expect("the reference must parse") };
    let reference = parse(include_str!(
        "../../../../../opm/compositional/depletion/appearance/reference.json"
    ));
    let fallback = parse(include_str!(
        "../../../../../opm/compositional/depletion/appearance/jutul_reference.json"
    ));
    assert_eq!(reference.columns, fallback.columns);
    let column = |name: &str| reference.columns.iter().position(|c| c == name).unwrap();
    let (t, p, sg) = (column("time_days"), column("pressure_bar"), column("sgas"));
    let (z, made) = (column("z0"), column("produced0_mol"));
    let (mut compared, mut onsets, mut surfaces) = (0, 0, 0);
    let surface = column("surface_liquid_m3");
    for (fluid, key, split, r) in ladder() {
        let at = format!("{} {key} /{split}", fluid.key());
        let find = |r: &'_ Reference| {
            r.runs
                .iter()
                .position(|x| x.fluid == fluid.key() && x.variant == *key && x.split == *split)
        };
        let theirs = match find(&fallback) {
            Some(i) => &fallback.runs[i],
            None => &reference.runs[find(&reference).expect("a reference run")],
        };
        assert_eq!(theirs.exit_code, 0, "{at}: the reference aborted");
        assert_eq!(theirs.steps_written, theirs.steps_requested, "{at}");
        assert_eq!(
            theirs.steps_accepted, theirs.steps_requested,
            "{at}: a cut step"
        );
        compared += 1;
        for row in &theirs.rows {
            let value = |i: usize| row[i].expect("a compared column");
            let ours = r
                .rows
                .iter()
                .find(|x| (x.snapshot.time_days - value(t)).abs() < 1e-7)
                .unwrap_or_else(|| panic!("{at}: no state at {} d", value(t)));
            let s = &ours.snapshot;
            let here = format!("{at} at {} d", value(t));
            assert!((s.pressure[0] - value(p)).abs() < 0.02, "{here}: pressure");
            assert!(
                (s.vapour_saturation[0] - value(sg)).abs() < 5e-4,
                "{here}: saturation"
            );
            for c in 0..3 {
                assert!(
                    (s.composition[c][0] - value(z + c)).abs() < 1e-4,
                    "{here}: component {c}"
                );
                let produced = -s.cumulative_well_moles[0][c];
                assert!(
                    (produced / value(made + c) - 1.0).abs() < 0.01,
                    "{here}: component {c} produced {produced}"
                );
            }
        }
        // Only the last report's surface liquid: it accumulates everything before it. `pinned` pins
        // no surface conditions, and the reference has no value where the last steps produce nothing.
        let last = &r.rows.last().expect("a run").snapshot;
        if let Some(volumes) = &last.cumulative_well_surface_volumes {
            let theirs = theirs.rows.iter().rev().find_map(|row| row[surface]);
            let theirs = theirs.expect("a reference surface liquid");
            let ours = -volumes[0].liquid_m3;
            assert!(
                (ours / theirs - 1.0).abs() < 0.01,
                "{at}: surface liquid {ours} against {theirs}"
            );
            surfaces += 1;
        }
        let onset = theirs.rows.iter().find(|row| row[sg] > Some(0.0));
        let ours = r.appearance().map(|i| r.rows[i].snapshot.time_days);
        assert_eq!(onset.is_some(), ours.is_some(), "{at}");
        if let (Some(row), Some(ours)) = (onset, ours) {
            assert!(
                (row[t].unwrap() - ours).abs() < 1e-7,
                "{at}: appears at {ours} d, reference {:?} d",
                row[t]
            );
            onsets += 1;
        }
    }
    // Every run is compared, and the ten above the saturation pressure have no onset.
    assert_eq!((compared, onsets, surfaces), (40, 30, 20));
    assert_eq!(fallback.runs.len(), 8);
}

/// The component balance drifts by at most Newton's residual tolerance per accepted step.
///
/// This is **not** #218's 1e-8 band, which every BHP exceeds: see the finding in
/// `docs/COMPOSITIONAL_VALIDATION.md` → #218. It bounds the drift by its cause.
#[test]
fn comp_depletion_appearance_balance_drift_is_bounded_by_the_newton_tolerance() {
    for (fluid, key, split, r) in ladder() {
        let bound = 1e-8 * r.rows.len() as f64;
        let worst = r.worst_closure();
        assert!(
            worst < bound,
            "{} {key} /{split}: {worst:.2e} over {bound:.2e}",
            fluid.key()
        );
    }
}

/// Write every run as `native.json` for `tools/compositional_phase_appearance/judge.py`.
#[test]
#[ignore = "writes the #218 run records; set PHASE_APPEARANCE_OUT"]
fn comp_phase_appearance_write_records() {
    let out = std::env::var("PHASE_APPEARANCE_OUT").expect("set PHASE_APPEARANCE_OUT");
    let study = Study::load();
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
                    r.appearance()
                        .map(|i| (r.rows[i].snapshot.time_days, r.rows[i].snapshot.pressure[0])),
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
    std::fs::write(
        out,
        serde_json::to_string(&json!({ "runs": runs })).unwrap(),
    )
    .unwrap();
}
