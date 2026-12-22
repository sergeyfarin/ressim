//! #217 (slice B of #212): a layered waterflood's vertical-permeability sensitivity, against
//! OPM Flow under timestep and spatial refinement.
//!
//! The study case is `sweep_vertical`'s 48x1x5 section (`Waterflood::layered_section(1.0)`)
//! with gravity on, a hydrostatic initial state, a fully perforated producer on BHP and the
//! injector on a reservoir-volume rate below its BHP limit. kv/kh is applied to every layer with
//! kx = ky fixed. The original ladder splits each cell into `r` x `r` in x and z. The wells
//! follow the centres of the shrinking end columns. With `KVKH_GRID=z`, only layers split and
//! the well locations stay fixed. Both ladders preserve the layer boundaries and completion
//! intervals and quote BHP at the same 2 m datum.
//!
//! `tools/layered_kvkh_audit/` invokes the `#[ignore]`d study drivers, runs Flow on the decks
//! they write and judges the result. The shared solver gate checks the layers-only geometry.
//!
//! ```bash
//! KVKH_DECK_DIR=/tmp/kvkh/decks KVKH_POINTS='0.1,1' KVKH_RATE=150 cargo test --release \
//!   --manifest-path src/lib/ressim/Cargo.toml --lib opm_layered_kvkh_write_decks -- --ignored
//! KVKH_OUT=/tmp/kvkh/ressim KVKH_SOLVER=fim KVKH_POINTS='0.1,1,0' KVKH_RATE=150 cargo test \
//!   --release --manifest-path src/lib/ressim/Cargo.toml --lib opm_layered_kvkh_run_ressim \
//!   -- --ignored --nocapture
//! KVKH_OUT=/tmp/kvkh/prereq KVKH_POINTS='0.1,1' KVKH_RATE=150 cargo test --release \
//!   --manifest-path src/lib/ressim/Cargo.toml --lib opm_layered_kvkh_prerequisites -- --ignored
//! ```
//!
//! `KVKH_POINTS` is a `;`-separated list of `kvkh,r[,ts]`. Timestep level `ts` divides the report
//! step and the saturation and pressure change limits by `2^ts`; records are still written on the
//! base 0.5 d report grid. Without `KVKH_RATE`, or with `KVKH_RATE=bhp`, the injector is on its
//! 500 bar BHP instead: that is the run the rate is fixed from.

use std::fmt::Write as _;
use std::time::Instant;

use super::opm_small_direct::{Case, DeckExtras, Waterflood, catalog_waterflood, deck_with};
use super::*;

/// `sweep_vertical`'s report schedule: 300 reports of 0.5 d.
const REPORT_STEPS: usize = 300;
const REPORT_DT_DAYS: f64 = 0.5;
/// Base-grid top cell centre: the datum both wells quote BHP at, on every grid level.
const WELL_DATUM_M: f64 = 2.0;
/// The initial pressure holds at the top of the section; every cell below is in hydrostatic
/// equilibrium with the oil column.
const HYDROSTATIC_DATUM_M: f64 = 0.0;
/// `tools/layered_kvkh_audit/ladder.json`'s `injector_rate_rm3_day`, for the scorecard cases.
const SCORECARD_RATE_RM3_DAY: f64 = 100.0;
/// Same constant as `well_control.rs`: mD * m -> (m3/day) * cP / bar.
const DARCY_METRIC_FACTOR: f64 = 8.526_988_8e-3;

#[derive(Clone, Copy, Debug)]
struct Point {
    kvkh: f64,
    refine: usize,
    ts_level: u32,
    /// Split only the layers (`KVKH_GRID=z`, #235 decision 4): dx and the wells stay put.
    /// Otherwise every base cell is split r x r, #217's ladder, which moves the end-column wells.
    layers_only: bool,
}

impl Point {
    fn key(&self) -> String {
        let level = if self.layers_only { 'z' } else { 'r' };
        format!("kvkh-{}-{level}{}", self.kvkh, self.refine)
    }
}

/// `KVKH_GRID`: `xz` (the default, #217's ladder) or `z` (layers only).
fn layers_only() -> bool {
    match std::env::var("KVKH_GRID").ok().as_deref() {
        None | Some("") | Some("xz") => false,
        Some("z") => true,
        Some(other) => panic!("KVKH_GRID is xz or z, not {other}"),
    }
}

fn points() -> Vec<Point> {
    let layers_only = layers_only();
    let spec = std::env::var("KVKH_POINTS").expect("set KVKH_POINTS, e.g. '0.1,1,0;0.1,2,0'");
    spec.split(';')
        .filter(|item| !item.trim().is_empty())
        .map(|item| {
            let fields: Vec<&str> = item.split(',').map(str::trim).collect();
            assert!(
                (2..=3).contains(&fields.len()),
                "a KVKH_POINTS entry is kvkh,r[,ts], not {item}"
            );
            Point {
                kvkh: fields[0].parse().expect("kv/kh is a number"),
                refine: fields[1].parse().expect("r is a positive integer"),
                ts_level: fields
                    .get(2)
                    .map_or(0, |ts| ts.parse().expect("ts is an integer")),
                layers_only,
            }
        })
        .collect()
}

/// The injector's reservoir-volume target, or `None` for the BHP-controlled base run.
fn injector_rate() -> Option<f64> {
    match std::env::var("KVKH_RATE").ok().as_deref() {
        None | Some("") | Some("bhp") => None,
        Some(value) => Some(value.parse().expect("KVKH_RATE is m3/day")),
    }
}

fn study_case(point: Point, rate: Option<f64>, fim: bool) -> Waterflood {
    let base = Waterflood::layered_section(1.0);
    let r = point.refine;
    assert!(r >= 1, "grid level r must be at least 1");
    // Columns split with the layers on #217's ladder, not on the layers-only one.
    let rx = if point.layers_only { 1 } else { r };
    let perm_xy: Vec<f64> = base
        .perm_xy
        .iter()
        .flat_map(|&k| std::iter::repeat_n(k, r))
        .collect();
    let perm_z = perm_xy.iter().map(|k| k * point.kvkh).collect();
    let scale = 0.5f64.powi(point.ts_level as i32);
    Waterflood {
        dims: [base.dims[0] * rx, 1, base.dims[2] * r],
        cell: [
            base.cell[0] / rx as f64,
            base.cell[1],
            base.cell[2] / r as f64,
        ],
        perm_xy,
        perm_z,
        gravity: true,
        hydrostatic_datum_m: Some(HYDROSTATIC_DATUM_M),
        producer_ij: (base.dims[0] * rx - 1, 0),
        well_datum_m: Some(WELL_DATUM_M),
        injector_rate: rate,
        stability: [
            base.stability[0] * scale,
            base.stability[1] * scale,
            base.stability[2],
        ],
        fim,
        ..base
    }
}

/// The study's base grid and timestep on FIM, as the cross-solver scorecard runs it
/// (`opm_small_direct`'s `layered-kvkh-*` cases; the driver there picks the solver).
pub(super) fn scorecard_case(kvkh: f64) -> Waterflood {
    let point = Point {
        kvkh,
        refine: 1,
        ts_level: 0,
        layers_only: false,
    };
    study_case(point, Some(SCORECARD_RATE_RM3_DAY), true)
}

fn completions(sim: &ReservoirSimulator, injector: bool) -> Vec<usize> {
    (0..sim.wells.len())
        .filter(|&idx| sim.wells[idx].injector == injector)
        .collect()
}

fn deck_summary(sim: &ReservoirSimulator) -> String {
    let mut out = String::new();
    let connections = |out: &mut String, keyword: &str, name: &str, injector: bool| {
        let _ = writeln!(out, "{keyword}");
        for idx in completions(sim, injector) {
            let well = &sim.wells[idx];
            let _ = writeln!(
                out,
                " '{name}' {} {} {} /",
                well.i + 1,
                well.j + 1,
                well.k + 1
            );
        }
        out.push_str("/\n");
    };
    connections(&mut out, "CWIR", "INJ", true);
    connections(&mut out, "CWPR", "PROD", false);
    connections(&mut out, "COPR", "PROD", false);
    connections(&mut out, "CWIT", "INJ", true);
    connections(&mut out, "CWPT", "PROD", false);
    connections(&mut out, "COPT", "PROD", false);
    connections(&mut out, "CPR", "INJ", true);
    connections(&mut out, "CPR", "PROD", false);
    connections(&mut out, "CTFAC", "INJ", true);
    connections(&mut out, "CTFAC", "PROD", false);
    out.push_str("WWIR\n 'INJ' /\nWWPR\n 'PROD' /\nWOPR\n 'PROD' /\nWWIT\n 'INJ' /\n");
    out.push_str("WWPT\n 'PROD' /\nWOPT\n 'PROD' /\nFOIP\nFWIP\n");
    out
}

#[test]
#[ignore = "writes the #217 study decks; set KVKH_DECK_DIR, KVKH_POINTS and KVKH_RATE"]
fn opm_layered_kvkh_write_decks() {
    let dir = std::env::var("KVKH_DECK_DIR").expect("set KVKH_DECK_DIR");
    let rate = injector_rate();
    for point in points() {
        let sim = catalog_waterflood(&study_case(point, rate, true));
        let extras = DeckExtras {
            multi_completion_gravity: true,
            summary: deck_summary(&sim),
        };
        let key: &'static str = Box::leak(point.key().into_boxed_str());
        let note: &'static str = Box::leak(
            format!(
                "#217 layered waterflood, kv/kh {} on every layer, grid level {} ({}x1x{}), gravity on, \
                 injector {}",
                point.kvkh,
                point.refine,
                sim.nx,
                sim.nz,
                rate.map_or("on BHP 500 bar".to_string(), |q| format!("on {q} rm3/day")),
            )
            .into_boxed_str(),
        );
        let case = Case {
            key,
            note,
            report_steps: REPORT_STEPS,
            report_dt_days: REPORT_DT_DAYS,
        };
        let path = std::path::Path::new(&dir).join(key);
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("CASE.DATA"), deck_with(&case, &sim, &extras)).unwrap();

        // The same model initialised by Flow's own EQUIL instead of ResSim's PRESSURE and SWAT,
        // run for one short step: the independent check of ResSim's hydrostatic initial state.
        let init_case = Case {
            key,
            note,
            report_steps: 1,
            report_dt_days: 1e-3,
        };
        let full = deck_with(&init_case, &sim, &extras);
        let solution = full.find("SOLUTION\n").expect("deck has SOLUTION");
        let summary = full.find("SUMMARY\n").expect("deck has SUMMARY");
        let equil = format!(
            "{}SOLUTION\nEQUIL\n  {HYDROSTATIC_DATUM_M} 300 1000 0 1* 0 1* 1* 0 /\nRPTRST\n  BASIC=2 /\n{}",
            &full[..solution],
            &full[summary..]
        );
        let path = std::path::Path::new(&dir).join(format!("{key}-equil"));
        std::fs::create_dir_all(&path).unwrap();
        std::fs::write(path.join("CASE.DATA"), equil).unwrap();
    }
}

fn json_array(values: impl IntoIterator<Item = f64>) -> String {
    let parts: Vec<String> = values.into_iter().map(|v| format!("{v:.12e}")).collect();
    format!("[{}]", parts.join(","))
}

fn inventory_sc(sim: &ReservoirSimulator) -> [f64; 2] {
    let mut total = [0.0; 2];
    for cell in 0..sim.nx * sim.ny * sim.nz {
        let masses = sim.cell_masses(cell);
        total[0] += masses.water_sc;
        total[1] += masses.oil_sc;
    }
    total
}

#[test]
#[ignore = "runs the #217 study through ResSim; set KVKH_OUT, KVKH_SOLVER, KVKH_POINTS and KVKH_RATE"]
fn opm_layered_kvkh_run_ressim() {
    let out = std::env::var("KVKH_OUT").expect("set KVKH_OUT");
    let solver = std::env::var("KVKH_SOLVER").unwrap_or_else(|_| "fim".to_string());
    let fim = match solver.as_str() {
        "fim" => true,
        "impes" => false,
        other => panic!("KVKH_SOLVER must be fim or impes, not {other}"),
    };
    // Diagnostic only: a fixed producer wellbore density [kg/m3], to bracket the effect of the
    // two simulators' different wellbore-density conventions.
    let producer_density: Option<f64> = std::env::var("KVKH_PRODUCER_DENSITY")
        .ok()
        .map(|value| value.parse().expect("KVKH_PRODUCER_DENSITY is kg/m3"));
    let rate = injector_rate();
    std::fs::create_dir_all(&out).unwrap();
    for point in points() {
        let mut sim = catalog_waterflood(&study_case(point, rate, fim));
        if let Some(density) = producer_density {
            sim.set_well_datum("producer-main".to_string(), WELL_DATUM_M, density)
                .unwrap();
        }
        sim.test_completion_rates = Some(Vec::new());
        let injector = completions(&sim, true);
        let producer = completions(&sim, false);
        let pore_volume: f64 = (0..sim.nx * sim.ny * sim.nz)
            .map(|id| sim.pore_volume_m3(id))
            .sum();
        let initial_inventory = inventory_sc(&sim);
        let initial_pressure: Vec<f64> = (0..sim.nz)
            .map(|k| sim.pressure[sim.idx(0, 0, k)])
            .collect();
        let substeps_per_report = 1usize << point.ts_level;
        let dt = REPORT_DT_DAYS / substeps_per_report as f64;
        let mut warnings: Vec<String> = Vec::new();
        let mut reports: Vec<String> = Vec::new();
        // Cumulative well totals from `rate_history` (oil, water produced; water injected, Sm3)
        // and per completion from the completion records ([water, oil], Sm3).
        let mut cum_well = [0.0f64; 3];
        let mut cum_completion = vec![[0.0f64; 2]; sim.wells.len()];
        let (mut newton_total, mut retries_total) = (0usize, 0usize);
        let mut history_seen = 0usize;
        let mut terminal = "complete".to_string();
        let started = Instant::now();
        'reports: for report in 0..REPORT_STEPS {
            let mut sum_mismatch = [0.0f64; 3];
            for sub in 0..substeps_per_report {
                let expected = (report * substeps_per_report + sub + 1) as f64 * dt;
                sim.step(dt);
                if !sim.last_solver_warning.is_empty() {
                    warnings.push(format!(
                        "t={:.6}: {}",
                        sim.time_days, sim.last_solver_warning
                    ));
                }
                if fim {
                    let stats = sim
                        .last_fim_step_stats
                        .clone()
                        .expect("FIM step records stats");
                    newton_total += stats
                        .accepted_rungs
                        .iter()
                        .flatten()
                        .map(|r| r.newton_updates)
                        .sum::<usize>();
                    retries_total += stats.linear_bad_retries
                        + stats.nonlinear_bad_retries
                        + stats.mixed_retries;
                }
                let records = sim.test_completion_rates.as_ref().unwrap();
                assert_eq!(
                    records.len(),
                    sim.rate_history.len(),
                    "one completion record per rate-history row"
                );
                for (row, record) in sim.rate_history[history_seen..]
                    .iter()
                    .zip(&records[history_seen..])
                {
                    assert_eq!(
                        record.time.to_bits(),
                        row.time.to_bits(),
                        "completion record and rate-history row describe one substep"
                    );
                    // The reported well totals, as `rate_history` carries them: oil, liquid
                    // (oil + water) and water injected. Water produced is liquid - oil, so it is
                    // integrated from that difference but checked through the liquid total,
                    // which does not lose digits to the subtraction before breakthrough.
                    let totals = [
                        row.total_production_oil,
                        row.total_production_liquid,
                        row.total_injection,
                    ];
                    let sums = [
                        producer.iter().map(|&i| record.rates[i][1]).sum::<f64>(),
                        producer
                            .iter()
                            .map(|&i| record.rates[i][0] + record.rates[i][1])
                            .sum::<f64>(),
                        -injector.iter().map(|&i| record.rates[i][0]).sum::<f64>(),
                    ];
                    for c in 0..3 {
                        let scale = totals[c].abs().max(1e-300);
                        sum_mismatch[c] = sum_mismatch[c].max((sums[c] - totals[c]).abs() / scale);
                    }
                    cum_well[0] += row.total_production_oil * record.dt_days;
                    cum_well[1] +=
                        (row.total_production_liquid - row.total_production_oil) * record.dt_days;
                    cum_well[2] += row.total_injection * record.dt_days;
                    for (idx, rates) in record.rates.iter().enumerate() {
                        cum_completion[idx][0] += rates[0] * record.dt_days;
                        cum_completion[idx][1] += rates[1] * record.dt_days;
                    }
                }
                history_seen = sim.rate_history.len();
                if (sim.time_days - expected).abs() > 1e-9 * expected.max(1.0) {
                    terminal = format!(
                        "stopped at {:.10} d of {:.10} d requested in this step",
                        sim.time_days, expected
                    );
                    break 'reports;
                }
            }
            let last_row = sim.rate_history.last().expect("a step records a row");
            let last_completion = sim
                .test_completion_rates
                .as_ref()
                .unwrap()
                .last()
                .expect("a step records completions");
            let connection_pressure = |idx: &usize| {
                let well = &sim.wells[*idx];
                well.flowing_bhp
                    .map_or(f64::NAN, |bhp| well.connection_pressure_bar(bhp))
            };
            let inventory = inventory_sc(&sim);
            reports.push(format!(
                "{{\"t\":{:.10},\"substeps\":{},\"newton\":{},\"retries\":{},\
                 \"cum_well\":{},\"inst_well\":{},\"sum_mismatch\":{},\
                 \"cum_inj\":{},\"cum_prod_water\":{},\"cum_prod_oil\":{},\
                 \"inst_inj\":{},\"inst_prod_water\":{},\"inst_prod_oil\":{},\
                 \"bhp\":{},\"cp_inj\":{},\"cp_prod\":{},\"inventory_sc\":{}}}",
                sim.time_days,
                sim.rate_history.len(),
                if fim {
                    newton_total.to_string()
                } else {
                    "null".to_string()
                },
                if fim {
                    retries_total.to_string()
                } else {
                    "null".to_string()
                },
                json_array(cum_well),
                json_array([
                    last_row.total_production_oil,
                    last_row.total_production_liquid - last_row.total_production_oil,
                    last_row.total_injection,
                ]),
                json_array(sum_mismatch),
                json_array(injector.iter().map(|&i| -cum_completion[i][0])),
                json_array(producer.iter().map(|&i| cum_completion[i][0])),
                json_array(producer.iter().map(|&i| cum_completion[i][1])),
                json_array(injector.iter().map(|&i| -last_completion.rates[i][0])),
                json_array(producer.iter().map(|&i| last_completion.rates[i][0])),
                json_array(producer.iter().map(|&i| last_completion.rates[i][1])),
                json_array([
                    sim.wells[injector[0]].flowing_bhp.unwrap_or(f64::NAN),
                    sim.wells[producer[0]].flowing_bhp.unwrap_or(f64::NAN),
                ]),
                json_array(injector.iter().map(connection_pressure)),
                json_array(producer.iter().map(connection_pressure)),
                json_array(inventory),
            ));
        }
        let wall_ms = started.elapsed().as_secs_f64() * 1e3;
        let layer = |ids: &[usize]| -> Vec<f64> {
            ids.iter()
                .map(|&i| (sim.wells[i].k / point.refine) as f64)
                .collect()
        };
        let json = format!(
            "{{\"key\":\"{}\",\"kvkh\":{},\"refine\":{},\"ts_level\":{},\"solver\":\"{solver}\",\
             \"rate\":{},\"producer_density\":{},\"nx\":{},\"nz\":{},\"dx\":{},\"dz\":{},\
             \"report_dt\":{REPORT_DT_DAYS},\"requested_days\":{},\"achieved_days\":{:.10},\
             \"terminal\":{},\"wall_ms\":{wall_ms:.3},\"warnings\":{},\
             \"injector_layer\":{},\"producer_layer\":{},\"injector_depth\":{},\"producer_depth\":{},\
             \"pore_volume_m3\":{pore_volume:.10e},\"initial_inventory_sc\":{},\
             \"initial_pressure\":{},\"reports\":[{}]}}\n",
            point.key(),
            point.kvkh,
            point.refine,
            point.ts_level,
            rate.map_or("null".to_string(), |q| q.to_string()),
            producer_density.map_or("null".to_string(), |d| d.to_string()),
            sim.nx,
            sim.nz,
            sim.dx,
            sim.dz[0],
            REPORT_STEPS as f64 * REPORT_DT_DAYS,
            sim.time_days,
            serde_json::to_string(&terminal).expect("terminal serializes"),
            serde_json::to_string(&warnings).expect("warnings serialize"),
            json_array(layer(&injector)),
            json_array(layer(&producer)),
            json_array(injector.iter().map(|&i| sim.depth_at_k(sim.wells[i].k))),
            json_array(producer.iter().map(|&i| sim.depth_at_k(sim.wells[i].k))),
            json_array(initial_inventory),
            json_array(initial_pressure),
            reports.join(","),
        );
        let name = format!(
            "{}.ts{}.{solver}{}.json",
            point.key(),
            point.ts_level,
            producer_density.map_or(String::new(), |d| format!(".rho{d}"))
        );
        std::fs::write(std::path::Path::new(&out).join(&name), json).unwrap();
        println!(
            "{name:<36} substeps={:<6} t={:<10.4} {terminal} wall={wall_ms:.0} ms warnings={}",
            sim.rate_history.len(),
            sim.time_days,
            warnings.len()
        );
    }
}

#[test]
#[ignore = "writes ResSim's grid and well inputs for the #217 prerequisite check; set KVKH_OUT and KVKH_POINTS"]
fn opm_layered_kvkh_prerequisites() {
    let out = std::env::var("KVKH_OUT").expect("set KVKH_OUT");
    let rate = injector_rate();
    std::fs::create_dir_all(&out).unwrap();
    for point in points() {
        let sim = catalog_waterflood(&study_case(point, rate, true));
        let (nx, nz) = (sim.nx, sim.nz);
        // Transmissibilities in Flow's METRIC unit, cP * rm3 / (day * bar).
        let tran_x: Vec<f64> = (0..nz)
            .flat_map(|k| (0..nx - 1).map(move |i| (i, k)))
            .map(|(i, k)| {
                DARCY_METRIC_FACTOR
                    * sim.geometric_transmissibility(sim.idx(i, 0, k), sim.idx(i + 1, 0, k), 'x')
            })
            .collect();
        let tran_z: Vec<f64> = (0..nz - 1)
            .flat_map(|k| (0..nx).map(move |i| (i, k)))
            .map(|(i, k)| {
                DARCY_METRIC_FACTOR
                    * sim.geometric_transmissibility(sim.idx(i, 0, k), sim.idx(i, 0, k + 1), 'z')
            })
            .collect();
        // Connection factor: the productivity index without its mobility, Flow's CTFAC.
        let factor = |idx: &usize| {
            let well = &sim.wells[*idx];
            let id = sim.idx(well.i, well.j, well.k);
            sim.calculate_well_productivity_index(id, well.well_radius, well.skin)
                .expect("PI")
                / sim.total_mobility(id)
        };
        let injector = completions(&sim, true);
        let producer = completions(&sim, false);
        let json = format!(
            "{{\"key\":\"{}\",\"kvkh\":{},\"refine\":{},\"nx\":{nx},\"nz\":{nz},\
             \"depth\":{},\"tran_x\":{},\"tran_z\":{},\"pressure\":{},\"sw\":{},\
             \"ctfac_inj\":{},\"ctfac_prod\":{},\"head_inj\":{},\"head_prod\":{},\
             \"datum\":{}}}\n",
            point.key(),
            point.kvkh,
            point.refine,
            json_array((0..nz).map(|k| sim.depth_at_k(k))),
            json_array(tran_x),
            json_array(tran_z),
            json_array(sim.pressure.iter().copied()),
            json_array(sim.sat_water.iter().copied()),
            json_array(injector.iter().map(factor)),
            json_array(producer.iter().map(factor)),
            json_array(injector.iter().map(|&i| sim.wells[i].head_offset_bar)),
            json_array(producer.iter().map(|&i| sim.wells[i].head_offset_bar)),
            json_array([
                sim.well_datum_depth_for(&sim.wells[injector[0]]),
                sim.well_datum_depth_for(&sim.wells[producer[0]]),
            ]),
        );
        std::fs::write(
            std::path::Path::new(&out).join(format!("{}.prereq.json", point.key())),
            json,
        )
        .unwrap();
    }
}

/// #235 decision 4: the layers-only ladder keeps dx and the wells' columns at every level,
/// while #217's ladder moves the producer's column (and both wells' cell centres) with r.
#[test]
fn layered_kvkh_layers_only_ladder_keeps_the_wells_in_place() {
    for r in [1, 2, 4, 8] {
        let point = |layers_only| Point {
            kvkh: 0.1,
            refine: r,
            ts_level: 0,
            layers_only,
        };
        let z = study_case(point(true), Some(SCORECARD_RATE_RM3_DAY), true);
        assert_eq!(z.dims, [48, 1, 5 * r]);
        assert_eq!(z.cell[0], 10.0);
        assert_eq!(z.producer_ij, (47, 0));
        assert_eq!(z.perm_z.len(), 5 * r);
        assert_eq!(point(true).key(), format!("kvkh-0.1-z{r}"));

        let xz = study_case(point(false), Some(SCORECARD_RATE_RM3_DAY), true);
        assert_eq!(xz.dims, [48 * r, 1, 5 * r]);
        assert_eq!(xz.cell[0], 10.0 / r as f64);
        assert_eq!(xz.producer_ij, (48 * r - 1, 0));
        assert_eq!(point(false).key(), format!("kvkh-0.1-r{r}"));
        // Both ladders split the layers the same way.
        assert_eq!(z.cell[2], xz.cell[2]);
        assert_eq!(z.perm_xy, xz.perm_xy);
    }
}
