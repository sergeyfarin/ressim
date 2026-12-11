"""Compare ResSim's SPE5 monthly reports with the JutulDarcy reference (#52, #116).

    python3 -I tools/jutul/spe5_compare.py RESSIM_STATES [REFERENCE]
    python3 -I tools/jutul/spe5_compare.py --ministeps JUTUL_MINISTEPS
    python3 -I tools/jutul/spe5_compare.py --references LABEL=REFERENCE LABEL=REFERENCE ...
    python3 -I tools/jutul/spe5_compare.py --validate-run REFERENCE VOLUME MAX_DT [NOT_BEFORE]
    python3 -I tools/jutul/spe5_compare.py --timestep-convergence R_REPORT R_5 R_05 J_REPORT J_5 J_05 [LAST]
    python3 -I tools/jutul/spe5_compare.py --write-comp-record REPLAY OUTPUT_DIR
    python3 -I tools/jutul/spe5_compare.py --write-shut-in-record SHUT_IN_REPLAY OUTPUT_DIR
    python3 -I tools/jutul/spe5_compare.py --shut-in-convergence R_INTERVAL R_05 J_INTERVAL J_05
    python3 -I tools/jutul/spe5_compare.py --shut-in-peaks R_5 R_2.5 R_1 [R_INTERVAL]

The last three are #154's Case 1 run to its shut-in at the scenario's 30.4375/6 d reports.
SHUT_IN_REPLAY and R_* are outputs of the ignored ResSim tests in
`compositional/spe5_shut_in_tests.rs` (schema `ressim-spe5-shut-in/1`); J_* are JutulDarcy
references with `SPE5_REPORTS_PER_MONTH=6 SPE5_STOP_AT_SHUT_IN=1`. `--write-shut-in-record` exports
the scenario-interval replay as `spe5_shut_in.comp.json` for the shared comparator.
`--shut-in-convergence` prints each run's stop and work, then the worst differences of each pair
over their shared report times through the pair's earlier stop: the 0.5 d runs against the
scenario interval, and ResSim against JutulDarcy at each. ResSim checks its policy after every
accepted step and JutulDarcy only at reports, so stops are compared on the rule they share: the
report each stop is on, or the one ending the interval it falls in. `--shut-in-peaks` prints the producer
water-cut peak over accepted steps of the fixed-cap refinement runs (`SPE5_SHUT_IN_STOP=0`).

The third form is the JutulDarcy well-volume/timestep sensitivity (tools/jutul/run-spe5-sensitivity.sh):
each reference's work, and its worst differences from the first one over months 1-217 and over all
240 months. A `REFERENCE.config.json` beside a reference, when present, supplies its configuration.

`--timestep-convergence` compares ResSim with itself and with JutulDarcy at matched timestep caps
(#116). R_* are outputs of the ignored ResSim test `comp_spe5_replay_with_timestep_options`
(schema `ressim-spe5-replay/1`) with no cap, a 5 d cap and a 0.5 d cap; J_* are JutulDarcy
references with the same caps (tools/jutul/run-spe5-sensitivity.sh: `default`, `default-dt5`,
`default-dt0.5`). It prints each ResSim run's work, conservation and stop, then the worst
differences of every pair over the report months all three ResSim runs completed, up to LAST
when given. A stop without a failure (a wall budget) is printed as it is recorded; when the runs
share no completed reports (a seeded run that stopped in its first month), the work table is
followed by an inconclusive note instead of the comparison. "Σ oil" compares the sum of monthly producer oil rates, the same rule on both sides;
the ResSim-only rows also compare true cumulative surface oil and gas at LAST.

`--validate-run` exits non-zero unless REFERENCE is a complete 240-report, 7305 d run whose
`REFERENCE.config.json` records the requested SPE5_WELL_VOLUME_M3 and SPE5_MAX_DT_DAYS settings
(`default` or a number) and, with NOT_BEFORE (a file), unless both files are newer than it.

The second form prints the "What JutulDarcy accepts" table of docs/SPE5_VALIDATION.md from the
output of tools/jutul/spe5_ministep_diagnostics.jl. Jutul's MB is summed over hydrocarbon
components only: Jutul's water "MB" is not a mass balance (it sums per-cell volume-scaled residuals
and multiplies by dt twice), so it is reported in its own column and never mixed in.

RESSIM_STATES is the output of the ignored test `comp_spe5_dump_report_states` run from month 1:

    SPE5_STATE_OUT=ressim_months.json SPE5_STATE_FIRST=1 SPE5_STATE_LAST=217 \
        cargo test --release --lib comp_spe5_dump_report_states -- --ignored

REFERENCE defaults to opm/compositional/spe5/reference.json. The script prints the markdown used in
docs/SPE5_VALIDATION.md "ResSim comparison for the late-time stall": the month-24 table, the worst
differences over the unrestricted shared months, and the monthly table. The shared Case 1 comparator
in tools/opm_flow/compare_small_direct.py applies the shut-in cutoff instead.

Conventions, matching tools/jutul/spe5_reference.jl: mean pressure is the arithmetic cell mean;
cell 33 is zero-based; GOR and water cut are at surface conditions from the producer's separator
rates; relative rate differences are |R - J| / max(|R|, |J|).
"""
import json
import math
import statistics
import sys
from pathlib import Path

CELL = 33
BHP_LIMIT_BAR = 68.9476
MONTHS = (12, 16, 24, 48, 96, 144, 192, 204, 205, 206, 207, 208, 209, 210, 211, 212, 213, 214,
          215, 216, 217, 218, 219)


def ressim_reports(path):
    return reports_from_states(json.load(open(path))["states"])


def reports_from_states(states):
    out = {}
    for state in states:
        s = state["snapshot"]
        p = s["pressure"]
        prod = s["well_surface_rates"][0]
        oil = -prod["liquid_m3_per_day"]
        gas = -prod["vapour_m3_per_day"]
        water = -prod["water_m3_per_day"]
        out[state["month"]] = {
            "day": s["time_days"],
            "mean_p_bar": sum(p) / len(p),
            "cell33_p_bar": p[CELL],
            "cell33_sw": s["water"]["saturation"][CELL],
            "cell33_sg": s["vapour_saturation"][CELL],
            "producer_oil_m3_day": oil,
            "producer_gas_m3_day": gas,
            "producer_water_m3_day": water,
            "producer_gor_m3_m3": gas / oil if oil > 0 else None,
            "producer_watercut": water / (oil + water) if oil + water > 0 else None,
            "bhp_controlled": abs(s["well_bhp_bar"][0] - BHP_LIMIT_BAR) < 1e-9,
        }
    return out


def or_dash(template, value):
    """`template.format(value)`, or "—" for a value stored as `null`: a GOR with no oil, or a
    ResSim water cut with no liquid."""
    return "—" if value is None else template.format(value)


def rel(a, b):
    m = max(abs(a), abs(b))
    return abs(a - b) / m if m > 0 else 0.0


def difference(a, b, kind):
    """A quantity table's difference: `rel_gor` for "gor", `rel` when truthy, else absolute."""
    if kind == "gor":
        return rel_gor(a, b)
    return rel(a, b) if kind else abs(a - b)


def report_gor(report):
    """A report's producer GOR (m3/m3) on the scenario's rule (#161): the stored ratio, or, where
    `null` was stored, unbounded (`inf`) for gas with no oil and `None` with no flow. Both sides
    store `null` for gas with no oil, since JSON has no infinity."""
    gor = report["producer_gor_m3_m3"]
    if gor is not None:
        return gor
    oil = report["producer_oil_m3_day"] or 0.0
    gas = report["producer_gas_m3_day"] or 0.0
    if oil > 0:
        return gas / oil
    return float("inf") if gas > 0 else None


def rel_gor(a, b):
    """`rel` for two `report_gor` values, as the scorecard's `spe5_relative_gor` takes them: two
    unbounded GORs differ by 0, an unbounded against a finite one by 1 (the limit of the ratio),
    and an undefined GOR (no flow) counts as 0."""
    a, b = (0.0 if v is None else v for v in (a, b))
    if math.isinf(a) or math.isinf(b):
        return 0.0 if math.isinf(a) and math.isinf(b) else 1.0
    return rel(a, b)


def main(ressim_path, reference_path="opm/compositional/spe5/reference.json"):
    r = ressim_reports(ressim_path)
    ref = json.load(open(reference_path))
    j = {i + 1: rep for i, rep in enumerate(ref["reports"])}
    shared = sorted(set(r) & set(j))
    print(f"ResSim months {min(r)}-{max(r)}; reference {len(j)} reports; shared {len(shared)}\n")

    m = 24
    rows = [("Mean pressure, bar", "mean_p_bar", "{:.2f}"),
            ("Cell-33 pressure, bar", "cell33_p_bar", "{:.2f}"),
            ("Cell-33 Sw", "cell33_sw", "{:.4f}"), ("Cell-33 Sg", "cell33_sg", "{:.4f}"),
            ("Producer oil, m³/d", "producer_oil_m3_day", "{:.1f}"),
            ("Producer gas, m³/d", "producer_gas_m3_day", "{:,.0f}"),
            ("Producer water, m³/d", "producer_water_m3_day", "{:.5f}"),
            ("GOR, m³/m³", "producer_gor_m3_m3", "{:.1f}"),
            ("Water cut", "producer_watercut", "{:.3e}")]
    print(f"Month {m} ({j[m]['day']:.1f} d):\n")
    print("| Quantity | ResSim | JutulDarcy |\n|---|---:|---:|")
    for label, key, fmt in rows:
        print(f"| {label} | {or_dash(fmt, r[m][key])} | {or_dash(fmt, j[m][key])} |")

    r_switch = next((k for k in shared if r[k]["bhp_controlled"]), None)
    j_switch = next((k for k in shared if j[k]["producer_control"] != "orat"), None)
    print(f"\nProducer rate-to-BHP switch: ResSim month {r_switch}, JutulDarcy month {j_switch}\n")

    worst = {}
    for k in shared:
        for name, val in (
            ("mean pressure, bar", abs(r[k]["mean_p_bar"] - j[k]["mean_p_bar"])),
            ("cell-33 pressure, bar", abs(r[k]["cell33_p_bar"] - j[k]["cell33_p_bar"])),
            ("producer oil, relative", rel(r[k]["producer_oil_m3_day"], j[k]["producer_oil_m3_day"])),
            ("GOR, relative", rel_gor(report_gor(r[k]), report_gor(j[k]))),
            ("water cut, absolute", abs((r[k]["producer_watercut"] or 0) - (j[k]["producer_watercut"] or 0))),
            ("cell-33 Sg, absolute", abs(r[k]["cell33_sg"] - j[k]["cell33_sg"])),
        ):
            if val > worst.get(name, (-1, 0))[0]:
                worst[name] = (val, k)
    print("| Worst difference over the shared months | Value | Month |\n|---|---:|---:|")
    for name, (val, k) in worst.items():
        shown = f"{100 * val:.1f}%" if "relative" in name else f"{val:.4g}"
        print(f"| {name} | {shown} | {k} |")

    print("\n| month | day | mean p R / J (bar) | cell 33 p R / J (bar) | Sw 33 R / J | Sg 33 R / J "
          "| oil R / J (m³/d) | GOR R / J (m³/m³) | WC R / J | Jutul ministeps / Newton |")
    print("|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|")
    for k in MONTHS:
        if k not in j:
            continue
        jj, d = j[k], j[k]["diagnostics"]
        if k in r:
            rr = r[k]
            cells = (f"{rr['mean_p_bar']:.2f} / {jj['mean_p_bar']:.2f}",
                     f"{rr['cell33_p_bar']:.2f} / {jj['cell33_p_bar']:.2f}",
                     f"{rr['cell33_sw']:.4f} / {jj['cell33_sw']:.4f}",
                     f"{rr['cell33_sg']:.4f} / {jj['cell33_sg']:.4f}",
                     f"{rr['producer_oil_m3_day']:.1f} / {jj['producer_oil_m3_day']:.1f}",
                     f"{or_dash('{:.1f}', rr['producer_gor_m3_m3'])} / "
                     f"{or_dash('{:.1f}', jj['producer_gor_m3_m3'])}",
                     f"{or_dash('{:.5f}', rr['producer_watercut'])} / {jj['producer_watercut']:.5f}")
        else:
            cells = (f"— / {jj['mean_p_bar']:.2f}", f"— / {jj['cell33_p_bar']:.2f}",
                     f"— / {jj['cell33_sw']:.4f}", f"— / {jj['cell33_sg']:.4f}",
                     f"— / {jj['producer_oil_m3_day']:.1f}", f"— / {or_dash('{:.1f}', jj['producer_gor_m3_m3'])}",
                     f"— / {jj['producer_watercut']:.5f}")
        print(f"| {k} | {jj['day']:.2f} | " + " | ".join(cells)
              + f" | {d['ministeps']} / {d['newton_iterations']} |")


def ministeps(path):
    with open(path) as f:
        data = json.load(f)
    config = data.get("configuration") or {"well_volume_m3": data.get("well_volume_m3")}
    print(f"configuration: {json.dumps(config)}\n")
    groups = {}
    for m in data["ministeps"]:
        key = "205–215" if m["month"] <= 215 else str(m["month"])
        groups.setdefault(key, []).append(m)
    print("| Month | Accepted / failed ministeps | Median accepted dt (d) "
          "| Accepted with MB > 1e-8 / > 5e-8 | Accepted with CNV > 1e-4 "
          "| Σ accepted MB, worst hydrocarbon | Σ accepted Jutul water \"MB\" |")
    print("|---|---|---|---|---|---|---|")
    total = {}
    for key, ms in groups.items():
        accepted = [m for m in ms if m["success"]]
        failed = len(ms) - len(accepted)
        final = [m["newton"][-1] for m in accepted]

        def hc(d):
            return {k: v for k, v in d.items() if k != "Water"}
        mb = [max(hc(n["MB"]).values()) for n in final]
        cnv = [max(hc(n["CNV"]).values()) for n in final]
        sums = {}
        for n in final:
            for k, v in n["MB"].items():
                sums[k] = sums.get(k, 0.0) + v
                total[k] = total.get(k, 0.0) + v
        worst = max((k for k in sums if k != "Water"), key=sums.get, default=None)
        median = statistics.median(m["dt_days"] for m in accepted) if accepted else float("nan")
        print(f"| {key} | {len(accepted):,} / {failed:,} | {median:.3g} "
              f"| {sum(v > 1e-8 for v in mb)} / {sum(v > 5e-8 for v in mb)} "
              f"| {sum(v > 1e-4 for v in cnv)} "
              f"| {sums[worst]:.2g} ({worst}) | {sums.get('Water', 0.0):.2g} |")
    worst = max((k for k in total if k != "Water"), key=total.get)
    print(f"\nΣ accepted MB over all months, worst hydrocarbon: {total[worst]:.3g} ({worst}); "
          f"Jutul water \"MB\": {total.get('Water', 0.0):.3g}")


def reference_reports(path):
    ref = json.load(open(path))
    return {i + 1: rep for i, rep in enumerate(ref["reports"])}, ref


def references(args):
    runs = []
    for arg in args:
        label, path = arg.split("=", 1)
        reports, ref = reference_reports(path)
        try:
            config = json.load(open(path + ".config.json"))
        except FileNotFoundError:
            config = None
        runs.append((label, reports, ref, config))
    print("| Run | Well volumes (m³) PROD / INJW / INJG | Max dt (d) | Completed | Ministeps / Newton "
          "/ failed | Month 216 / 217 / 218 / 219 ministeps | First declared stop |")
    print("|---|---|---|---|---|---|---|")
    for label, reports, ref, config in runs:
        if config:
            v = config["well_volumes_m3"]
            vols = " / ".join(f"{v[w][0]:.3g}" for w in ("PROD", "INJW", "INJG"))
            maxdt = config["max_timestep_days"]
            maxdt = "report" if isinstance(maxdt, str) else f"{maxdt:g}"
        else:
            vols, maxdt = "not recorded", "not recorded"
        d = [r["diagnostics"] for r in reports.values()]
        work = (f"{sum(x['ministeps'] for x in d):,} / {sum(x['newton_iterations'] for x in d):,} / "
                f"{sum(x['failed_ministeps'] for x in d):,}")
        crossing = " / ".join(f"{reports[m]['diagnostics']['ministeps']:,}" if m in reports else "—"
                              for m in (216, 217, 218, 219))
        stop = ref.get("stopped") or {}
        stop = f"{stop.get('day')} d, {stop.get('reason')}" if stop else "none"
        print(f"| {label} | {vols} | {maxdt} | {ref.get('completed')} ({len(reports)} reports) "
              f"| {work} | {crossing} | {stop} |")

    base_label, base = runs[0][0], runs[0][1]
    print(f"\nWorst difference from `{base_label}`, months 1–217 / all shared months (month):\n")
    quantities = (
        ("mean p (bar)", lambda r: r["mean_p_bar"], False),
        ("cell-33 p (bar)", lambda r: r["cell33_p_bar"], False),
        ("producer oil (rel.)", lambda r: r["producer_oil_m3_day"], True),
        ("GOR (rel.)", report_gor, "gor"),
        ("water cut (abs.)", lambda r: r["producer_watercut"] or 0.0, False),
        ("cell-33 Sg (abs.)", lambda r: r["cell33_sg"], False),
    )
    print("| Run | " + " | ".join(q[0] for q in quantities) + " |")
    print("|---|" + "---|" * len(quantities))
    for label, reports, _, _ in runs[1:]:
        cells = []
        for _, get, relative in quantities:
            out = []
            for last in (217, 240):
                worst, at = -1.0, None
                for m in sorted(set(base) & set(reports)):
                    if m > last:
                        continue
                    a, b = get(base[m]), get(reports[m])
                    v = difference(a, b, relative)
                    if v > worst:
                        worst, at = v, m
                shown = f"{100 * worst:.1f}%" if relative else f"{worst:.3g}"
                out.append(f"{shown} ({at})")
            cells.append(" / ".join(out))
        print(f"| {label} | " + " | ".join(cells) + " |")


def validate_run(path, volume, max_dt, not_before=None):
    import math
    import os
    problems = []
    config_path = path + ".config.json"
    try:
        ref = json.load(open(path))
        config = json.load(open(config_path))
    except (OSError, ValueError) as err:
        sys.exit(f"{path}: unreadable output or configuration: {err}")
    if ref.get("schema") != "ressim-spe5-reference/1":
        problems.append(f"schema {ref.get('schema')!r}")
    if ref.get("completed") is not True or ref.get("failed_at") is not None:
        problems.append(f"completed={ref.get('completed')!r} failed_at={ref.get('failed_at')!r}")
    reports = ref.get("reports") or []
    if len(reports) != 240:
        problems.append(f"{len(reports)} reports, expected 240")
    elif any(not math.isclose(r["day"], 30.4375 * (i + 1), abs_tol=1e-9)
             for i, r in enumerate(reports)):
        problems.append("report days are not the 30.4375 d schedule")
    if not math.isclose(float(ref.get("reached_day") or 0.0), 7305.0, abs_tol=1e-9):
        problems.append(f"reached_day={ref.get('reached_day')!r}")

    def expected(setting, default_label):
        return default_label if setting == "default" else float(setting)
    want_volume = expected(volume, "jutuldarcy-default")
    want_dt = expected(max_dt, "jutuldarcy-default (1 year)")
    if config.get("well_volume_setting") != want_volume:
        problems.append(f"well_volume_setting {config.get('well_volume_setting')!r}, "
                        f"requested {want_volume!r}")
    if config.get("max_timestep_days") != want_dt:
        problems.append(f"max_timestep_days {config.get('max_timestep_days')!r}, "
                        f"requested {want_dt!r}")
    if want_volume != "jutuldarcy-default":
        vols = [v for w in config.get("well_volumes_m3", {}).values() for v in w]
        if len(vols) != 3 or any(v != want_volume for v in vols):
            problems.append(f"resolved well volumes {vols}, requested {want_volume}")
    if config.get("jutuldarcy") != ref.get("jutuldarcy"):
        problems.append("configuration and reference name different JutulDarcy versions")
    if not_before is not None:
        start = os.path.getmtime(not_before)
        for f in (path, config_path):
            if os.path.getmtime(f) < start:
                problems.append(f"{f} is older than {not_before} (stale)")
    if problems:
        sys.exit(f"{path}: " + "; ".join(problems))
    print(f"{path}: valid (volume {volume}, max dt {max_dt}, 240 reports through 7305 d)")


def replay_reports(path):
    with open(path) as f:
        data = json.load(f)
    if data.get("schema") != "ressim-spe5-replay/1":
        sys.exit(f"{path}: schema {data.get('schema')!r}, expected ressim-spe5-replay/1")
    reports = reports_from_states(data["months"])
    for m in data["months"]:
        reports[m["month"]]["cumulative"] = \
            m["snapshot"]["cumulative_well_surface_production_volumes"][0]
    return reports, data


def write_comp_record(path, output_dir):
    """Export the default from-scratch replay in the shared compositional record format."""
    surface, replay = replay_reports(path)
    settings = replay["settings"]
    defaults = {
        "seed": "scratch", "start_day": 0.0, "max_dt_days": None, "max_attempts": 10,
        "wall_budget_s": None, "tolerance": 1e-8, "dt_memory_growth": None,
        "flash_refinement": False, "n1": False, "seed_recovery": False,
        "line_search": False, "step_damping": 1.0,
        "request": "end - now from the snapshot time, or the cap",
    }
    changed = set(settings) - defaults.keys() - {"last_month"}
    changed.update(key for key, default in defaults.items() if key not in settings or settings[key] != default)
    if changed:
        sys.exit(f"{path}: use default SPE5 replay settings (different or missing: {', '.join(sorted(changed))})")
    months = replay["months"]
    if not months or [report["month"] for report in months] != list(range(1, len(months) + 1)):
        sys.exit(f"{path}: expected contiguous reports from a from-scratch SPE5 replay")

    reports = []
    for month in months:
        snapshot = month["snapshot"]
        producer = surface[month["month"]]
        cumulative = producer["cumulative"]
        reports.append({
            "t": snapshot["time_days"],
            "p": snapshot["pressure"],
            "sw": snapshot["water"]["saturation"],
            "sg": snapshot["vapour_saturation"],
            "z": snapshot["composition"],
            "average_pressure_bar": producer["mean_p_bar"],
            "surface": {
                "liquid_rate_m3_per_day": producer["producer_oil_m3_day"],
                "vapour_rate_m3_per_day": producer["producer_gas_m3_day"],
                "water_rate_m3_per_day": producer["producer_water_m3_day"],
                "cumulative_liquid_m3": cumulative["liquid_m3"],
                "cumulative_vapour_m3": cumulative["vapour_m3"],
                "cumulative_water_m3": cumulative["water_m3"],
                "gas_liquid_ratio": producer["producer_gor_m3_m3"],
                "water_cut": producer["producer_watercut"],
            },
            "substeps": month["accepted_steps"],
            "newton": month["accepted_newton"],
            "retries": month["failed_attempts"],
            "retry_newton": None,
            "wall_ms": 1000 * month["wall_s"],
        })
    directory = Path(output_dir)
    directory.mkdir(parents=True, exist_ok=True)
    record = {
        "case": "spe5", "solver": "compositional", "backend": "", "run": "comp",
        "component_ids": months[0]["snapshot"]["component_ids"], "warnings": [],
        "history_columns": [], "history": [], "reports": reports,
        "wall_ms": sum(report["wall_ms"] for report in reports),
    }
    (directory / "spe5.comp.json").write_text(json.dumps(record, allow_nan=False) + "\n")


SHUT_IN_SCHEMA = "ressim-spe5-shut-in/1"
SHUT_IN_INTERVAL = 30.4375 / 6
CASE = Path(__file__).resolve().parents[2] / "opm/compositional/spe5/case.json"


def pore_volume_weights(case_path=CASE):
    """Static pore-volume weights per cell: dx, dy and porosity are uniform, so the layer's
    thickness. The same rule as `PV_WEIGHTS` in tools/jutul/spe5_reference.jl."""
    with open(case_path) as f:
        grid = json.load(f)["grid"]
    box = grid["box_grid"]
    per_layer = box["nx"] * box["ny"]
    return [box["layer_dz_m"][cell // per_layer] for cell in range(grid["cells"])]


def shut_in_replay(path):
    with open(path) as f:
        data = json.load(f)
    if data.get("schema") != SHUT_IN_SCHEMA:
        sys.exit(f"{path}: schema {data.get('schema')!r}, expected {SHUT_IN_SCHEMA}")
    return data


def on_interval(day):
    k = round(day / SHUT_IN_INTERVAL)
    return k if abs(day - k * SHUT_IN_INTERVAL) <= 1e-6 * max(1.0, day) else None


def write_shut_in_record(path, output_dir):
    """Export the scenario-interval replay to its shut-in in the shared compositional record format."""
    replay = shut_in_replay(path)
    settings = replay["settings"]
    defaults = {"seed": "scratch", "interval_days": SHUT_IN_INTERVAL, "max_dt_days": None,
                "stop_at_shut_in": True, "last_day": 7305.0, "tolerance": 1e-8, "max_attempts": 10}
    changed = sorted(key for key, value in defaults.items() if settings.get(key) != value)
    if changed:
        sys.exit(f"{path}: use the scenario-interval replay (different or missing: {', '.join(changed)})")
    if replay.get("failed"):
        sys.exit(f"{path}: the replay failed at {replay['failed'].get('day')} d before any shut-in")
    weights = pore_volume_weights()
    total = sum(weights)
    stop = replay.get("stopped")
    # The replay emits one report per interval, plus the stopping step as its last report when
    # the stop falls inside an interval; its own `on_report_boundary` flag says which, so a stop
    # a hair before a report time is never taken for that report.
    between = stop is not None and stop.get("on_report_boundary") is False
    if between and replay["reports"][-1]["day"] != stop["day"]:
        sys.exit(f"{path}: the stop at {stop['day']} d is not the replay's last report")
    reports = []
    for index, r in enumerate(replay["reports"]):
        p = r["pressure"]
        if len(p) != len(weights):
            sys.exit(f"{path}: {len(p)} cells, the case has {len(weights)}")
        reports.append({
            "t": r["day"], "scheduled": not (between and index == len(replay["reports"]) - 1),
            "p": p, "sw": r["sw"], "sg": r["sg"],
            "average_pressure_bar": sum(p) / len(p),
            "pv_average_pressure_bar": sum(x * w for x, w in zip(p, weights)) / total,
            "surface": {
                "liquid_rate_m3_per_day": r["producer_oil_m3_day"],
                "vapour_rate_m3_per_day": r["producer_gas_m3_day"],
                "water_rate_m3_per_day": r["producer_water_m3_day"],
                "cumulative_liquid_m3": r["cumulative_liquid_m3"],
                "cumulative_vapour_m3": r["cumulative_vapour_m3"],
                "cumulative_water_m3": r["cumulative_water_m3"],
                "gas_liquid_ratio": r["producer_gor_m3_m3"],
                "water_cut": r["producer_watercut"],
            },
            "substeps": r["accepted_steps"], "newton": r["accepted_newton"],
            "retries": r["failed_attempts"], "retry_newton": None, "wall_ms": 1000 * r["wall_s"],
        })
    directory = Path(output_dir)
    directory.mkdir(parents=True, exist_ok=True)
    record = {
        "case": "spe5_shut_in", "solver": "compositional", "backend": "", "run": "comp",
        "component_ids": replay["component_ids"], "warnings": [],
        "history_columns": [], "history": [], "reports": reports,
        "stop": None if stop is None else {"day": stop["day"], "reason": stop["reason"]},
        "wall_ms": sum(report["wall_ms"] for report in reports),
    }
    (directory / "spe5_shut_in.comp.json").write_text(json.dumps(record, allow_nan=False) + "\n")


def shut_in_series(path):
    """(label kind, reports by interval index, stop, run summary) for a ResSim replay or a
    JutulDarcy reference, in one vocabulary."""
    with open(path) as f:
        data = json.load(f)
    if data.get("schema") == SHUT_IN_SCHEMA:
        weights = pore_volume_weights()
        stop = data.get("stopped")
        between = stop is not None and stop.get("on_report_boundary") is False
        series = {}
        for index, r in enumerate(data["reports"]):
            if between and index == len(data["reports"]) - 1:
                continue  # the stopping step, inside an interval: a stop, not a report
            k = on_interval(r["day"])
            if k is None:
                sys.exit(f"{path}: report at {r['day']} d is not on the 30.4375/6 d interval")
            p = r["pressure"]
            series[k] = {"day": r["day"], "mean_p_bar": sum(p) / len(p),
                         "pv_mean_p_bar": sum(x * w for x, w in zip(p, weights)) / sum(weights),
                         "producer_oil_m3_day": r["producer_oil_m3_day"],
                         "producer_gas_m3_day": r["producer_gas_m3_day"],
                         "producer_gor_m3_m3": r["producer_gor_m3_m3"],
                         "producer_watercut": r["producer_watercut"]}
        totals = data["totals"]
        work = (f"{totals['accepted_steps']:,} steps / {totals['failed_attempts']:,} failed / "
                f"{totals['accepted_newton']:,} Newton, {totals['wall_s']:,.0f} s")
        stop = stop and {"day": stop["day"], "reason": stop["reason"],
                         "water_cut": stop["producer_watercut"], "report": stop["interval"],
                         "on_report": not between, "checked": "each accepted step"}
        failed = data.get("failed")
        return ("ResSim", data["settings"].get("max_dt_days"), series, stop, failed, work)
    if data.get("schema") != "ressim-spe5-reference/1":
        sys.exit(f"{path}: not a ResSim shut-in replay or a JutulDarcy SPE5 reference")
    series = {}
    for r in data["reports"]:
        k = on_interval(r["day"])
        if k is None:
            sys.exit(f"{path}: report at {r['day']} d is not on the 30.4375/6 d interval")
        series[k] = r
    stop = data.get("stopped")
    stop = stop and {"day": stop["day"], "reason": stop["reason"], "water_cut": stop["watercut"],
                     "report": on_interval(stop["day"]), "on_report": True,
                     "checked": "each report"}
    diags = [r.get("diagnostics") or {} for r in data["reports"]]
    work = (f"{sum(d.get('ministeps') or 0 for d in diags):,} ministeps / "
            f"{sum(d.get('failed_ministeps') or 0 for d in diags):,} failed / "
            f"{sum(d.get('newton_iterations') or 0 for d in diags):,} Newton")
    config_path = Path(str(path) + ".config.json")
    cap = None
    if config_path.exists():
        cap = json.loads(config_path.read_text()).get("max_timestep_days")
    else:
        manifest = Path(path).with_name("manifest.json")
        if manifest.exists():
            cap = json.loads(manifest.read_text()).get("configuration", {}).get("max_timestep_days")
    cap = cap if isinstance(cap, (int, float)) else None
    failed = data.get("failed_at")
    return ("JutulDarcy", cap, series, stop, failed, work)


def shut_in_convergence(paths):
    labels = ("ResSim interval", "ResSim 0.5 d", "Jutul interval", "Jutul 0.5 d")
    runs = dict(zip(labels, (shut_in_series(p) for p in paths)))
    # ResSim checks the policy after every accepted step and JutulDarcy only at its reports, so
    # their stop days are samples on different rules. The rule both share is the report: the
    # report a stop is on, or the one ending the interval it falls in. That says which interval
    # each simulator fires in, not when inside it, and report samples alone cannot rule out an
    # earlier crossing between reports.
    print("| Run | Max dt (d) | Policy checked | Stop day | Firing report (its interval, d) "
          "| Stop reason | Water cut at stop | Work | Failed |")
    print("|---|---|---|---|---|---|---|---|---|")
    for label, (_, cap, _, stop, failed, work) in runs.items():
        stop_cells = (f"{stop['checked']} | {stop['day']:.4f} | {stop['report']} "
                      f"({(stop['report'] - 1) * SHUT_IN_INTERVAL:.4f}, "
                      f"{stop['report'] * SHUT_IN_INTERVAL:.4f}] | {stop['reason']} "
                      f"| {stop['water_cut']:.6f}"
                      if stop else "— | — | — | never | —")
        print(f"| {label} | {'interval' if cap is None else f'{cap:g}'} | {stop_cells} | {work} "
              f"| {'no' if not failed else failed} |")
    quantities = (
        ("producer oil (rel.)", "producer_oil_m3_day", True),
        ("GOR (rel.)", "producer_gor_m3_m3", "gor"),
        ("mean p (bar)", "mean_p_bar", False),
        ("PV-weighted p (bar)", "pv_mean_p_bar", False),
        ("water cut (abs.)", "producer_watercut", False),
    )
    pairs = ((1, 0), (3, 2), (0, 2), (1, 3))
    print("\nWorst difference over the pair's shared reports through its earlier stop "
          "(day of the worst report):\n")
    print("| Pair | Through day | " + " | ".join(q[0] for q in quantities)
          + " | Firing report difference |")
    print("|---|---|" + "---|" * (len(quantities) + 1))
    for a, b in pairs:
        A, B = runs[labels[a]], runs[labels[b]]
        if not (A[3] and B[3]):
            print(f"| {labels[a]} vs {labels[b]} | — | " + " | ".join("—" for _ in quantities)
                  + " | a run never stopped |")
            continue
        # Every report through the earlier stop, by report number: a stop between reports ends at
        # the report before it, and stop times a few 1e-9 d apart on one report are that report.
        last = min(stop["report"] - (0 if stop["on_report"] else 1) for stop in (A[3], B[3]))
        stop_difference = f" | {A[3]['report'] - B[3]['report']:+d} |"
        if last == 0:
            # A stop inside the first interval: the stops are the whole comparison.
            print(f"| {labels[a]} vs {labels[b]} | — | " + " | ".join("—" for _ in quantities)
                  + stop_difference)
            continue
        shared = list(range(1, last + 1))
        if any(k not in A[2] or k not in B[2] for k in shared):
            sys.exit(f"{labels[a]} / {labels[b]}: reports 1-{last} are not all shared")
        cells = []
        for _, key, relative in quantities:
            # A GOR stored as null is recovered from the rates (unbounded with gas and no oil);
            # any other missing value leaves the column unscored.
            get = report_gor if relative == "gor" else (lambda r, key=key: r.get(key))
            values = [(get(A[2][k]), get(B[2][k]), k) for k in shared]
            if relative != "gor" and any(x is None or y is None for x, y, _ in values):
                cells.append("—")
                continue
            worst, at = max((difference(x, y, relative), k) for x, y, k in values)
            day = A[2][at]["day"]
            cells.append(f"{100 * worst:.2f}% ({day:.1f})" if relative else f"{worst:.3g} ({day:.1f})")
        print(f"| {labels[a]} vs {labels[b]} | {A[2][shared[-1]]['day']:.4f} | " + " | ".join(cells)
              + stop_difference)


def shut_in_peaks(paths):
    print("| Run | Max dt (d) | Peak water cut | Day | First firing step | Reached day | Work | Failed |")
    print("|---|---|---|---|---|---|---|---|")
    peaks = []
    for path in paths:
        data = shut_in_replay(path)
        cap = data["settings"].get("max_dt_days")
        peak = data.get("peak_watercut")
        stop = data.get("stopped")
        totals = data["totals"]
        peaks.append(peak["watercut"] if peak else None)
        cells = [
            "interval" if cap is None else f"{cap:g}",
            "—" if not peak else f"{peak['watercut']:.6f}",
            "—" if not peak else f"{peak['day']:.4f}",
            "none" if not stop else f"{stop['day']:.4f} ({stop['reason']})",
            f"{data['reached_day']:.4f}",
            f"{totals['accepted_steps']:,} steps / {totals['failed_attempts']:,} failed, "
            f"{totals['wall_s']:,.0f} s",
            "no" if not data.get("failed") else f"{data['failed']['day']:.4f}",
        ]
        print("| ResSim | " + " | ".join(cells) + " |")
    # Between successive runs that have a peak; a failed run is skipped, not counted as zero.
    present = [p for p in peaks if p is not None]
    changes = [f"{b - a:+.4f}" for a, b in zip(present, present[1:])]
    if changes:
        print(f"\nPeak change between successive runs with a peak: {', '.join(changes)}; "
              f"limit 5/6 = {5 / 6:.6f}")


def format_stop(stop):
    """A replay's `stopped` record in one cell; a wall-budget stop has no `failure` field."""
    if not stop:
        return "no"
    text = f"month {stop.get('month', '?')}"
    if isinstance(stop.get("day"), (int, float)):
        text += f", day {stop['day']:.3f}"
    text += f": {stop.get('reason', 'stopped')}"
    failure = stop.get("failure")
    if failure:
        if "scaled residual " in failure:
            text += f", {failure.split('scaled residual ')[-1].rstrip(')}\" ')}"
        else:
            text += f", {failure}"
    return text


def comparison_horizon(runs, labels, last=None):
    """Report months every ResSim run completed, as (first, last); None when there are none."""
    completed = [set(runs[k]) for k in labels]
    if not all(completed):
        return None
    first = max(min(c) for c in completed)
    end = min(max(c) for c in completed)
    if last is not None:
        end = min(end, last)
    if first > end or any(m not in c for c in completed for m in range(first, end + 1)):
        return None
    return first, end


def timestep_convergence(paths, last=None):
    labels = ("ResSim report", "ResSim 5 d", "ResSim 0.5 d",
              "Jutul report", "Jutul 5 d", "Jutul 0.5 d")
    runs, replays = {}, {}
    for label, path in zip(labels[:3], paths[:3]):
        runs[label], replays[label] = replay_reports(path)
    for label, path in zip(labels[3:], paths[3:6]):
        runs[label] = reference_reports(path)[0]
    horizon = comparison_horizon(runs, labels[:3], last)

    print("| ResSim run | Max dt (d) | Months completed | Accepted steps / failed attempts "
          "| Newton (accepted) | Wall (s) | Max \\|signed balance\\| | Stopped |")
    print("|---|---|---|---|---|---|---|---|")
    for label in labels[:3]:
        d = replays[label]
        ms, st = d["months"], d["settings"]
        balance = max((abs(v) for m in ms for v in m["balance_rel"]), default=None)
        cap = st["max_dt_days"]
        span = f"{ms[0]['month']}–{ms[-1]['month']}" if ms else "none"
        print(f"| {label} | {'report' if cap is None else f'{cap:g}'} | {span} "
              f"| {sum(m['accepted_steps'] for m in ms):,} / {sum(m['failed_attempts'] for m in ms):,} "
              f"| {sum(m['accepted_newton'] for m in ms):,} | {sum(m['wall_s'] for m in ms):,.0f} "
              f"| {'—' if balance is None else f'{balance:.1e}'} | {format_stop(d['stopped'])} |")

    if horizon is None:
        print("\nNo comparison: the ResSim runs share no contiguous range of completed reports "
              "(see Stopped). Inconclusive, not a difference.")
        return
    first, last = horizon

    quantities = (
        ("mean p (bar)", lambda r: r["mean_p_bar"], False),
        ("cell-33 p (bar)", lambda r: r["cell33_p_bar"], False),
        ("producer oil (rel.)", lambda r: r["producer_oil_m3_day"], True),
        ("GOR (rel.)", report_gor, "gor"),
        ("water cut (abs.)", lambda r: r["producer_watercut"] or 0.0, False),
        ("cell-33 Sg (abs.)", lambda r: r["cell33_sg"], False),
    )
    pairs = ((0, 2), (1, 2), (3, 5), (4, 5), (0, 3), (1, 4), (2, 5))
    print(f"\nWorst difference over months {first}–{last} (month):\n")
    print("| Pair | " + " | ".join(q[0] for q in quantities) + " | Σ oil |")
    print("|---|" + "---|" * (len(quantities) + 1))
    for a, b in pairs:
        A, B = runs[labels[a]], runs[labels[b]]
        months = [m for m in range(first, last + 1) if m in A and m in B]
        if len(months) != last - first + 1:
            sys.exit(f"{labels[a]} / {labels[b]}: months {first}–{last} not all present")
        cells = []
        for _, get, relative in quantities:
            worst, at = max((difference(get(A[m]), get(B[m]), relative), m) for m in months)
            cells.append(f"{100 * worst:.1f}% ({at})" if relative else f"{worst:.3g} ({at})")
        oil = rel(sum(A[m]["producer_oil_m3_day"] for m in months),
                  sum(B[m]["producer_oil_m3_day"] for m in months))
        print(f"| {labels[a]} vs {labels[b]} | " + " | ".join(cells) + f" | {100 * oil:.2f}% |")

    switch = {}
    for label in labels:
        r = runs[label]
        bhp = (lambda x: x["bhp_controlled"]) if label.startswith("ResSim") else \
            (lambda x: x["producer_control"] != "orat")
        switch[label] = next((m for m in sorted(r) if bhp(r[m])), None)
    print("\nProducer rate-to-BHP switch month: "
          + ", ".join(f"{k} {v}" for k, v in switch.items()))
    base = runs[labels[2]][last]["cumulative"]
    for label in labels[:2]:
        c = runs[label][last]["cumulative"]
        print(f"{label} vs {labels[2]}, cumulative surface production at month {last}: "
              f"oil {100 * rel(c['liquid_m3'], base['liquid_m3']):.3f}%, "
              f"gas {100 * rel(c['vapour_m3'], base['vapour_m3']):.3f}%")
    print("\nCell-33 Sg by month, " + " / ".join(labels) + ":\n")
    print("| Month | " + " | ".join(labels) + " |\n|---:|" + "---:|" * len(labels))
    for m in range(max(1, last - 6), last + 7):
        print(f"| {m} | " + " | ".join(f"{runs[k][m]['cell33_sg']:.4f}" if m in runs[k] else "—"
                                       for k in labels) + " |")


if __name__ == "__main__":
    if sys.argv[1] == "--validate-run":
        validate_run(*sys.argv[2:6])
    elif sys.argv[1] == "--references":
        references(sys.argv[2:])
    elif sys.argv[1] == "--timestep-convergence":
        timestep_convergence(sys.argv[2:8], int(sys.argv[8]) if len(sys.argv) > 8 else None)
    elif sys.argv[1] == "--ministeps":
        ministeps(sys.argv[2])
    elif sys.argv[1] == "--write-comp-record":
        write_comp_record(*sys.argv[2:4])
    elif sys.argv[1] == "--write-shut-in-record":
        write_shut_in_record(*sys.argv[2:4])
    elif sys.argv[1] == "--shut-in-convergence":
        shut_in_convergence(sys.argv[2:6])
    elif sys.argv[1] == "--shut-in-peaks":
        shut_in_peaks(sys.argv[2:])
    else:
        main(*sys.argv[1:3])
