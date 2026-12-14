#!/usr/bin/env python3
"""#216: judge the control-switch ladder against the oracle and write the evidence tables.

Reads `records/worker.json` (production worker, `run_worker.mjs`) and `records/native.json` (the
same runs through ressim-py, `run_native.py`; native solver work comes from there). The oracle
(`oracle.py`) is integrated at every time the engine accepted, so substep-level diagnostics are
made at the engine's own times.

The bands are #216's proposed bands (BANDS), approved by the owner on 2026-12-13. The issue left three things open; they are settled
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
* Refinement is #216's rule: grid_refinement_referee.py's `richardson` on the three finest levels
  (ratio 2), which passes a monotone sequence whose finer successive difference is at most 0.8 of
  the coarser. One allowance, disclosed: a quantity whose three values all lie within ROUNDOFF_REL
  of the oracle is "at roundoff" and passes, because the referee cannot see a converged sequence
  that is not exactly constant. A first draft judged refinement on the error against the oracle
  instead (contract to <= 0.8 x or sit below the closure band); that is kept as a diagnostic
  column only, because it is not the criterion #216 specified.
* Sensitivity is #216's rule: a change between neighbouring targets is resolved when it exceeds
  twice the larger Richardson error estimate, |fine - extrapolated|, from the finest pair. Only a
  sequence the referee passes has an estimate. A non-monotone or diverging one is "not
  estimable"; a first version extrapolated diverging sequences too (review of #220).
* A verdict needs its evidence. A worker `error` or `stopped` message contradicts; a run that does
  not reach the horizon contradicts (#216). Any of the following makes the row inconclusive and
  names what is missing: no terminal message; a report missing from the requested schedule
  (one per step, at k x dt); a report without its rate history; a report without a flowing BHP.
  Control is checked both ways: every accepted step that ends before the oracle's switch must
  report rate control, and every step that starts after it must report BHP control.
* A zero target must produce nothing: every substep's surface oil, surface water and reservoir
  liquid rate within ZERO_RATE_ABS (1e-12 m3/day, the Rust regression's bound). The relative
  bands cannot see production when the oracle's is zero.
* An interval-average rate whose oracle value is below RATE_FLOOR x target (after a switch) is
  unscored: a relative error is meaningless there. Its absolute error is published instead and
  the cumulative bands cover it. The tables say "unscored"; a first version printed 0.
* The judge refuses records whose native replay differs from the production worker's, checked
  on the two files it reads (run_native.py writes native.json even when it finds a difference,
  and the FIM work counters come from it). A first version trusted run_native.py's exit status.
* The oracle's own error is measured on every run, h against h/2 at that run's accepted times,
  and must stay below ORACLE_SELF_FRACTION of the band it judges; otherwise the row is
  inconclusive. The roundoff allowance needs the same of the oracle at that report. A first
  version quoted one h/2 check at the scheduled report times only.
* The instantaneous rate is the end-of-step rate. FIM reports it. IMPES reports the rate it
  transported, split by phase at the start of the substep, which is what cumulative accounting
  needs; its end-of-step rate is reconstructed from the reported (p, Sw) and control by the
  oracle's laws. A first version compared the transported rate.
* Cumulative water is judged against the oracle with the cumulative-oil band; #216 lists it as an
  observable but its bands name oil only, so this is an extension, disclosed.

    python3 tools/blackoil_control_switch/judge.py [--markdown out.md]
"""
from __future__ import annotations

import argparse
import json
import math
from pathlib import Path

from oracle import Cell, integrate, surface_rates_at
from parity_records import check_same_copy, record_mismatches

HERE = Path(__file__).resolve().parent
CONTRACTION_LIMIT = 0.8    # tools/opm_flow/grid_refinement_referee.py


# Copied verbatim from tools/opm_flow/grid_refinement_referee.py, whose module imports numpy and
# the OPM comparison helpers; this tool stays standard-library only. `check_referee_copy` fails
# the run if the two drift apart.
def richardson(values: list[float], ratio: float) -> dict:
    """Contraction, observed order, Richardson extrapolation and the pass verdict.

    `ratio` is the constant cell-count ratio between successive levels. An exactly converged
    finest pair (`d2 == 0`) passes: its contraction and fine gap are zero even though no observed
    order can be estimated, matching `physics_depletion_grid_convergence_*`.
    """
    coarse, medium, fine = values
    d1 = medium - coarse
    d2 = fine - medium
    if d1 == 0.0 and d2 == 0.0:
        return {"d1": 0.0, "d2": 0.0, "contraction": 0.0, "order": None,
                "extrapolated": fine, "fine_gap": 0.0, "monotone": True, "passes": True}
    if d1 == 0.0:
        return {"d1": 0.0, "d2": d2, "contraction": math.inf, "order": None,
                "extrapolated": None, "fine_gap": None, "monotone": False, "passes": False}

    contraction = abs(d2 / d1)
    if d2 == 0.0:
        return {"d1": d1, "d2": 0.0, "contraction": 0.0, "order": None,
                "extrapolated": fine, "fine_gap": 0.0, "monotone": True, "passes": True}

    monotone = d1 * d2 > 0.0
    order = None
    extrapolated = None
    fine_gap = None
    if monotone:
        order = math.log(abs(d1 / d2), ratio)
        denominator = ratio**order - 1.0
        if abs(denominator) > 1e-12:
            extrapolated = fine + (fine - medium) / denominator
            fine_gap = abs(fine - extrapolated) / max(abs(extrapolated), 1e-300)
        elif order == 0.0:
            # Equal successive differences: no contraction, so this cannot pass below.
            fine_gap = None
    passes = monotone and order is not None and contraction <= CONTRACTION_LIMIT
    return {"d1": d1, "d2": d2, "contraction": contraction, "order": order,
            "extrapolated": extrapolated, "fine_gap": fine_gap, "monotone": monotone,
            "passes": passes}


def check_referee_copy() -> None:
    """Fail when this copy of `richardson` no longer matches the referee's source."""
    source = (HERE.parent / "opm_flow" / "grid_refinement_referee.py").read_text()
    here = Path(__file__).read_text()
    start = "def richardson(values: list[float], ratio: float) -> dict:"
    body = lambda text: text[text.index(start):text.index("\n\n\ndef ", text.index(start))]  # noqa: E731
    if body(source) != body(here):
        raise SystemExit("judge.py's copy of richardson() differs from grid_refinement_referee.py")

BANDS = {
    "closure_rel": 1e-6,           # |N_reported - (N_0 - cumulative)| / N_0, oil and water
    "bhp_after_switch_bar": 1e-6,  # flowing BHP against the limit once the oracle is on BHP
    "rate_rel": 1e-3,              # interval-average surface oil rate, finest level
    "cum_rel": 1e-3,               # cumulative surface oil and water at report times, finest level
}
TARGET_REL = 1e-6          # reservoir liquid rate against the target while on rate control
RATE_FLOOR = 1e-6          # fraction of the target below which an interval rate is unscored (relative)
ZERO_RATE_ABS = 1e-12      # m3/day: a zero target's rates, the Rust regression's bound
P_ERROR_FLOOR_BAR = 1e-4   # diagnostic only: oracle-error contraction floor for pressure
ROUNDOFF_REL = 1e-9        # all three levels within this of the oracle (of 300 bar, or of N_0): converged
ORACLE_H = 1e-4            # oracle RK4 step, days
ORACLE_SELF_FRACTION = 0.1  # the oracle's own error (h against h/2) must stay below this x each band
SWITCH_EPS = 1e-9          # days: a step this close to the oracle switch may report either control


def engine_series(states, missing: list[str]):
    """Per accepted substep: time, dt, surface rates, cumulatives, pressure, control."""
    out, t_prev, cum_o, cum_w = [], 0.0, 0.0, 0.0
    fields = ("time", "total_production_oil", "total_production_liquid",
              "total_production_liquid_reservoir", "avg_reservoir_pressure", "avg_water_saturation",
              "producer_bhp_limited_fraction")
    for s in states:
        for h in s.get("rateHistoryDelta") or []:
            absent = [f for f in fields if h.get(f) is None]
            if absent:
                missing.append(f"{', '.join(absent)} in the rate history at t={h.get('time')}")
                return out
            dt = h["time"] - t_prev
            q_o = h["total_production_oil"]
            q_w = h["total_production_liquid"] - q_o
            cum_o += q_o * dt
            cum_w += q_w * dt
            out.append({
                "t": h["time"], "t_prev": t_prev, "dt": dt, "q_o": q_o, "q_w": q_w,
                "q_res": h["total_production_liquid_reservoir"], "cum_o": cum_o, "cum_w": cum_w,
                "p": h["avg_reservoir_pressure"], "sw": h["avg_water_saturation"],
                "bhp_limited": h["producer_bhp_limited_fraction"] > 0,
                "mb_oil": h.get("material_balance_error_oil_m3", 0.0),
            })
            t_prev = h["time"]
    return out


def expected_control(t_prev: float, t: float, t_s: float | None) -> str | None:
    """The control the oracle requires over (t_prev, t]: 'rate', 'bhp', or None (holds the switch)."""
    if t_s is None or t < t_s - SWITCH_EPS:
        return "rate"
    if t_prev > t_s + SWITCH_EPS or (t_s <= SWITCH_EPS):
        return "bhp"
    return None


def terminal_status(run: dict) -> tuple[str, str | None]:
    """(summary, failure). failure is 'error' for an engine error or stop, 'missing' for no message."""
    terminal = run.get("terminal") or []
    kinds = [t["type"] for t in terminal]
    if any(k in ("error", "stopped") for k in kinds):
        bad = next(t for t in terminal if t["type"] in ("error", "stopped"))
        return f"{bad['type']}: {bad.get('message')}", "error"
    done = [t for t in terminal if t["type"] == "batchComplete"]
    if not done:
        return "no terminal message", "missing"
    t = done[-1]
    if t.get("completedSteps") is not None:
        return f"batchComplete after {t['completedSteps']} of {run['steps']} steps: {t.get('message')}", None
    return f"batchComplete ({run['steps']} steps)", None


def judge_level(cell: Cell, run: dict, native: dict, q: float, t_s_horizon: float | None) -> dict:
    stepped = [s for s in run["states"] if s["stepIndex"] >= 0]
    missing: list[str] = []
    series = engine_series(stepped, missing)
    # The instantaneous end-of-step rate. FIM reports it: its well rate is implicit in the step.
    # IMPES reports the rate it transported, split by phase at the *start* of the substep, which
    # is right for cumulative accounting but is not an end-of-step rate; for IMPES it is
    # reconstructed from the reported end state (p, Sw) and control, by the oracle's laws.
    impes = "-impes-" in run["id"]
    for e in series:
        e["q_o_end"] = (surface_rates_at(cell, e["p"], e["sw"], q, e["bhp_limited"])[0] if impes
                        else e["q_o"])
    achieved = stepped[-1]["time"] if stepped else 0.0
    times = [e["t"] for e in series]
    oracle = integrate(cell, q, times, ORACLE_H) if times else {"points": [], "switch_time": None}
    # The oracle's own error, h against h/2, at exactly this run's accepted times: the RK4 step
    # remainders depend on the times asked for, so a check at other times does not carry over.
    half = integrate(cell, q, times, ORACLE_H / 2) if times else {"points": [], "switch_time": None}
    n0 = cell.initial_inventory()
    t_s = t_s_horizon  # the switch over the requested horizon: a stalled run's times end before it
    terminal, terminal_failure = terminal_status(run)
    if terminal_failure == "missing":
        missing.append("terminal message")
    if not series:
        missing.append("rate history")
    # The worker must post one report per requested step, at k x dt. A stalled run reports the
    # same time repeatedly and is contradicted by its achieved time; it is not checked here.
    reached = achieved >= run["requestedDays"] - 1e-9
    if reached:
        by_index = {s["stepIndex"]: s for s in stepped}
        for k in range(run["steps"]):
            want_t = (k + 1) * run["deltaTDays"]
            s = by_index.get(k)
            if s is None:
                missing.append(f"report {k} (t={want_t:.6g} d)")
            elif abs(s["time"] - want_t) > 1e-9 * max(1.0, want_t):
                missing.append(f"report {k} at t={s['time']:.12g} d, expected {want_t:.6g} d")

    oracle_self = {"p_bar": 0.0, "cum_rel": 0.0, "q_o_rel_target": 0.0, "avg_rate_rel": 0.0,
                   "switch_d": abs(oracle["switch_time"] - half["switch_time"])
                   if oracle.get("switch_time") is not None and half.get("switch_time") is not None else 0.0}
    for o, o2 in zip(oracle["points"], half["points"]):
        oracle_self["p_bar"] = max(oracle_self["p_bar"], abs(o["p"] - o2["p"]))
        for k in ("cum_o_sc", "cum_w_sc"):
            if o2[k] > 0:
                oracle_self["cum_rel"] = max(oracle_self["cum_rel"], abs(o[k] - o2[k]) / o2[k])
        if q > 0:
            oracle_self["q_o_rel_target"] = max(oracle_self["q_o_rel_target"], abs(o["q_o_sc"] - o2["q_o_sc"]) / q)
    closure, target_err, inst_rate_on_rate, worst_p = 0.0, 0.0, 0.0, 0.0
    max_abs_rate = 0.0  # largest |surface oil|, |surface water| or |reservoir liquid| rate
    control_bad = []
    for e, o in zip(series, oracle["points"]):
        n_o = (1.0 - e["sw"]) * cell.pv(e["p"]) / cell.b_o(e["p"])
        n_w = e["sw"] * cell.pv(e["p"]) / cell.b_w(e["p"])
        closure = max(closure, abs(n_o - (n0[0] - e["cum_o"])) / n0[0], abs(n_w - (n0[1] - e["cum_w"])) / n0[1])
        worst_p = max(worst_p, abs(e["p"] - o["p"]))
        max_abs_rate = max(max_abs_rate, abs(e["q_o"]), abs(e["q_w"]), abs(e["q_res"]))
        want = expected_control(e["t_prev"], e["t"], t_s)
        got = "bhp" if e["bhp_limited"] else "rate"
        if want is not None and got != want:
            control_bad.append(f"{got} on ({e['t_prev']:.6g}, {e['t']:.6g}] d, oracle {want}")
        if q > 0 and not e["bhp_limited"]:
            target_err = max(target_err, abs(e["q_res"] - q) / q)
            inst_rate_on_rate = max(inst_rate_on_rate, abs(e["q_o_end"] - o["q_o_sc"]) / o["q_o_sc"])

    # Signed oil closure of each accepted step: oil booked as produced minus oil the cell lost,
    # Sm3. Positive books more than the cell lost.
    signed, prev_c = [], 0.0
    for e in series:
        n_o = (1.0 - e["sw"]) * cell.pv(e["p"]) / cell.b_o(e["p"])
        c = e["cum_o"] - (n0[0] - n_o)
        signed.append((e["t"], c - prev_c))
        prev_c = c

    switch = None
    for e in series:
        if e["bhp_limited"]:
            switch = {"t": e["t"], "step_start": e["t_prev"]}
            if t_s is not None:
                switch["within_step"] = e["t_prev"] - 1e-12 <= t_s <= e["t"] + 1e-12
            break

    # Report-time values: what a user reads. Interval averages are cumulative differences.
    by_time = {round(e["t"], 12): (e, o, o2) for e, o, o2 in zip(series, oracle["points"], half["points"])}
    reports, prev = {}, (0.0, 0.0, 0.0, 0.0)
    for s in stepped:
        pair = by_time.get(round(s["time"], 12))
        if not pair:
            missing.append(f"rate history for the report at t={s['time']:.6g} d")
            continue
        e, o, o2 = pair
        if s.get("producerFlowingBhp") is None:
            missing.append(f"flowing BHP at t={s['time']:.6g} d")
        dt = s["time"] - prev[0]
        reports[f"{s['time']:g}"] = {
            "t": s["time"], "t_prev": prev[0], "p": e["p"], "p_oracle": o["p"],
            "cum_o": e["cum_o"], "cum_o_oracle": o["cum_o_sc"],
            "cum_w": e["cum_w"], "cum_w_oracle": o["cum_w_sc"],
            "avg_rate": (e["cum_o"] - prev[1]) / dt if dt > 0 else 0.0,
            "avg_rate_oracle": (o["cum_o_sc"] - prev[2]) / dt if dt > 0 else 0.0,
            "avg_rate_oracle_h2": (o2["cum_o_sc"] - prev[3]) / dt if dt > 0 else 0.0,
            # The oracle's own error at this report, for the roundoff allowance.
            "oracle_self": {"p": abs(o["p"] - o2["p"]), "cum_o": abs(o["cum_o_sc"] - o2["cum_o_sc"]),
                            "cum_w": abs(o["cum_w_sc"] - o2["cum_w_sc"])},
            "inst_rate": e["q_o_end"], "inst_rate_oracle": o["q_o_sc"], "transported_rate": e["q_o"],
            "bhp": s.get("producerFlowingBhp"), "bhp_limited": e["bhp_limited"],
        }
        r = reports[f"{s['time']:g}"]
        if r["avg_rate_oracle_h2"] > RATE_FLOOR * max(q, 1e-12):
            oracle_self["avg_rate_rel"] = max(oracle_self["avg_rate_rel"],
                                              rel(r["avg_rate_oracle"], r["avg_rate_oracle_h2"]))
        prev = (s["time"], e["cum_o"], o["cum_o_sc"], o2["cum_o_sc"])

    work = [w["fimWork"] for w in native["states"] if w.get("fimWork")]
    return {
        "id": run["id"], "level": run["id"].rsplit("-", 1)[1], "dt_report": run["deltaTDays"],
        "achieved": achieved, "requested": run["requestedDays"],
        "reached": reached, "max_abs_rate": max_abs_rate,
        "terminal": terminal, "terminal_failure": terminal_failure, "missing": missing,
        "warnings": sorted({s["solverWarning"] for s in stepped if s["solverWarning"]}),
        "substeps": len(series), "first_step": series[0]["dt"] if series else None,
        "oracle_switch": t_s, "switch": switch, "control_bad": control_bad,
        "closure": closure, "target_err": target_err, "inst_rate_on_rate": inst_rate_on_rate,
        "worst_substep_p": worst_p, "reports": reports, "oracle_self": oracle_self,
        "closure_steps": closure_steps(signed, switch),
        "oracle_unconverged": oracle_unconverged(oracle_self),
        "fim": {"newton": sum(w["newton_iterations"] for w in work), "retries": sum(w["retries"] for w in work)}
        if work else None,
        "wall_ms": {"worker": run["wallMs"], "native": native["wallMs"]},
    }


def closure_steps(signed: list[tuple[float, float]], switch: dict | None) -> dict:
    """The switch step's signed oil closure, and the largest of every other step's, with its time."""
    at_switch = next((c for t, c in signed if switch and t == switch["t"]), None)
    others = [(t, c) for t, c in signed if not (switch and t == switch["t"])]
    worst = max(others, key=lambda tc: abs(tc[1]), default=None)
    return {"switch": at_switch, "other": worst[1] if worst else None, "other_t": worst[0] if worst else None}


def oracle_unconverged(self_err: dict) -> list[str]:
    """The bands the oracle's own error is too large to judge against (ORACLE_SELF_FRACTION x band).
    Pressure has no band; it enters only through the roundoff allowance, checked per report."""
    bad = []
    if self_err["cum_rel"] > ORACLE_SELF_FRACTION * BANDS["cum_rel"]:
        bad.append(f"oracle cumulative {self_err['cum_rel']:.2e} rel (h vs h/2)")
    if self_err["avg_rate_rel"] > ORACLE_SELF_FRACTION * BANDS["rate_rel"]:
        bad.append(f"oracle interval rate {self_err['avg_rate_rel']:.2e} rel (h vs h/2)")
    if self_err["switch_d"] > ORACLE_SELF_FRACTION * SWITCH_EPS:
        bad.append(f"oracle switch time {self_err['switch_d']:.2e} d (h vs h/2)")
    return bad


def rel(a: float, b: float) -> float:
    return abs(a - b) / abs(b) if b != 0 else abs(a - b)


def report_errors(level: dict, q: float, bhp_min: float, window=None) -> dict:
    """Worst report-time errors against the oracle; `window(report)` selects reports."""
    out = {"cum_rel": 0.0, "cum_w_rel": 0.0, "rate_rel": 0.0, "inst_rate": 0.0, "bhp": 0.0, "p": 0.0,
           "rate_scored": 0, "rate_unscored": 0, "rate_unscored_abs": 0.0}
    for r in level["reports"].values():
        if window is not None and not window(r):
            continue
        out["p"] = max(out["p"], abs(r["p"] - r["p_oracle"]))
        if r["cum_o_oracle"] > 0:
            out["cum_rel"] = max(out["cum_rel"], rel(r["cum_o"], r["cum_o_oracle"]))
        if r["cum_w_oracle"] > 0:
            out["cum_w_rel"] = max(out["cum_w_rel"], rel(r["cum_w"], r["cum_w_oracle"]))
        if r["avg_rate_oracle"] > RATE_FLOOR * max(q, 1e-12):
            out["rate_scored"] += 1
            out["rate_rel"] = max(out["rate_rel"], rel(r["avg_rate"], r["avg_rate_oracle"]))
        else:
            # The oracle's interval rate is ~0 (after a switch, or a zero target): a relative
            # error is meaningless, so the comparison is unscored and its absolute error published.
            out["rate_unscored"] += 1
            out["rate_unscored_abs"] = max(out["rate_unscored_abs"], abs(r["avg_rate"] - r["avg_rate_oracle"]))
        # Instantaneous end-of-step rate: relative to the target (the exact rate decays to zero
        # after a switch, so a relative error there is meaningless); absolute for a zero target.
        out["inst_rate"] = max(out["inst_rate"], abs(r["inst_rate"] - r["inst_rate_oracle"]) / (q if q > 0 else 1.0))
        if level["oracle_switch"] is not None and r["t"] > level["oracle_switch"] and r["bhp"] is not None:
            out["bhp"] = max(out["bhp"], abs(r["bhp"] - bhp_min))
    return out


def level_band_failures(level: dict, q: float, bhp_min: float) -> list[str]:
    """Which of the bands fail at this level (refinement is a property of the series, not here)."""
    e = report_errors(level, q, bhp_min)
    bad = []
    if not level["reached"]:
        bad.append("horizon")
    if level["missing"]:
        bad.append("evidence")
    if level["oracle_unconverged"]:
        bad.append("oracle")
    if q == 0 and level["max_abs_rate"] > ZERO_RATE_ABS:
        bad.append("zero rate")
    if level["closure"] > BANDS["closure_rel"]:
        bad.append("closure")
    if level["control_bad"] or (level["switch"] and not level["switch"].get("within_step", True)):
        bad.append("control")
    if level["target_err"] > TARGET_REL:
        bad.append("target")
    if e["bhp"] > BANDS["bhp_after_switch_bar"]:
        bad.append("bhp")
    if e["rate_rel"] > BANDS["rate_rel"]:
        bad.append("rate")
    if e["cum_rel"] > BANDS["cum_rel"]:
        bad.append("cum oil")
    if e["cum_w_rel"] > BANDS["cum_rel"]:
        bad.append("cum water")
    return bad


QUANTITIES = (("p", "p_oracle", "p"), ("cum_o", "cum_o_oracle", "cum oil"), ("cum_w", "cum_w_oracle", "cum water"))


def refinement(levels: list[dict], scales: dict) -> list[dict]:
    """#216's referee rule on the three finest levels, at every report time they share."""
    a, b, c = levels[-3:]
    rows = []
    for key in c["reports"]:
        if key not in a["reports"] or key not in b["reports"]:
            continue
        for name, oracle_name, label in QUANTITIES:
            vals = [lv["reports"][key][name] for lv in (a, b, c)]
            exact = c["reports"][key][oracle_name]
            res = richardson(vals, 2.0)
            errs = [abs(v - exact) for v in vals]
            # Only when the oracle itself is ten times tighter than the allowance at this report.
            oracle_err = max(lv["reports"][key]["oracle_self"][name] for lv in (a, b, c))
            at_roundoff = (max(errs) <= ROUNDOFF_REL * scales[name]
                           and oracle_err <= ORACLE_SELF_FRACTION * ROUNDOFF_REL * scales[name])
            floor = P_ERROR_FLOOR_BAR if name == "p" else BANDS["closure_rel"] * scales[name]
            rows.append({
                "t": key, "quantity": label, "values": vals, "errors": errs,
                "contraction": res["contraction"], "monotone": res["monotone"],
                "order": res["order"], "referee_passes": res["passes"], "at_roundoff": at_roundoff,
                "ok": res["passes"] or at_roundoff,
                # The first draft's rule, kept as a diagnostic: error against the oracle contracts.
                "oracle_error_ok": errs[2] <= floor or errs[2] <= CONTRACTION_LIMIT * errs[1],
            })
    return rows


def verdict(q: float, levels: list[dict], scales: dict, bhp_min: float) -> tuple[str, list[str], dict]:
    finest = levels[-1]
    errs = report_errors(finest, q, bhp_min)
    ref = refinement(levels, scales)
    detail = {"errors": errs, "refinement": ref}
    failed = [lv for lv in levels if lv["terminal_failure"] == "error"]
    if failed:
        return "contradicted", [f"{lv['level']}: {lv['terminal']}" for lv in failed], detail
    if not all(lv["reached"] for lv in levels):
        short = [f"{lv['level']} stopped at {lv['achieved']:.12g} d" for lv in levels if not lv["reached"]]
        return "contradicted", ["never reaches 2 d: " + ", ".join(short)], detail
    missing = [f"{lv['level']}: {m}" for lv in levels for m in lv["missing"]]
    if missing:
        return "inconclusive", ["missing " + "; ".join(missing[:4])], detail
    unconverged = [f"{lv['level']}: {m}" for lv in levels for m in lv["oracle_unconverged"]]
    if unconverged:
        return "inconclusive", unconverged[:4], detail
    reasons = []
    if q == 0:
        producing = [lv for lv in levels if lv["max_abs_rate"] > ZERO_RATE_ABS]
        if producing:
            worst = max(producing, key=lambda lv: lv["max_abs_rate"])
            reasons.append(f"zero target produces {worst['max_abs_rate']:.2e} m³/day at {worst['level']} "
                           f"(> {ZERO_RATE_ABS:g})")
    if finest["closure"] > BANDS["closure_rel"]:
        reasons.append(f"closure {finest['closure']:.2e} > {BANDS['closure_rel']:g}")
    if finest["target_err"] > TARGET_REL:
        reasons.append(f"rate-control liquid rate {finest['target_err']:.2e} off target")
    if finest["control_bad"]:
        reasons.append("control against the oracle: " + "; ".join(finest["control_bad"][:2]))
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
    if errs["cum_w_rel"] > BANDS["cum_rel"]:
        reasons.append(f"cumulative water {errs['cum_w_rel']:.2e} rel at a report")
    bad = [r for r in ref if not r["ok"]]
    if bad:
        reasons.append(f"refinement fails the referee at {len(bad)} of {len(ref)} report values, e.g. "
                       + ", ".join(f"{r['quantity']}@{r['t']} ({fmt_ratio(r)})" for r in bad[:3]))
    return ("contradicted" if reasons else "supported"), reasons, detail


def fmt_ratio(r: dict) -> str:
    c = r["contraction"]
    ratio = "∞" if c == math.inf else f"{c:.2f}"
    return ratio + ("" if r["monotone"] else ", not monotone")


def refinement_summary(ref: list[dict]) -> str:
    if not ref:
        return "—"
    judged = [r for r in ref if not r["at_roundoff"]]
    fails = [r for r in ref if not r["ok"]]
    worst = max((r for r in judged), key=lambda r: r["contraction"] if r["monotone"] else math.inf, default=None)
    worst_s = f"worst {worst['quantity']}@{worst['t']} {fmt_ratio(worst)}" if worst else "all at roundoff"
    diag = sum(1 for r in ref if not r["oracle_error_ok"])
    return f"{len(ref) - len(fails)}/{len(ref)} pass; {worst_s}; oracle-error rule fails {diag}"


def first_report_cum_errors(levels: list[dict]) -> str:
    """The first report's cumulative-oil error at each level: how the transient refines."""
    parts = []
    for lv in levels:
        r = next(iter(lv["reports"].values()), None)
        parts.append(f"{rel(r['cum_o'], r['cum_o_oracle']):.1e}" if r and r["cum_o_oracle"] else "—")
    return " → ".join(parts)


def richardson_error(levels: list[dict], value) -> float | None:
    """|fine - extrapolated| over the three finest levels, or None when not estimable."""
    # (None also when any level lacks the value.)
    vals = [value(lv) for lv in levels[-3:]]
    if any(v is None for v in vals):
        return None
    res = richardson(vals, 2.0)
    # Only a sequence the referee passes (monotone, contracting) has an error estimate: a
    # diverging one extrapolates away from the data, even to before the run starts.
    if not res["passes"] or res["extrapolated"] is None:
        return None
    return abs(vals[2] - res["extrapolated"])


def sensitivity(ladder: dict, results: dict) -> str:
    """#216's rule: resolved when the engine's change exceeds twice the Richardson error estimate."""
    # (label, engine value, oracle value, roundoff scale): an oracle change below ROUNDOFF_REL x
    # scale is no change. Every switching target ends at the same 290 bar state, because a closed
    # cell's oil/water split depends only on its state, so those pairs have nothing to resolve.
    observables = (
        ("switch time (d)", lambda lv: lv["switch"]["t"] if lv["switch"] else None,
         lambda res: res["oracle_switch"], 1.0),
        ("p at 0.5 d (bar)", lambda lv: lv["reports"]["0.5"]["p"] if "0.5" in lv["reports"] else None,
         lambda res: res["oracle_p_05"], 300.0),
        ("cum oil at 2 d (Sm³)", lambda lv: lv["reports"]["2"]["cum_o"] if "2" in lv["reports"] else None,
         lambda res: res["oracle_cum_2"], 14.0),
    )
    lines = ["| Solver | Pair | Observable | Oracle Δ | Engine Δ at L4 | Richardson error (larger of the pair) | Resolved |",
             "|---|---|---|---|---|---|---|"]
    keys = [t["key"] for t in ladder["targets"] if t["q"] > 0]
    for solver in ladder["solvers"]:
        for a, b in zip(keys, keys[1:]):
            ra, rb = results[f"{a}-{solver}"], results[f"{b}-{solver}"]
            for label, value, exact, scale in observables:
                oa, ob = exact(ra), exact(rb)
                d_o = f"{ob - oa:+.4g}" if oa is not None and ob is not None else "—"
                if oa is not None and ob is not None and abs(ob - oa) <= ROUNDOFF_REL * scale:
                    va, vb = value(ra["levels"][-1]), value(rb["levels"][-1])
                    d_e = f"{vb - va:+.4g}" if va is not None and vb is not None else "—"
                    lines.append(f"| {solver.upper()} | {a} → {b} | {label} | {d_o} | {d_e} | — | "
                                 "nothing to resolve: oracle Δ ≈ 0 |")
                    continue
                va, vb = value(ra["levels"][-1]), value(rb["levels"][-1])
                if va is None or vb is None:
                    lines.append(f"| {solver.upper()} | {a} → {b} | {label} | {d_o} | — | — | n/a: no engine value |")
                    continue
                ea, eb = richardson_error(ra["levels"], value), richardson_error(rb["levels"], value)
                if ea is None or eb is None:
                    lines.append(f"| {solver.upper()} | {a} → {b} | {label} | {d_o} | {vb - va:+.4g} | not estimable | no |")
                    continue
                err = max(ea, eb)
                lines.append(f"| {solver.upper()} | {a} → {b} | {label} | {d_o} | {vb - va:+.4g} | {err:.2g} | "
                             f"{'yes' if abs(vb - va) > 2 * err else 'no'} |")
    return "\n".join(lines)


def fmt_rate(e: dict) -> str:
    """Interval-average rate error: relative where scored; unscored intervals give an absolute error."""
    scored = f"{e['rate_rel']:.1e}" if e["rate_scored"] else "unscored"
    if e["rate_unscored"] and e["rate_scored"]:
        scored += f" (+{e['rate_unscored']} unscored, abs {e['rate_unscored_abs']:.1e} Sm³/d)"
    elif e["rate_unscored"]:
        scored += f" (abs {e['rate_unscored_abs']:.1e} Sm³/d)"
    return scored


def range_table(results: dict, cell: Cell) -> str:
    """Where each band holds, by level, split at the report interval that holds the switch."""
    lines = ["| Target | Solver | Window | " + " | ".join(f"L{k} ({dt:g} d)" for k, dt in enumerate((1, 0.5, 0.25, 0.125, 0.0625)))
             + " |", "|---|---|---|" + "---|" * 5]
    for key, res in results.items():
        levels = res["levels"]
        t_s = res["oracle_switch"]
        if t_s is None or not all(lv["reached"] for lv in levels):
            continue
        q = res["target"]["q"]
        for name, window in (("report holding the switch", lambda r: r["t_prev"] <= t_s <= r["t"]),
                             ("later reports", lambda r: r["t_prev"] > t_s)):
            cells = []
            for lv in levels:
                e = report_errors(lv, q, cell.bhp_min, window)
                cells.append(f"{e['cum_rel']:.1e} / {e['cum_w_rel']:.1e} / {fmt_rate(e)}")
            lines.append(f"| {res['target']['key']} | {key.split('-')[1].upper()} | {name} | " + " | ".join(cells) + " |")
    return "\n".join(lines)


def closure_table(results: dict) -> str:
    """Signed oil closure per accepted step, by level: the switch step, and the largest other."""
    lines = ["Signed oil closure per accepted step (Sm³, oil booked minus oil the cell lost; positive "
             "books more). Each cell: the step that reports the switch / the largest other step, at its "
             "end time.", "",
             "| Target | Solver | " + " | ".join(f"L{k}" for k in range(5)) + " |", "|---|---|" + "---|" * 5]
    for key, res in results.items():
        if res["oracle_switch"] is None:
            continue
        cells = []
        for lv in res["levels"]:
            c = lv["closure_steps"]
            sw = f"{c['switch']:+.2e}" if c["switch"] is not None else "no switch"
            other = f"{c['other']:+.1e} at {c['other_t']:.4g} d" if c["other"] is not None else "—"
            cells.append(f"{sw} / {other}")
        lines.append(f"| {res['target']['key']} | {key.split('-')[1].upper()} | " + " | ".join(cells) + " |")
    return "\n".join(lines)


def oracle_self_summary(results: dict) -> str:
    """The oracle's own error over every run's accepted times, h against h/2."""
    worst: dict[str, tuple[float, str]] = {}
    for res in results.values():
        for lv in res["levels"]:
            for k, v in lv["oracle_self"].items():
                if k not in worst or v > worst[k][0]:
                    worst[k] = (v, lv["id"])
    names = {"p_bar": "pressure {:.1e} bar", "cum_rel": "cumulative {:.1e} rel",
             "avg_rate_rel": "interval-average rate {:.1e} rel", "q_o_rel_target": "end-of-step oil rate {:.1e} of target",
             "switch_d": "switch time {:.1e} d"}
    parts = [names[k].format(v) + f" ({where})" for k, (v, where) in worst.items()]
    return (f"Oracle self-error, RK4 h = {ORACLE_H:g} d against h/2, at every run's accepted times: "
            + "; ".join(parts) + f". Judged against {ORACLE_SELF_FRACTION:g} x each band.")


def require_parity(worker_runs: list[dict], native_runs: list[dict]) -> None:
    """Refuse to judge records whose native replay differs from the worker's (run_native.py writes
    native.json even on a mismatch, and native work counters come from it)."""
    check_same_copy()
    mismatches = record_mismatches(worker_runs, native_runs)
    if mismatches:
        raise SystemExit("native and worker records differ; not judging them:\n  "
                         + "\n  ".join(mismatches[:20]))


def main() -> int:
    ap = argparse.ArgumentParser()
    ap.add_argument("--markdown", type=Path)
    ap.add_argument("--json", type=Path, default=HERE / "records" / "verdicts.json")
    args = ap.parse_args()
    check_referee_copy()
    ladder = json.loads((HERE / "ladder.json").read_text())
    worker_runs = json.loads((HERE / "records" / "worker.json").read_text())["runs"]
    native_runs = json.loads((HERE / "records" / "native.json").read_text())["runs"]
    require_parity(worker_runs, native_runs)
    worker = {r["id"]: r for r in worker_runs}
    native = {r["id"]: r for r in native_runs}
    cell = Cell.from_state(ladder["base"])
    n0 = cell.initial_inventory()
    scales = {"p": cell.p_init, "cum_o": n0[0], "cum_w": n0[1]}
    horizon = max(lv["steps"] * lv["deltaTDays"] for lv in ladder["levels"])

    rows, results = [], {}
    for target in ladder["targets"]:
        q = float(target["q"])
        # Over the requested horizon, not only to the last accepted time: a stalled run's own
        # times end before the switch it stalled at.
        orc = integrate(cell, q, [0.5, horizon], ORACLE_H)
        t_s = orc["switch_time"]
        for solver in ladder["solvers"]:
            ids = [f"{target['key']}-{solver}-{lv['key']}" for lv in ladder["levels"]]
            levels = [judge_level(cell, worker[i], native[i], q, t_s) for i in ids]
            v, reasons, detail = verdict(q, levels, scales, cell.bhp_min)
            results[f"{target['key']}-{solver}"] = {
                "target": target, "verdict": v, "reasons": reasons, "detail": detail, "levels": levels,
                "oracle_switch": t_s, "oracle_p_05": orc["points"][0]["p"],
                "oracle_cum_2": orc["points"][1]["cum_o_sc"],
                "bands_by_level": {lv["level"]: level_band_failures(lv, q, cell.bhp_min) for lv in levels},
            }
            f = levels[-1]
            sw = f["switch"]
            e = detail["errors"]
            work = f"{f['substeps']} substeps" + (f", {f['fim']['newton']} Newton, {f['fim']['retries']} retries" if f["fim"] else "")
            reached = " / ".join(f"{lv['achieved']:.6g}" for lv in levels)
            control = "matches oracle" if not f["control_bad"] else f"{len(f['control_bad'])} steps differ"
            by_level = " ".join(f"{lv['level']}{'✓' if not results[f'{target['key']}-{solver}']['bands_by_level'][lv['level']] else '✗'}"
                                for lv in levels)
            rows.append(
                f"| {target['key']} ({q:g}) | {solver.upper()} | {orc['points'][1]['cum_o_sc']:.6g} | "
                f"{reached} | {f['terminal']}{'; warning: ' + f['warnings'][-1][:70] if f['warnings'] else ''} | "
                f"{('%.6g' % t_s) if t_s is not None else '—'} | "
                f"{('%.6g (step from %.6g)' % (sw['t'], sw['step_start'])) if sw else '—'} | {control} | "
                f"{f['closure']:.1e} | "
                f"{e['cum_rel']:.1e} / {e['cum_w_rel']:.1e} / {fmt_rate(e)} / {e['inst_rate']:.1e} | "
                f"{refinement_summary(detail['refinement'])} | {by_level} | "
                f"{e['bhp']:.0e} | {work} | **{v}**{(': ' + '; '.join(reasons)) if reasons else ''} |"
            )
    header = (
        "| Target (m³/day) | Solver | Oracle cum oil at 2 d (Sm³) | Reached (d), L0 / L1 / L2 / L3 / L4 | Terminal status at L4 | "
        "Oracle switch (d) | Engine switch at L4 (d) | Control at L4 | Closure at L4 (rel) | "
        "Error at L4: cum oil / cum water / interval rate (rel) / instantaneous rate (of target) | "
        "Refinement, L2–L4 (referee 0.8 rule) | Bands met by level | "
        "BHP − limit after switch at L4 (bar) | Solver work at L4 | Verdict |\n"
        "|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|"
    )
    table = (header + "\n" + "\n".join(rows)
             + "\n\n" + sensitivity(ladder, results)
             + "\n\n" + range_table(results, cell)
             + "\n\n" + closure_table(results)
             + "\n\n" + oracle_self_summary(results))
    print(table)
    args.json.write_text(json.dumps(results, indent=1, default=str) + "\n")
    if args.markdown:
        args.markdown.write_text(table + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
