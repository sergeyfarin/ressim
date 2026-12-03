//! #157: the authored SPE3 payload run from scratch over its full 15-year horizon.
//!
//! `opm/compositional/spe3/case.json` is the **modified fixed-recycle** Case 1
//! (`comp_spe3_gas_cycling.ts`): 6200 Mscf/d separator-gas production, 4700 Mscf/d recycle at the
//! initial separator-gas composition for ten years, then shut-in for the five-year blowdown. The
//! separator train stays at its 815 psia primary throughout. This replay fixes nothing; it records
//! where the case gets to, what it costs, and how reservoir pressure behaves, so that #96 (the
//! separator switch below 2500 psia at the datum) and #97 (produced-gas recycling) are decided on
//! measured evidence. Results: `docs/SPE3_VALIDATION.md`, "Full-horizon replay (#157)".
//!
//! The loop mirrors `CompositionalSession.run` in the worker: one report per scenario interval
//! (the deck's calendar month, 30.4375 d, 180 reports), each interval advanced by
//! `step(target - now)` until the report time is reached.
//!
//! Two pressures are recorded, because they answer different questions:
//!
//! - **Datum pressure**, the quantity Kenyon–Behie's separator rule names (Table 3: the primary
//!   switches to 315 psia when reservoir pressure at 7500 ft falls below 2500 psia). Each cell's
//!   pressure is referred to 7500 ft with the case's initial EOS gradient, and the referred values
//!   are pore-volume weighted. The datum is 25 ft below the base of the reservoir (7315–7475 ft).
//!   At t = 0 every referred value is exactly the 3550 psia datum pressure the case is initialised
//!   to, which `comp_spe3_datum_pressure_is_the_initial_datum_pressure` pins.
//! - **Average reservoir pressure**, for the published endpoint: the run ends at 15 years or
//!   1,000 psi average reservoir pressure, whichever is first (SPE 12278, pp. 983–984). The paper
//!   does not say how it averages; ResSim's convention here is the **pore-volume-weighted** mean of
//!   cell pressures, with the static (reference-pressure) pore volumes.
//!
//! `comp_spe3_full_horizon_replay` is `#[ignore]`d; run it with `--release`. Optional environment:
//!
//! | Variable | Meaning |
//! |---|---|
//! | `SPE3_REPLAY_OUT` | write the record (schema `ressim-spe3-full-horizon/1`) to this path |
//! | `SPE3_SEED_OUT` | on a failure, write the checkpoint at the start of the failing call here; the record gives the call's request |
//! | `SPE3_LAST_DAY` | stop at this report time instead of 15 years |
use super::api::{CaseConfig, Checkpoint, CompositionalCase, Snapshot, WellControlConfig};
use super::timestep::AcceptedWellControl;
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Instant;

const MONTH_DAYS: f64 = 30.4375;
/// 15 years at the deck's calendar month (`comp_spe3_gas_cycling.ts` → `steps: 180`).
const HORIZON_DAYS: f64 = 180.0 * MONTH_DAYS;
const PSI_TO_BAR: f64 = 0.0689476;
const FT_TO_M: f64 = 0.3048;
/// The separator rule's datum, 7500 ft.
const DATUM_DEPTH_M: f64 = 7500.0 * FT_TO_M;
/// 3550 psia at the datum, the case's initial condition.
const INITIAL_DATUM_PRESSURE_BAR: f64 = 3550.0 * PSI_TO_BAR;
/// Kenyon–Behie Table 3: below 2500 psia at the datum, the primary separator switches.
const SEPARATOR_SWITCH_BAR: f64 = 2500.0 * PSI_TO_BAR;
/// SPE 12278 pp. 983–984: the run ends at 1,000 psi average reservoir pressure if before 15 years.
const ENDPOINT_AVERAGE_BAR: f64 = 1000.0 * PSI_TO_BAR;
/// How far the replay got on `0b7b8b87` (#163/#175): the call from this accepted state, half-way
/// through report 97, fails on #164. On `976e2afa`, before #163/#175, it got to 4109.0625 d, failing there
/// on #164 too; the rate-well fix took the run down a path that meets #164 earlier, at a state where
/// the previous engine fails identically (`comp_spe3_seed_2937_reproduces_the_separator_stability_failure`).
const RECORDED_REACH_DAYS: f64 = 2937.21875;
/// Where the replay failed on `976e2afa`, before #163/#175. A default run that stops short of it
/// must stop on #164, the separator stability trial: the lowered [`RECORDED_REACH_DAYS`] floor is
/// justified by that failure alone, so any other way of stopping early is a regression.
const PREVIOUS_REACH_DAYS: f64 = 4109.0625;
/// The #164 failure, as the producer's assembly reports it.
const SEPARATOR_STABILITY_FAILURE: &str =
    "well PROD: surface flash failed: stability test failed: LiquidLike trial did not converge";
/// The injector shuts at year 10 (`comp_spe3_gas_cycling.ts` → `schedule`).
const CYCLING_END_DAYS: f64 = 3652.5;

fn spe3_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../opm/compositional/spe3")
}

/// A surface-rate well's signed target [m³/day].
fn surface_target(control: &WellControlConfig) -> f64 {
    match control {
        WellControlConfig::SurfaceRate {
            target_m3_per_day, ..
        } => *target_m3_per_day,
        other => panic!("SPE3 wells are surface-rate controlled, not {other:?}"),
    }
}

fn case_config() -> CaseConfig {
    let text = std::fs::read_to_string(spe3_dir().join("case.json")).expect("read case.json");
    serde_json::from_str(&text).expect("parse the SPE3 case payload")
}

/// Per-cell static pore volume and centre depth, in the engine's `(k*ny + j)*nx + i` order.
struct Geometry {
    pore_volume_m3: Vec<f64>,
    depth_m: Vec<f64>,
    gradient_bar_per_m: f64,
}

impl Geometry {
    fn new(config: &CaseConfig) -> Self {
        let grid = &config.grid;
        let box_grid = grid.box_grid.as_ref().expect("SPE3 is a box grid");
        let gradient_bar_per_m = config
            .initial_pressure_gradient_bar_per_m
            .expect("SPE3 carries a gradient");
        let mut pore_volume_m3 = Vec::with_capacity(grid.cells);
        let mut depth_m = Vec::with_capacity(grid.cells);
        let mut top = box_grid.top_depth_m;
        for &dz in &box_grid.layer_dz_m {
            for _ in 0..box_grid.nx * box_grid.ny {
                pore_volume_m3.push(grid.dx_m * grid.dy_m * dz * grid.porosity);
                depth_m.push(top + 0.5 * dz);
            }
            top += dz;
        }
        assert_eq!(pore_volume_m3.len(), grid.cells);
        Self {
            pore_volume_m3,
            depth_m,
            gradient_bar_per_m,
        }
    }

    fn pv_weighted(&self, values: impl Iterator<Item = f64>) -> f64 {
        let (sum, weight) = values
            .zip(&self.pore_volume_m3)
            .fold((0.0, 0.0), |(s, w), (v, pv)| (s + v * pv, w + pv));
        sum / weight
    }

    /// Each cell's pressure referred to the 7500 ft datum with the initial EOS gradient.
    fn datum_referred<'a>(&'a self, pressure: &'a [f64]) -> impl Iterator<Item = f64> + 'a {
        pressure
            .iter()
            .zip(&self.depth_m)
            .map(move |(p, d)| p + self.gradient_bar_per_m * (DATUM_DEPTH_M - d))
    }
}

/// The pressures one report records.
#[derive(Clone, Copy, Debug)]
struct Pressures {
    datum_pv_bar: f64,
    datum_min_bar: f64,
    datum_max_bar: f64,
    average_pv_bar: f64,
    average_arithmetic_bar: f64,
}

fn pressures(geometry: &Geometry, snapshot: &Snapshot) -> Pressures {
    let p = &snapshot.pressure;
    let (lo, hi) = geometry
        .datum_referred(p)
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v), hi.max(v))
        });
    Pressures {
        datum_pv_bar: geometry.pv_weighted(geometry.datum_referred(p)),
        datum_min_bar: lo,
        datum_max_bar: hi,
        average_pv_bar: geometry.pv_weighted(p.iter().copied()),
        average_arithmetic_bar: p.iter().sum::<f64>() / p.len() as f64,
    }
}

/// Surface rates of one well [m³/day], signed: positive injects.
fn well_rates(snapshot: &Snapshot, well: usize) -> (f64, f64, f64) {
    let rates = snapshot
        .well_surface_rates
        .as_ref()
        .expect("SPE3 reports surface rates");
    let r = &rates[well];
    (
        r.liquid_m3_per_day,
        r.vapour_m3_per_day,
        r.water_m3_per_day.unwrap_or(0.0),
    )
}

/// Per component (water last), `inventory - initial - Σ well moles`, signed, and relative to the
/// initial inventory. Well moles are positive into the reservoir.
fn component_balance(initial: &Snapshot, now: &Snapshot) -> Vec<(f64, f64)> {
    let mut held: Vec<f64> = now.inventory.clone();
    let mut start: Vec<f64> = initial.inventory.clone();
    if let (Some(w), Some(w0)) = (&now.water, &initial.water) {
        held.push(w.inventory_moles);
        start.push(w0.inventory_moles);
    }
    (0..held.len())
        .map(|c| {
            let wells: f64 = now.cumulative_well_moles.iter().map(|row| row[c]).sum();
            let error = held[c] - start[c] - wells;
            (error, error / start[c])
        })
        .collect()
}

#[derive(Clone, Copy, Default)]
struct Counts {
    steps: usize,
    failed_attempts: usize,
    newton: usize,
}

impl Counts {
    fn add(&mut self, other: &Counts) {
        self.steps += other.steps;
        self.failed_attempts += other.failed_attempts;
        self.newton += other.newton;
    }
}

/// The first accepted step at which a well ran at its BHP limit in the accepted solve. The BHP is
/// that solve's, not the snapshot's: a step that ends on a shut-in event reports 0 bar for the
/// well afterwards, though the solve ran at its limit.
fn bhp_limited(
    day: f64,
    interval: usize,
    snapshot: &Snapshot,
    well: usize,
    control: &AcceptedWellControl,
) -> Value {
    json!({
        "day": day, "year": day / 365.25, "interval": interval,
        "gas_m3_day": well_rates(snapshot, well).1.abs(),
        "bhp_bar": control.bhp_bar,
    })
}

/// The first accepted step at which a monitored quantity crossed its threshold.
fn crossing(day: f64, value: f64) -> Value {
    json!({ "day": day, "year": day / 365.25, "value_bar": value, "value_psia": value / PSI_TO_BAR })
}

struct Outcome {
    body: Value,
    failure: Option<Value>,
    reached_day: f64,
    worst_relative_balance: f64,
    datum_crossing_day: Option<f64>,
}

fn run(last_day: f64) -> Outcome {
    let config = case_config();
    let geometry = Geometry::new(&config);
    assert_eq!(
        (config.wells[0].id.as_str(), config.wells[1].id.as_str()),
        ("PROD", "INJ")
    );
    let producer_target = -surface_target(&config.wells[0].control);
    let injector_target = surface_target(&config.wells[1].control);
    let mut case = CompositionalCase::new(config).expect("admissible");
    let initial = case.snapshot();
    let clock = Instant::now();
    let start = case.time_days();
    let tolerance = MONTH_DAYS * 1e-9;
    let intervals = ((last_day - start) / MONTH_DAYS).round() as usize;

    let mut reports: Vec<Value> = Vec::new();
    let mut failure: Option<Value> = None;
    let mut totals = Counts::default();
    let mut years: Vec<Counts> = vec![Counts::default(); intervals.div_ceil(12)];
    let mut datum_crossing: Option<Value> = None;
    let mut endpoint_crossing: Option<Value> = None;
    // The control each accepted solve used, from the engine (`WellResult::on_bhp_limit`), not
    // inferred from the rate: a well at its BHP limit can still deliver its target within the
    // switching deadband.
    let mut producer_left_rate: Option<Value> = None;
    let mut injector_left_rate: Option<Value> = None;
    let mut worst_relative_balance = 0.0_f64;

    'intervals: for interval in 0..intervals {
        let interval_clock = Instant::now();
        let interval_start = case.time_days();
        let target = start + (interval + 1) as f64 * MONTH_DAYS;
        let mut counts = Counts::default();
        // Accepted steps in this interval on which each well ran at its BHP limit.
        let mut limited = [0_usize; 2];
        let mut remaining = target - case.time_days();
        while remaining > tolerance {
            // The failing call's own starting state and request, not the interval's: a cut step
            // can succeed and the next call fail on the remainder.
            let seed: Checkpoint = case.checkpoint();
            let request = remaining;
            let outcome = case.step(request);
            counts.failed_attempts += outcome
                .attempts
                .saturating_sub(usize::from(outcome.succeeded()));
            if !outcome.succeeded() {
                failure = Some(json!({
                    "interval": interval + 1, "day": outcome.time_days,
                    "attempts": outcome.attempts,
                    "kind": outcome.failure.as_ref().map(|f| f.kind.clone()),
                    "message": outcome.failure.as_ref().map(|f| f.message.clone()),
                    "call_start_day": seed.time_days, "request_days": request,
                    "interval_start_day": interval_start,
                    "interval_accepted_steps": counts.steps,
                    "interval_failed_attempts": counts.failed_attempts,
                }));
                if let Ok(path) = std::env::var("SPE3_SEED_OUT") {
                    write(&path, &serde_json::to_value(&seed).expect("serialize seed"));
                }
                totals.add(&counts);
                years[interval / 12].add(&counts);
                break 'intervals;
            }
            counts.steps += 1;
            counts.newton += outcome.newton_iterations;
            let snapshot = case.snapshot();
            let day = snapshot.time_days;
            let p = pressures(&geometry, &snapshot);
            if datum_crossing.is_none() && p.datum_pv_bar < SEPARATOR_SWITCH_BAR {
                datum_crossing = Some(crossing(day, p.datum_pv_bar));
            }
            if endpoint_crossing.is_none() && p.average_pv_bar < ENDPOINT_AVERAGE_BAR {
                endpoint_crossing = Some(crossing(day, p.average_pv_bar));
            }
            // Every accepted substep closes its balance, including those of a failing interval.
            let balance = component_balance(&initial, &snapshot);
            let worst = balance.iter().map(|(_, r)| r.abs()).fold(0.0, f64::max);
            worst_relative_balance = worst_relative_balance.max(worst);
            // The accepted solve's control, attributed to this interval. A shut-in well reports
            // `false`, and the step that ends on the injector's shut-in event still ran the
            // cycling control, so no step is excluded by its time.
            let controls = case.accepted_well_controls();
            assert_eq!(controls.len(), 2, "one accepted control per well");
            for (well, slot) in [(0, &mut producer_left_rate), (1, &mut injector_left_rate)] {
                if controls[well].on_bhp_limit {
                    limited[well] += 1;
                    if slot.is_none() {
                        *slot = Some(bhp_limited(
                            day,
                            interval + 1,
                            &snapshot,
                            well,
                            &controls[well],
                        ));
                    }
                }
            }
            remaining = target - case.time_days();
        }
        let snapshot = case.snapshot();
        let p = pressures(&geometry, &snapshot);
        let (prod_liquid, prod_gas, prod_water) = well_rates(&snapshot, 0);
        let (_, inj_gas, _) = well_rates(&snapshot, 1);
        let balance = component_balance(&initial, &snapshot);
        let two_phase = snapshot
            .phase_state
            .iter()
            .filter(|s| s.as_str() == "two-phase")
            .count();
        reports.push(json!({
            "report": interval + 1,
            "day": snapshot.time_days,
            "datum_pressure_pv_bar": p.datum_pv_bar,
            "datum_pressure_min_bar": p.datum_min_bar,
            "datum_pressure_max_bar": p.datum_max_bar,
            "average_pressure_pv_bar": p.average_pv_bar,
            "average_pressure_arithmetic_bar": p.average_arithmetic_bar,
            "producer_gas_m3_day": -prod_gas,
            "producer_liquid_m3_day": -prod_liquid,
            "producer_water_m3_day": -prod_water,
            "producer_bhp_bar": snapshot.well_bhp_bar.first(),
            "injector_gas_m3_day": inj_gas,
            "injector_bhp_bar": snapshot.well_bhp_bar.get(1),
            "producer_bhp_limited_steps": limited[0],
            "injector_bhp_limited_steps": limited[1],
            "two_phase_cells": two_phase,
            "component_balance_mol": balance.iter().map(|(e, _)| *e).collect::<Vec<_>>(),
            "component_balance_relative": balance.iter().map(|(_, r)| *r).collect::<Vec<_>>(),
            "accepted_steps": counts.steps,
            "failed_attempts": counts.failed_attempts,
            "accepted_newton": counts.newton,
            "wall_s": interval_clock.elapsed().as_secs_f64(),
        }));
        totals.add(&counts);
        years[interval / 12].add(&counts);
        eprintln!(
            "report {:>3} day {:>9.4}: datum {:.3} bar, average {:.3} bar, producer gas {:.0} m3/d \
             (bhp {:.2}), injector gas {:.0} m3/d; {} steps, {} failed, {} Newton, {:.0} s",
            interval + 1,
            snapshot.time_days,
            p.datum_pv_bar,
            p.average_pv_bar,
            -prod_gas,
            snapshot.well_bhp_bar.first().copied().unwrap_or(f64::NAN),
            inj_gas,
            counts.steps,
            counts.failed_attempts,
            counts.newton,
            interval_clock.elapsed().as_secs_f64()
        );
    }

    let reached_day = case.time_days();
    let wall_s = clock.elapsed().as_secs_f64();
    let final_snapshot = case.snapshot();
    let body = json!({
        "schema": "ressim-spe3-full-horizon/1",
        "settings": {
            "seed": "scratch", "interval_days": MONTH_DAYS, "last_day": last_day,
            "request": "target - now, as CompositionalSession.run",
            "datum_depth_m": DATUM_DEPTH_M, "datum_gradient_bar_per_m": geometry.gradient_bar_per_m,
            "pressure_weighting": "static pore volume",
            "separator_switch_bar": SEPARATOR_SWITCH_BAR, "endpoint_average_bar": ENDPOINT_AVERAGE_BAR,
            "producer_target_m3_day": producer_target, "injector_target_m3_day": injector_target,
        },
        "reached_day": reached_day,
        "failed": failure,
        "datum_below_2500_psia": datum_crossing,
        "average_below_1000_psia": endpoint_crossing,
        "producer_first_bhp_limited_step": producer_left_rate,
        "injector_first_bhp_limited_step": injector_left_rate,
        "worst_relative_component_balance": worst_relative_balance,
        "final_cumulative_well_moles": final_snapshot.cumulative_well_moles,
        "final_cumulative_surface_volumes": final_snapshot.cumulative_well_surface_volumes,
        "years": years.iter().enumerate().map(|(y, c)| json!({
            "year": y + 1, "accepted_steps": c.steps, "failed_attempts": c.failed_attempts,
            "accepted_newton": c.newton,
        })).collect::<Vec<_>>(),
        "totals": {
            "accepted_steps": totals.steps, "failed_attempts": totals.failed_attempts,
            "accepted_newton": totals.newton, "wall_s": wall_s,
        },
        "component_ids": final_snapshot.component_ids,
        "reports": reports,
    });
    println!(
        "SPE3 full horizon: reached {reached_day:.4} d; failure {failure:?}; datum < 2500 psia \
         {datum_crossing:?}; average < 1000 psia {endpoint_crossing:?}; producer first at its BHP \
         limit {producer_left_rate:?}; injector first at its BHP limit {injector_left_rate:?}; \
         worst balance \
         {worst_relative_balance:e}; {} steps, {} failed attempts, {} Newton; wall {wall_s:.0} s",
        totals.steps, totals.failed_attempts, totals.newton
    );
    for (y, c) in years.iter().enumerate() {
        println!(
            "  year {:>2}: {:>4} steps, {:>3} failed attempts, {:>5} Newton",
            y + 1,
            c.steps,
            c.failed_attempts,
            c.newton
        );
    }
    let datum_crossing_day = body["datum_below_2500_psia"]["day"].as_f64();
    Outcome {
        body,
        failure,
        reached_day,
        worst_relative_balance,
        datum_crossing_day,
    }
}

fn write(path: &str, body: &Value) {
    std::fs::write(path, serde_json::to_string(body).expect("serialize")).expect("write");
}

/// The datum convention: at t = 0 every cell, referred to 7500 ft with the case's gradient, is at
/// the 3550 psia the case is initialised to, so the pore-volume-weighted datum pressure is too.
#[test]
fn comp_spe3_datum_pressure_is_the_initial_datum_pressure() {
    let config = case_config();
    let geometry = Geometry::new(&config);
    let top = config.grid.box_grid.as_ref().expect("box grid").top_depth_m;
    assert!((top - 7315.0 * FT_TO_M).abs() < 1e-9, "top {top} m");
    let case = CompositionalCase::new(config).expect("admissible");
    let p = pressures(&geometry, &case.snapshot());
    for value in [p.datum_pv_bar, p.datum_min_bar, p.datum_max_bar] {
        assert!(
            (value - INITIAL_DATUM_PRESSURE_BAR).abs() < 1e-9,
            "datum pressure {value} bar, expected {INITIAL_DATUM_PRESSURE_BAR} bar"
        );
    }
    // The datum is below the reservoir, so the mean cell pressure is lower than the datum's.
    assert!(p.average_pv_bar < p.datum_pv_bar);
    let weights: f64 = geometry.pore_volume_m3.iter().sum();
    let expected = 9.0 * 9.0 * 293.3 * 293.3 * 160.0 * FT_TO_M.powi(3) * 0.13;
    assert!((weights - expected).abs() < 1e-6 * expected);
}

/// #157 replay: from scratch to 15 years, or to its first failure. The record goes to
/// `docs/SPE3_VALIDATION.md`, "Full-horizon replay (#157)".
///
/// On `0b7b8b87` it fails at 2937.21875 d, in year 9 of cycling, on the separator stability trial
/// (#164); before #163/#175 (`976e2afa`) the same failure came at 4109.0625 d, in the blowdown.
/// Until #164 is fixed the test is a no-regression contract, not a completion check: the run must
/// get at least [`RECORDED_REACH_DAYS`] — and, stopping before [`PREVIOUS_REACH_DAYS`], stop on
/// the #164 separator failure — close every component balance after every accepted step,
/// and keep the datum pressure above 2500 psia through the ten years of cycling. When #164 lands,
/// require completion instead. An explicit `SPE3_LAST_DAY`, before or after that day, must
/// instead reach its own last report with no failure: the recorded-reach floor belongs to the
/// default run only, so a target past the failure fails rather than passing on the floor.
#[test]
#[ignore = "SPE3 Case 1 (modified) over 15 years at monthly reports; minutes; run with --release"]
fn comp_spe3_full_horizon_replay() {
    let requested: Option<f64> = std::env::var("SPE3_LAST_DAY").ok().map(|v| {
        v.parse()
            .unwrap_or_else(|_| panic!("SPE3_LAST_DAY={v:?} is not a day"))
    });
    let last_day = requested.unwrap_or(HORIZON_DAYS);
    let outcome = run(last_day);
    if let Ok(path) = std::env::var("SPE3_REPLAY_OUT") {
        write(&path, &outcome.body);
    }
    println!(
        "reached {:.4} d, worst relative component balance {:e}",
        outcome.reached_day, outcome.worst_relative_balance
    );
    if requested.is_some() {
        // An explicit target must reach its own last report with no failure.
        assert!(
            outcome.failure.is_none() && (outcome.reached_day - last_day).abs() < 1e-6,
            "the requested {last_day} d run stopped at {:.4} d: {:?}",
            outcome.reached_day,
            outcome.failure
        );
    } else {
        assert!(
            outcome.reached_day >= RECORDED_REACH_DAYS,
            "the replay stopped at {:.4} d, before the recorded {RECORDED_REACH_DAYS} d: {:?}",
            outcome.reached_day,
            outcome.failure
        );
        if outcome.reached_day < PREVIOUS_REACH_DAYS {
            let message = outcome
                .failure
                .as_ref()
                .and_then(|failure| failure["message"].as_str())
                .unwrap_or_default();
            assert!(
                message.contains(SEPARATOR_STABILITY_FAILURE),
                "the replay stopped at {:.4} d, before the previous {PREVIOUS_REACH_DAYS} d, on \
                 something other than #164: {:?}",
                outcome.reached_day,
                outcome.failure
            );
        }
    }
    assert!(
        outcome.worst_relative_balance < 1e-9,
        "component balance {:e}",
        outcome.worst_relative_balance
    );
    if let Some(day) = outcome.datum_crossing_day {
        assert!(
            day > CYCLING_END_DAYS,
            "the datum pressure fell below 2500 psia during cycling, at {day} d"
        );
    }
}

/// Step a frozen SPE3 seed by `request_days` and require the #164 failure: ten failing attempts,
/// the last on the producer's separator flash, whose liquid-like stability trial has its residual
/// at roundoff while its trial sum never stops moving by less than `1e-14`.
fn assert_seed_reproduces_the_separator_stability_failure(
    file: &str,
    start_days: f64,
    request_days: f64,
) {
    let text = std::fs::read_to_string(spe3_dir().join(file))
        .unwrap_or_else(|e| panic!("read {file}: {e}"));
    let checkpoint: Checkpoint = serde_json::from_str(&text).expect("parse the seed");
    let mut case = CompositionalCase::restore(&checkpoint).expect("restore the seed");
    assert_eq!(case.time_days(), start_days);
    let outcome = case.step(request_days);
    println!("{outcome:?}");
    assert!(
        !outcome.succeeded(),
        "the seed stepped through: {outcome:?}"
    );
    assert_eq!(outcome.attempts, 10);
    let failure = outcome.failure.expect("a failure");
    assert_eq!(failure.kind, "Budget");
    assert!(
        failure.message.contains(SEPARATOR_STABILITY_FAILURE),
        "{}",
        failure.message
    );
}

/// The frozen starting state of the first failing call of the #157 replay on `976e2afa`, before
/// #163/#175: the accepted state at 4109.0625 d (report 135, the 16th month of blowdown),
/// checkpointed by `comp_spe3_full_horizon_replay` with `SPE3_SEED_OUT`. Every attempt of the next
/// monthly call fails on #164. When #164 is fixed this must be changed to require the step to
/// succeed.
#[test]
#[ignore = "#164 SPE3 seed at 4109.0625 d; ten failing attempts; run with --release"]
fn comp_spe3_seed_4109_reproduces_the_separator_stability_failure() {
    assert_seed_reproduces_the_separator_stability_failure(
        "stall_4109.json",
        4109.0625,
        MONTH_DAYS,
    );
}

/// The frozen starting state of the first failing call of the #157 replay on `0b7b8b87`, after
/// #163/#175: the accepted state at 2937.21875 d, half-way through report 97 (year 9 of cycling),
/// checkpointed by `comp_spe3_full_horizon_replay` with `SPE3_SEED_OUT`. The call asks for the
/// report's remaining 15.21875 d, and every attempt fails on #164 at its first assembly, before any
/// Newton step; the engine before #163/#175 fails identically from this state. When #164 is fixed
/// this must be changed to require the step to succeed.
#[test]
#[ignore = "#164 SPE3 seed at 2937.21875 d; ten failing attempts; run with --release"]
fn comp_spe3_seed_2937_reproduces_the_separator_stability_failure() {
    assert_seed_reproduces_the_separator_stability_failure(
        "stall_2937.json",
        2937.21875,
        // The rest of report 97, which ends at 97 months.
        97.0 * MONTH_DAYS - 2937.21875,
    );
}
