//! #154: SPE5 Case 1 run to its published shut-in, at the scenario's sub-monthly interval.
//!
//! The paper stops the producer at GOR 10 Mscf/STB or WOR 5 STB/STB. That policy is scenario
//! metadata (`comp_spe5_wag.ts` → `terminationPolicy`) and is not part of `case.json`, so this
//! replay evaluates the same two thresholds itself, after **every accepted engine step**, the way
//! `CompositionalSession.run` does in the worker. The loop mirrors that session: one report per
//! interval, each interval advanced by `step(target - now)` until the report time is reached.
//!
//! The interval is the scenario's: 30.4375 / 6 = 5.0729 d, which keeps every WAG switch (each on a
//! month boundary) on a report boundary. It was chosen from the time-convergence evidence in
//! `docs/SPE5_VALIDATION.md` (ResSim and JutulDarcy agree to 0.9% in oil at a 5 d cap), not to make
//! the stop fire.
//!
//! Two ignored tests share the driver:
//!
//! - `comp_spe5_case1_stops_at_the_published_shut_in` is the acceptance replay: from scratch, the
//!   scenario interval, no extra cap, stopping at the first accepted step that meets either
//!   condition. It asserts that the stop fired, which condition fired and when.
//! - `comp_spe5_shut_in_replay_with_options` is the same driver configured through the
//!   environment, for the refinement and 0.5 d runs recorded beside the stop:
//!
//! | Variable | Meaning | Default |
//! |---|---|---|
//! | `SPE5_SHUT_IN_OUT` | output JSON (schema `ressim-spe5-shut-in/1`) | required for the options test; optional for the acceptance test |
//! | `SPE5_MAX_DT_DAYS` | cap on each call's `dt` | none (the interval's remainder) |
//! | `SPE5_SHUT_IN_STOP` | `0`: record the first firing step but keep going | `1` |
//! | `SPE5_LAST_DAY` | stop at this report time if nothing else stops the run first | 7305 |
//! | `SPE5_PEAK_FROM_DAY` | first day of the window over which the producer water-cut peak is tracked | 6209.25 (the start of year 17) |
//! | `SPE5_SEED_OUT` | on a failure, write the failing call's starting checkpoint here | none |
//!
//! The output carries one report per interval (and, when the stop falls inside an interval, the
//! stopping step as the last report), the first firing step, the peak water cut over accepted steps
//! in the window, and the work counts. `tools/jutul/spe5_compare.py --write-shut-in-record` turns
//! it into the run record `tools/opm_flow/compare_small_direct.py` compares against the matched
//! sub-monthly JutulDarcy fixture.
use super::api::{Checkpoint, CompositionalCase, Snapshot};
use serde_json::{Value, json};
use std::path::PathBuf;
use std::time::Instant;

const MONTH_DAYS: f64 = 30.4375;
/// The scenario's report interval (`comp_spe5_wag.ts` → `delta_t_days`).
const INTERVAL_DAYS: f64 = MONTH_DAYS / 6.0;
/// 20 years at the deck's calendar month.
const HORIZON_DAYS: f64 = 240.0 * MONTH_DAYS;
/// 10 Mscf/STB as separator m³/m³, the scenario's `gor-threshold`.
const GOR_LIMIT_M3_PER_M3: f64 = 10.0 * 1000.0 * 0.028316846592 / 0.158987294928;
/// WOR 5 STB/STB as surface water cut, the scenario's `watercut-threshold`.
const WATER_CUT_LIMIT: f64 = 5.0 / 6.0;
/// The start of year 17, the gas year in which the water slug of year 16 reaches the producer.
const DEFAULT_PEAK_FROM_DAY: f64 = 17.0 * 365.25;

/// The window the acceptance replay asserts the stop falls in: months 206-208, one month either
/// side of the measured stop at 6285.34375 d (report 1239, in month 207). The matched JutulDarcy
/// fixture stops on the same report (`docs/SPE5_VALIDATION.md`, "Case 1 to its published
/// shut-in"). A stop outside it is a change to re-measure, not a tolerance to widen.
const EXPECTED_STOP_WINDOW_DAYS: (f64, f64) = (206.0 * MONTH_DAYS, 208.0 * MONTH_DAYS);

fn spe5_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../../opm/compositional/spe5")
}

fn env_or<T: std::str::FromStr>(name: &str) -> Option<T> {
    std::env::var(name).ok().and_then(|v| v.parse().ok())
}

/// The producing side of the surface ledger, summed over wells, as positive volumes per day.
///
/// The same rule as `producedSurfaceRates` in `src/lib/compositional/surfaceLedger.ts`: per-well
/// rates are signed, and only the negative (producing) side of each counts.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Produced {
    liquid: f64,
    vapour: f64,
    water: f64,
}

fn produced(snapshot: &Snapshot) -> Option<Produced> {
    let wells = snapshot.well_surface_rates.as_ref()?;
    let side = |v: f64| if v.is_finite() { (-v).max(0.0) } else { 0.0 };
    let mut out = Produced {
        liquid: 0.0,
        vapour: 0.0,
        water: 0.0,
    };
    for well in wells {
        out.liquid += side(well.liquid_m3_per_day);
        out.vapour += side(well.vapour_m3_per_day);
        out.water += side(well.water_m3_per_day.unwrap_or(0.0));
    }
    Some(out)
}

/// The producer's separator gas/liquid ratio, as `evaluateCompositionalTerminationPolicy` takes it:
/// vapour with no liquid is unbounded, nothing at all is undefined.
fn gor(p: &Produced) -> Option<f64> {
    if p.liquid > 0.0 {
        Some(p.vapour / p.liquid)
    } else if p.vapour > 0.0 {
        Some(f64::INFINITY)
    } else {
        None
    }
}

/// The producer's surface water cut, as `producerWatercut` in `terminationPolicy.ts` takes it.
fn water_cut(p: &Produced) -> f64 {
    let liquid = p.liquid + p.water;
    if liquid <= 1e-12 {
        0.0
    } else {
        (p.water / liquid).clamp(0.0, 1.0)
    }
}

/// The scenario's `mode: 'any'` policy, conditions in declaration order: GOR first, then water
/// cut. Returns the first matching condition's name.
fn shut_in_reason(p: &Produced) -> Option<&'static str> {
    if gor(p).is_some_and(|g| g.max(0.0) >= GOR_LIMIT_M3_PER_M3) {
        Some("gor")
    } else if water_cut(p) >= WATER_CUT_LIMIT {
        Some("watercut")
    } else {
        None
    }
}

/// A JSON number, or `null` for a value JSON cannot carry (an unbounded GOR).
fn finite(value: Option<f64>) -> Value {
    match value {
        Some(v) if v.is_finite() => json!(v),
        _ => Value::Null,
    }
}

/// One report: the fields the SPE5 comparison reads, not the whole snapshot.
fn report(snapshot: &Snapshot, counts: &Counts, wall_s: f64) -> Value {
    let p = produced(snapshot).expect("SPE5 reports surface rates");
    let cumulative = snapshot
        .cumulative_well_surface_production_volumes
        .as_ref()
        .and_then(|wells| wells.first())
        .expect("SPE5 reports cumulative surface production");
    json!({
        "day": snapshot.time_days,
        "pressure": snapshot.pressure,
        "sw": snapshot.water.as_ref().expect("SPE5 carries water").saturation,
        "sg": snapshot.vapour_saturation,
        "producer_oil_m3_day": p.liquid,
        "producer_gas_m3_day": p.vapour,
        "producer_water_m3_day": p.water,
        "producer_gor_m3_m3": finite(gor(&p)),
        "producer_watercut": water_cut(&p),
        "producer_bhp_bar": snapshot.well_bhp_bar.first(),
        "cumulative_liquid_m3": cumulative.liquid_m3,
        "cumulative_vapour_m3": cumulative.vapour_m3,
        "cumulative_water_m3": cumulative.water_m3,
        "accepted_steps": counts.steps,
        "failed_attempts": counts.failed_attempts,
        "accepted_newton": counts.newton,
        "wall_s": wall_s,
    })
}

#[derive(Clone, Copy, Default)]
struct Counts {
    steps: usize,
    failed_attempts: usize,
    newton: usize,
}

struct Options {
    cap: Option<f64>,
    stop: bool,
    last_day: f64,
    peak_from_day: f64,
    seed_out: Option<String>,
}

struct Outcome {
    body: Value,
    stop: Option<Value>,
    failure: Option<Value>,
    reached_day: f64,
}

fn run(options: &Options) -> Outcome {
    let text = std::fs::read_to_string(spe5_dir().join("case.json")).expect("read case.json");
    let mut case =
        CompositionalCase::new(serde_json::from_str(&text).expect("parse")).expect("admissible");
    let clock = Instant::now();
    let start = case.time_days();
    // The worker's tolerance: below this, the remainder is clock round-off.
    let tolerance = INTERVAL_DAYS * 1e-9;
    let intervals = ((options.last_day - start) / INTERVAL_DAYS).round() as usize;

    let mut reports: Vec<Value> = Vec::new();
    let mut stop: Option<Value> = None;
    let mut failure: Option<Value> = None;
    let mut peak: Option<(f64, f64)> = None;
    let mut totals = Counts::default();

    'intervals: for interval in 0..intervals {
        let interval_clock = Instant::now();
        // `startDays + (step + 1) * dtDays`, exactly as `CompositionalSession.run` computes it.
        let target = start + (interval + 1) as f64 * INTERVAL_DAYS;
        let mut counts = Counts::default();
        let mut remaining = target - case.time_days();
        while remaining > tolerance {
            let request = options.cap.map_or(remaining, |cap| cap.min(remaining));
            // The failing call's own starting state, not the interval's: a cut step can succeed
            // and the next call fail on the remainder.
            let seed: Option<Checkpoint> = options.seed_out.as_ref().map(|_| case.checkpoint());
            let outcome = case.step(request);
            counts.failed_attempts += outcome
                .attempts
                .saturating_sub(usize::from(outcome.succeeded()));
            if !outcome.succeeded() {
                failure = Some(json!({
                    "interval": interval + 1, "day": outcome.time_days,
                    "attempts": outcome.attempts, "failure": format!("{:?}", outcome.failure),
                    "interval_accepted_steps": counts.steps,
                    "interval_failed_attempts": counts.failed_attempts,
                    "call_request_days": request,
                }));
                if let (Some(path), Some(seed)) = (&options.seed_out, &seed) {
                    write(path, &serde_json::to_value(seed).expect("serialize seed"));
                }
                // The failing interval's accepted steps and attempts are work the run did; they
                // count in the totals although the interval emits no report.
                accumulate(&mut totals, &counts);
                break 'intervals;
            }
            counts.steps += 1;
            counts.newton += outcome.newton_iterations;
            let snapshot = case.snapshot();
            let p = produced(&snapshot).expect("SPE5 reports surface rates");
            let wc = water_cut(&p);
            if snapshot.time_days >= options.peak_from_day - 1e-9
                && peak.is_none_or(|(best, _)| wc > best)
            {
                peak = Some((wc, snapshot.time_days));
            }
            if stop.is_none()
                && let Some(reason) = shut_in_reason(&p)
            {
                stop = Some(json!({
                    "day": snapshot.time_days, "reason": reason, "interval": interval + 1,
                    "on_report_boundary": (target - snapshot.time_days).abs() <= tolerance,
                    "producer_watercut": wc, "producer_gor_m3_m3": finite(gor(&p)),
                    "producer_oil_m3_day": p.liquid, "producer_gas_m3_day": p.vapour,
                    "producer_water_m3_day": p.water,
                }));
                if options.stop {
                    // The worker reports the matching state and ends the batch before any later
                    // step in the interval is attempted.
                    reports.push(report(
                        &snapshot,
                        &counts,
                        interval_clock.elapsed().as_secs_f64(),
                    ));
                    accumulate(&mut totals, &counts);
                    break 'intervals;
                }
            }
            remaining = target - case.time_days();
        }
        reports.push(report(
            &case.snapshot(),
            &counts,
            interval_clock.elapsed().as_secs_f64(),
        ));
        accumulate(&mut totals, &counts);
    }

    let reached_day = case.time_days();
    let wall_s = clock.elapsed().as_secs_f64();
    let body = json!({
        "schema": "ressim-spe5-shut-in/1",
        "settings": {
            "seed": "scratch", "interval_days": INTERVAL_DAYS, "max_dt_days": options.cap,
            "stop_at_shut_in": options.stop, "last_day": options.last_day,
            "peak_from_day": options.peak_from_day, "tolerance": 1e-8, "max_attempts": 10,
            "request": "target - now, as CompositionalSession.run, or the cap",
            "gor_limit_m3_m3": GOR_LIMIT_M3_PER_M3, "watercut_limit": WATER_CUT_LIMIT,
        },
        "reached_day": reached_day,
        "stopped": stop,
        "failed": failure,
        "peak_watercut": peak.map(|(wc, day)| json!({"watercut": wc, "day": day})),
        "totals": {
            "accepted_steps": totals.steps, "failed_attempts": totals.failed_attempts,
            "accepted_newton": totals.newton, "wall_s": wall_s,
        },
        "component_ids": case.snapshot().component_ids,
        "reports": reports,
    });
    println!(
        "SPE5 shut-in replay: reached {reached_day:.4} d; stop {stop:?}; failure {failure:?}; \
         peak water cut {peak:?}; {} steps, {} failed attempts, {} Newton; wall {wall_s:.0} s",
        totals.steps, totals.failed_attempts, totals.newton
    );
    Outcome {
        body,
        stop,
        failure,
        reached_day,
    }
}

fn accumulate(totals: &mut Counts, counts: &Counts) {
    totals.steps += counts.steps;
    totals.failed_attempts += counts.failed_attempts;
    totals.newton += counts.newton;
}

fn write(path: &str, body: &Value) {
    std::fs::write(path, serde_json::to_string(body).expect("serialize")).expect("write");
}

/// The thresholds are the scenario's, in the same units, and the policy reads them the same way
/// the worker does: `gte` on both, GOR first, vapour with no liquid is an unbounded GOR.
#[test]
fn comp_spe5_shut_in_policy_matches_the_scenario() {
    assert_eq!(GOR_LIMIT_M3_PER_M3, 1781.0760667903526);
    assert_eq!(WATER_CUT_LIMIT, 5.0 / 6.0);
    assert_eq!(INTERVAL_DAYS * 6.0, MONTH_DAYS);
    let at = |liquid, vapour, water| Produced {
        liquid,
        vapour,
        water,
    };
    assert_eq!(shut_in_reason(&at(100.0, 100.0 * 1781.0, 400.0)), None);
    assert_eq!(
        shut_in_reason(&at(100.0, 100.0 * 1781.0760667903526, 0.0)),
        Some("gor")
    );
    assert_eq!(shut_in_reason(&at(100.0, 0.0, 500.0)), Some("watercut"));
    assert_eq!(shut_in_reason(&at(100.0, 0.0, 499.0)), None);
    // Both at once reports the first declared condition.
    assert_eq!(shut_in_reason(&at(100.0, 2.0e5, 600.0)), Some("gor"));
    assert_eq!(shut_in_reason(&at(0.0, 1.0, 0.0)), Some("gor"));
    assert_eq!(shut_in_reason(&at(0.0, 0.0, 0.0)), None);
}

/// #154 acceptance: SPE5 Case 1 from scratch at the scenario interval reaches the published
/// shut-in with no step failure.
#[test]
#[ignore = "SPE5 Case 1 to its shut-in at 5.0729 d reports; tens of minutes; run with --release"]
fn comp_spe5_case1_stops_at_the_published_shut_in() {
    let outcome = run(&Options {
        cap: None,
        stop: true,
        last_day: HORIZON_DAYS,
        peak_from_day: DEFAULT_PEAK_FROM_DAY,
        seed_out: None,
    });
    if let Ok(path) = std::env::var("SPE5_SHUT_IN_OUT") {
        write(&path, &outcome.body);
    }
    assert!(
        outcome.failure.is_none(),
        "the replay failed before the shut-in: {:?}",
        outcome.failure
    );
    let stop = outcome
        .stop
        .expect("the replay reached 7305 d without a shut-in");
    assert_eq!(stop["reason"], "watercut", "stop: {stop}");
    let day = stop["day"].as_f64().expect("stop day");
    assert_eq!(day, outcome.reached_day);
    let (lo, hi) = EXPECTED_STOP_WINDOW_DAYS;
    assert!(
        (lo..=hi).contains(&day),
        "the shut-in fired at {day:.4} d, outside [{lo}, {hi}]"
    );
    assert!(stop["producer_watercut"].as_f64().expect("water cut") >= WATER_CUT_LIMIT);
}

/// The same driver, configured through `SPE5_*` (module docs), for the refinement and 0.5 d runs.
#[test]
#[ignore = "#154 SPE5 shut-in replay; minutes to hours; configure through SPE5_* (module docs)"]
fn comp_spe5_shut_in_replay_with_options() {
    let out = std::env::var("SPE5_SHUT_IN_OUT").expect("set SPE5_SHUT_IN_OUT");
    let outcome = run(&Options {
        cap: env_or("SPE5_MAX_DT_DAYS"),
        stop: std::env::var("SPE5_SHUT_IN_STOP").map_or(true, |v| v != "0"),
        last_day: env_or("SPE5_LAST_DAY").unwrap_or(HORIZON_DAYS),
        peak_from_day: env_or("SPE5_PEAK_FROM_DAY").unwrap_or(DEFAULT_PEAK_FROM_DAY),
        seed_out: std::env::var("SPE5_SEED_OUT").ok(),
    });
    write(&out, &outcome.body);
}

/// #159: the failing call of the 2.5 d-capped replay, from its own starting state at
/// 4377.86 d (`stall_4377.json`, written by `comp_spe5_shut_in_replay_with_options` with
/// `SPE5_SEED_OUT`). Every attempt failed on a one-ulp negative dependent component in the injector
/// cell, which is roundoff in `1 - sum(z)` and not a negative composition. The call must succeed.
#[test]
fn comp_spe5_seed_4377_steps_past_a_one_ulp_dependent_overshoot() {
    let text =
        std::fs::read_to_string(spe5_dir().join("stall_4377.json")).expect("read stall_4377.json");
    let checkpoint: Checkpoint = serde_json::from_str(&text).expect("parse the seed");
    let mut case = CompositionalCase::restore(&checkpoint).expect("restore the seed");
    assert_eq!(case.time_days(), 4377.863779703776);
    let outcome = case.step(0.06330362955759483);
    assert!(outcome.succeeded(), "{outcome:?}");
}
