#!/usr/bin/env python3
"""#216: judge the control-switch ladder against the oracle and write the evidence tables.

Reads `records/worker.json` (production worker, `run_worker.mjs`) and `records/native.json` (the
same runs through ressim-py, `run_native.py`; native solver work comes from there). The oracle
(`oracle.py`) is integrated at every time the engine accepted, so substep-level diagnostics are
made at the engine's own times.

The bands are #216's proposed bands (BANDS). The issue left three things open; they are settled
here, in code, so the result cannot choose them:

* "Achieved rate" is the interval-average surface oil rate over each report interval (cumulative
  difference over the interval). The instantaneous end-of-step rate is reported as a diagnostic
  only: after a switch the cell relaxes to the limit with a time constant of about 1.2e-3 d, and a
  backward-Euler step of length dt reports the rate at its end, which differs from the exact
  instantaneous rate by order one once dt >> 1.2e-3 d. That is the method's documented
  first-order error, not a rate defect (the C12 forensics retracted a "1.29x connection-rate
  defect" for exactly this reason).
* While the engine reports rate control, its reservoir liquid rate must equal the target to
  TARGET_REL: that is what "achieved rate" means on rate control. TARGET_REL is 1e-6, a thousand
  times tighter than the issue's 0.1 % rate band; a first draft used 1e-9, which is below the
  tolerance FIM's Newton meets the well equation to (5e-9 and 3e-8 were observed), so it judged
  the nonlinear tolerance rather than the control.
* An interval whose oracle production is essentially zero (after the switch) is judged through
  the cumulative band, not as a relative rate: a first draft required such rates to stay below
  1e-6 of the target, which judged the backward-Euler tail described above.
* Refinement: with an exact oracle the error itself is observable, so each report value's error
  must contract (finest <= CONTRACTION_LIMIT x previous) or already be below a floor. The
  successive-difference ratio of grid_refinement_referee.py is kept beside it for comparison. The
  cumulative floor is the closure band in absolute terms (closure_rel x initial oil in place): an
  error the conservation band allows is a solver-tolerance error and need not refine with dt.

    python3 tools/blackoil_control_switch/judge.py [--markdown out.md]
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

from oracle import Cell, integrate

HERE = Path(__file__).resolve().parent

BANDS = {
    "closure_rel": 1e-6,           # |N_reported - (N_0 - cumulative)| / N_0, oil and water
    "bhp_after_switch_bar": 1e-6,  # flowing BHP against the limit once the oracle is on BHP
    "rate_rel": 1e-3,              # interval-average surface oil rate, finest level
    "cum_rel": 1e-3,               # cumulative surface oil at report times, finest level
}
TARGET_REL = 1e-6          # reservoir liquid rate against the target while on rate control
RATE_FLOOR = 1e-6          # fraction of the target below which an interval rate is judged by cum
CONTRACTION_LIMIT = 0.8    # grid_refinement_referee.py's rule
P_ERROR_FLOOR_BAR = 1e-4  # pressure errors below this are not required to refine
ORACLE_H = 1e-4            # oracle RK4 step, days


def engine_series(states):
    """Per accepted substep: time, dt, surface rates, cumulatives, pressure, control."""
    out, t_prev, cum_o, cum_w = [], 0.0, 0.0, 0.0
    for s in states:
        for h in s["rateHistoryDelta"]:
            dt = h["time"] - t_prev
            q_o = h["total_production_oil"]
            q_w = h["total_production_liquid"] - q_o
            cum_o += q_o * dt
            cum_w += q_w * dt
            out.append({
                "t": h["time"], "dt": dt, "q_o": q_o, "q_res": h["total_production_liquid_reservoir"],
                "cum_o": cum_o, "cum_w": cum_w, "p": h["avg_reservoir_pressure"],
                "sw": h["avg_water_saturation"], "bhp_limited": h["producer_bhp_limited_fraction"] > 0,
                "mb_oil": h.get("material_balance_error_oil_m3", 0.0),
            })
            t_prev = h["time"]
    return out


def judge_level(cell: Cell, run: dict, native: dict, q: float) -> dict:
    stepped = [s for s in run["states"] if s["stepIndex"] >= 0]
    series = engine_series(stepped)
    achieved = stepped[-1]["time"] if stepped else 0.0
    times = [e["t"] for e in series]
    oracle = integrate(cell, q, times, ORACLE_H) if times else {"points": [], "switch_time": None}
    n0 = cell.initial_inventory()
    t_s = oracle["switch_time"]

    closure, target_err, inst_rate_on_rate, worst_p = 0.0, 0.0, 0.0, 0.0
    for e, o in zip(series, oracle["points"]):
        n_o = (1.0 - e["sw"]) * cell.pv(e["p"]) / cell.b_o(e["p"])
        n_w = e["sw"] * cell.pv(e["p"]) / cell.b_w(e["p"])
        closure = max(closure, abs(n_o - (n0[0] - e["cum_o"])) / n0[0], abs(n_w - (n0[1] - e["cum_w"])) / n0[1])
        worst_p = max(worst_p, abs(e["p"] - o["p"]))
        if q > 0 and not e["bhp_limited"]:
            target_err = max(target_err, abs(e["q_res"] - q) / q)
            inst_rate_on_rate = max(inst_rate_on_rate, abs(e["q_o"] - o["q_o_sc"]) / o["q_o_sc"])

    switch = None
    for k, e in enumerate(series):
        if e["bhp_limited"]:
            switch = {"t": e["t"], "step_start": series[k - 1]["t"] if k else 0.0}
            if t_s is not None:
                switch["within_step"] = switch["step_start"] - 1e-12 <= t_s <= switch["t"] + 1e-12
            break

    # Report-time values: what a user reads. Interval averages are cumulative differences.
    by_time = {round(e["t"], 12): (e, o) for e, o in zip(series, oracle["points"])}
    reports, prev = {}, (0.0, 0.0, 0.0)
    for s in stepped:
        pair = by_time.get(round(s["time"], 12))
        if not pair:
            continue
        e, o = pair
        dt = s["time"] - prev[0]
        avg_e = (e["cum_o"] - prev[1]) / dt if dt > 0 else 0.0
        avg_o = (o["cum_o_sc"] - prev[2]) / dt if dt > 0 else 0.0
        reports[f"{s['time']:g}"] = {
            "t": s["time"], "p": e["p"], "p_oracle": o["p"],
            "cum_o": e["cum_o"], "cum_o_oracle": o["cum_o_sc"],
            "avg_rate": avg_e, "avg_rate_oracle": avg_o,
            "bhp": s["producerFlowingBhp"],
        }
        prev = (s["time"], e["cum_o"], o["cum_o_sc"])

    work = [w["fimWork"] for w in native["states"] if w.get("fimWork")]
    return {
        "id": run["id"], "achieved": achieved, "requested": run["requestedDays"],
        "reached": achieved >= run["requestedDays"] - 1e-9,
        "warnings": sorted({s["solverWarning"] for s in stepped if s["solverWarning"]}),
        "substeps": len(series), "oracle_switch": t_s, "switch": switch,
        "closure": closure, "target_err": target_err, "inst_rate_on_rate": inst_rate_on_rate,
        "worst_substep_p": worst_p, "reports": reports,
        "fim": {"newton": sum(w["newton_iterations"] for w in work), "retries": sum(w["retries"] for w in work)}
        if work else None,
        "wall_ms": {"worker": run["wallMs"], "native": native["wallMs"]},
    }


def report_errors(level: dict, q: float, bhp_min: float) -> dict:
    """Worst report-time errors of one level against the oracle."""
    out = {"cum_rel": 0.0, "rate_rel": 0.0, "bhp": 0.0, "p": 0.0}
    for r in level["reports"].values():
        out["p"] = max(out["p"], abs(r["p"] - r["p_oracle"]))
        if r["cum_o_oracle"] > 0:
            out["cum_rel"] = max(out["cum_rel"], abs(r["cum_o"] - r["cum_o_oracle"]) / r["cum_o_oracle"])
        floor = RATE_FLOOR * max(q, 1e-12)
        if r["avg_rate_oracle"] > floor:
            out["rate_rel"] = max(out["rate_rel"], abs(r["avg_rate"] - r["avg_rate_oracle"]) / r["avg_rate_oracle"])
        if level["oracle_switch"] is not None and r["t"] > level["oracle_switch"] and r["bhp"] is not None:
            out["bhp"] = max(out["bhp"], abs(r["bhp"] - bhp_min))
    return out


def refinement(levels: list[dict], cum_floor_sm3: float) -> list[dict]:
    """Error contraction of p and cumulative oil at report times common to the last three levels."""
    a, b, c = levels[-3:]
    rows = []
    for key in c["reports"]:
        if key not in a["reports"] or key not in b["reports"]:
            continue
        for name, oracle_name, rel in (("p", "p_oracle", False), ("cum_o", "cum_o_oracle", True)):
            vals = [lv["reports"][key][name] for lv in (a, b, c)]
            exact = c["reports"][key][oracle_name]
            scale = abs(exact) if rel and exact != 0 else 1.0
            errs = [abs(v - exact) / scale for v in vals]
            d1, d2 = abs(vals[1] - vals[0]), abs(vals[2] - vals[1])
            floor = cum_floor_sm3 / scale if rel else P_ERROR_FLOOR_BAR
            ok = errs[2] <= floor or errs[2] <= CONTRACTION_LIMIT * errs[1]
            rows.append({"t": key, "quantity": name, "errors": errs, "ok": ok,
                         "referee_ratio": (d2 / d1) if d1 > 0 else None})
    return rows


def verdict(q: float, levels: list[dict], cum_floor_sm3: float, bhp_min: float) -> tuple[str, list[str], dict]:
    finest = levels[-1]
    errs = report_errors(finest, q, bhp_min)
    ref = refinement(levels, cum_floor_sm3)
    if not all(lv["reached"] for lv in levels):
        short = [f"{lv['id'].rsplit('-', 1)[1]} stopped at {lv['achieved']:.12g} d" for lv in levels if not lv["reached"]]
        return "contradicted", ["never reaches 2 d: " + ", ".join(short)], {"errors": errs, "refinement": ref}
    reasons = []
    if finest["closure"] > BANDS["closure_rel"]:
        reasons.append(f"closure {finest['closure']:.2e} > {BANDS['closure_rel']:g}")
    if finest["target_err"] > TARGET_REL:
        reasons.append(f"rate-control liquid rate {finest['target_err']:.2e} off target")
    if finest["oracle_switch"] is not None and q > 0:
        sw = finest["switch"]
        if sw is None:
            reasons.append("never reported BHP-limited")
        elif not sw.get("within_step", False):
            reasons.append("switch outside the accepted step that holds the oracle's")
        if errs["bhp"] > BANDS["bhp_after_switch_bar"]:
            reasons.append(f"BHP {errs['bhp']:.2e} bar off the limit after the switch")
    if errs["rate_rel"] > BANDS["rate_rel"]:
        reasons.append(f"interval-average oil rate {errs['rate_rel']:.2e} rel")
    if errs["cum_rel"] > BANDS["cum_rel"]:
        reasons.append(f"cumulative oil {errs['cum_rel']:.2e} rel at a report")
    bad = [r for r in ref if not r["ok"]]
    if bad:
        reasons.append("refinement does not contract: " + ", ".join(f"{r['quantity']}@{r['t']}" for r in bad[:4]))
    return ("contradicted" if reasons else "supported"), reasons, {"errors": errs, "refinement": ref}


def first_report_cum_errors(levels: list[dict]) -> str:
    """The first report's cumulative-oil error at each level: how the transient refines."""
    parts = []
    for lv in levels:
        if not lv["reports"]:
            parts.append("—")
            continue
        r = next(iter(lv["reports"].values()))
        e = abs(r["cum_o"] - r["cum_o_oracle"]) / r["cum_o_oracle"] if r["cum_o_oracle"] else 0.0
        parts.append(f"{e:.1e}")
    return " → ".join(parts)


def sensitivity(ladder: dict, results: dict) -> str:
    """Is each neighbouring pair of targets told apart? Switch time and pressure at 0.5 d."""
    lines = ["| Solver | Pair | Oracle Δ switch (d) | Engine Δ switch at L4 (d) | Widest switch step (d) | "
             "Switch resolved | Oracle Δp at 0.5 d (bar) | Engine Δp at 0.5 d (bar) | Largest \\|p error\\| at 0.5 d (bar) | Δp resolved |",
             "|---|---|---|---|---|---|---|---|---|---|"]
    keys = [t["key"] for t in ladder["targets"] if t["q"] > 0]
    for solver in ladder["solvers"]:
        for a, b in zip(keys, keys[1:]):
            la, lb = results[f"{a}-{solver}"]["levels"][-1], results[f"{b}-{solver}"]["levels"][-1]
            ta, tb = la["oracle_switch"], lb["oracle_switch"]
            sa, sb = la["switch"], lb["switch"]
            if ta is not None and tb is not None and sa and sb and la["reached"] and lb["reached"]:
                width = max(sa["t"] - sa["step_start"], sb["t"] - sb["step_start"])
                d_o, d_e = tb - ta, sb["t"] - sa["t"]
                sw = (f"{d_o:+.4g} | {d_e:+.4g} | {width:.4g} | "
                      f"{'yes' if abs(d_o) > 2 * width else 'no'}")
            else:
                sw = "— | — | — | n/a"
            ra, rb = la["reports"].get("0.5"), lb["reports"].get("0.5")
            if ra and rb:
                err = max(abs(ra["p"] - ra["p_oracle"]), abs(rb["p"] - rb["p_oracle"]))
                d_o, d_e = rb["p_oracle"] - ra["p_oracle"], rb["p"] - ra["p"]
                dp = f"{d_o:+.4g} | {d_e:+.4g} | {err:.1e} | {'yes' if abs(d_o) > 2 * err else 'no'}"
            else:
                dp = "— | — | — | n/a (a run stopped before 0.5 d)"
            lines.append(f"| {solver.upper()} | {a} → {b} | {sw} | {dp} |")
    return "\n".join(lines)


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--markdown", type=Path)
    ap.add_argument("--json", type=Path, default=HERE / "records" / "verdicts.json")
    args = ap.parse_args()
    ladder = json.loads((HERE / "ladder.json").read_text())
    worker = {r["id"]: r for r in json.loads((HERE / "records" / "worker.json").read_text())["runs"]}
    native = {r["id"]: r for r in json.loads((HERE / "records" / "native.json").read_text())["runs"]}
    cell = Cell.from_state(ladder["base"])

    rows, results = [], {}
    for target in ladder["targets"]:
        q = float(target["q"])
        # Over the requested horizon, not only to the last accepted time: a stalled run's own
        # times end before the switch it stalled at.
        horizon = max(lv["steps"] * lv["deltaTDays"] for lv in ladder["levels"])
        target_switch = integrate(cell, q, [horizon], ORACLE_H)["switch_time"]
        for solver in ladder["solvers"]:
            ids = [f"{target['key']}-{solver}-{lv['key']}" for lv in ladder["levels"]]
            levels = [judge_level(cell, worker[i], native[i], q) for i in ids]
            v, reasons, detail = verdict(q, levels, BANDS["closure_rel"] * cell.initial_inventory()[0], cell.bhp_min)
            results[f"{target['key']}-{solver}"] = {"target": target, "verdict": v, "reasons": reasons,
                                                    "detail": detail, "levels": levels}
            f = levels[-1]
            sw = f["switch"]
            ts = target_switch
            e = detail["errors"]
            work = f"{f['substeps']} substeps" + (f", {f['fim']['newton']} Newton, {f['fim']['retries']} retries" if f["fim"] else "")
            reached = " / ".join(f"{lv['achieved']:.6g}" for lv in levels)
            rows.append(
                f"| {target['key']} ({q:g}) | {solver.upper()} | {reached} | "
                f"{('%.6g' % ts) if ts is not None else '—'} | "
                f"{('%.6g (step from %.6g)' % (sw['t'], sw['step_start'])) if sw else '—'} | "
                f"{f['closure']:.1e} | "
                f"{e['cum_rel']:.1e} / {e['rate_rel']:.1e} | {first_report_cum_errors(levels)} | "
                f"{e['bhp']:.0e} | {work} | **{v}**{(': ' + '; '.join(reasons)) if reasons else ''} |"
            )
    header = (
        "| Target (m³/day) | Solver | Reached (d), L0 / L1 / L2 / L3 / L4 | Oracle switch (d) | Engine switch at L4 (d) | "
        "Closure at L4 (rel) | Report cum oil / interval rate error at L4 (rel) | First-report cum error, L0 → L4 | "
        "BHP − limit after switch at L4 (bar) | Solver work at L4 | Verdict |\n"
        "|---|---|---|---|---|---|---|---|---|---|---|"
    )
    table = header + "\n" + "\n".join(rows) + "\n\n" + sensitivity(ladder, results)
    print(table)
    args.json.write_text(json.dumps(results, indent=1) + "\n")
    if args.markdown:
        args.markdown.write_text(table + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
