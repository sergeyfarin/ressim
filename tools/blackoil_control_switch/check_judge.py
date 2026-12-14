#!/usr/bin/env python3
"""#216: check that judge.py refuses evidence it should not accept.

Tampers with copies of recorded FIM runs (records/, from run_worker.mjs and run_native.py) and
asserts each verdict. Exits non-zero when the judge gets one wrong.

Most cases model an engine that produced bad evidence, so the tamper is applied to the worker
record and to its native replay alike, and the pair still agrees. The `worker` and `native`
cases tamper with one side only; the judge must refuse to judge them at all ("refused"), as
`judge.py` does before writing any table.

    python3 tools/blackoil_control_switch/check_judge.py
"""
from __future__ import annotations

import copy
import json
from pathlib import Path

import judge
from oracle import Cell, integrate

HERE = Path(__file__).resolve().parent


def all_bhp_limited(runs):
    for r in runs:
        for s in r["states"]:
            for h in s["rateHistoryDelta"]:
                h["producer_bhp_limited_fraction"] = 1.0


def no_history_and_error(runs):
    for r in runs:
        for s in r["states"]:
            s["rateHistoryDelta"] = []
        r["terminal"] = [{"type": "error", "message": "tampered", "completedSteps": None}]


def no_history_at_one_level(runs):
    for s in runs[2]["states"]:
        s["rateHistoryDelta"] = []


def no_terminal_message(runs):
    runs[4]["terminal"] = []


def one_report_missing_at_l4(runs):
    """Drop one of the 32 reports of the finest run (the review's probe)."""
    states = runs[4]["states"]
    drop = next(i for i, s in enumerate(states) if s["stepIndex"] == 7)
    # Keep the rate history continuous: move the dropped report's substeps onto the next one.
    states[drop + 1]["rateHistoryDelta"] = states[drop]["rateHistoryDelta"] + states[drop + 1]["rateHistoryDelta"]
    del states[drop]


def no_flowing_bhp_at_l4(runs):
    """A never-switching run without any flowing BHP (the review's probe)."""
    for s in runs[4]["states"]:
        s["producerFlowingBhp"] = None


def zero_target_produces(runs):
    """A constant 1.19e-7 Sm3/day of oil at a zero target (the review's probe)."""
    for r in runs:
        for s in r["states"]:
            for h in s["rateHistoryDelta"]:
                h["total_production_oil"] += 1.19e-7


def zero_target_produces_at_l0(runs):
    """The same production at L0 only: outside the refinement levels and the finest bands, so
    only the explicit zero-rate check can see it."""
    zero_target_produces(runs[:1])


def one_substep_removed_at_l0(runs):
    """Delete one accepted substep's rate history, keeping every scheduled report (the third
    review's probe)."""
    state = next(s for s in runs[0]["states"] if len(s.get("rateHistoryDelta") or []) >= 2)
    del state["rateHistoryDelta"][0]


def all_reports_removed_at_l4(runs):
    """Remove all 32 native reports of the finest run (the third review's probe)."""
    runs[4]["states"] = []


def final_pressure_moved_at_l4(runs):
    """Move the finest run's final native pressure by 10 bar (the third review's probe)."""
    runs[4]["states"][-1]["pressure"] += 10.0


def no_flowing_bhp_after_switch(runs):
    for r in runs:
        for s in r["states"]:
            s["producerFlowingBhp"] = None


CASES = (
    # (target key, rate, what, tamper, expected verdict, which records: both | worker | native)
    ("stay", 0.0037, "untouched", lambda runs: None, "supported"),
    ("stay", 0.0037, "every step BHP-limited", all_bhp_limited, "contradicted"),
    ("stay", 0.0037, "no rate history and a worker error", no_history_and_error, "contradicted"),
    ("stay", 0.0037, "no rate history at L2", no_history_at_one_level, "inconclusive"),
    ("stay", 0.0037, "no terminal message at L4", no_terminal_message, "inconclusive"),
    ("q209", 1.0, "no flowing BHP after the switch", no_flowing_bhp_after_switch, "inconclusive"),
    ("stay", 0.0037, "one of 32 reports missing at L4", one_report_missing_at_l4, "inconclusive"),
    ("stay", 0.0037, "no flowing BHP at L4", no_flowing_bhp_at_l4, "inconclusive"),
    ("zero", 0.0, "1.19e-7 Sm³/day of oil at a zero target", zero_target_produces, "contradicted"),
    ("zero", 0.0, "the same at L0 only", zero_target_produces_at_l0, "contradicted"),
    ("stay", 0.0037, "worker: one substep removed at L0, reports kept", one_substep_removed_at_l0,
     "refused", "worker"),
    ("stay", 0.0037, "native: all 32 reports removed at L4", all_reports_removed_at_l4, "refused", "native"),
    ("stay", 0.0037, "native: final pressure +10 bar at L4", final_pressure_moved_at_l4, "refused", "native"),
)


def main() -> int:
    ladder = json.loads((HERE / "ladder.json").read_text())
    worker = {r["id"]: r for r in json.loads((HERE / "records" / "worker.json").read_text())["runs"]}
    native = {r["id"]: r for r in json.loads((HERE / "records" / "native.json").read_text())["runs"]}
    cell = Cell.from_state(ladder["base"])
    n0 = cell.initial_inventory()
    scales = {"p": cell.p_init, "cum_o": n0[0], "cum_w": n0[1]}
    horizon = max(lv["steps"] * lv["deltaTDays"] for lv in ladder["levels"])
    failures = 0
    for key, q, name, tamper, expected, *side in CASES:
        side = side[0] if side else "both"
        ids = [f"{key}-fim-{lv['key']}" for lv in ladder["levels"]]
        runs = [copy.deepcopy(worker[i]) for i in ids]
        replays = [copy.deepcopy(native[i]) for i in ids]
        if side in ("both", "worker"):
            tamper(runs)
        if side in ("both", "native"):
            tamper(replays)
        try:
            judge.require_parity(runs, replays)
        except SystemExit as refusal:
            got, reasons = "refused", [str(refusal)]
        else:
            t_s = integrate(cell, q, [horizon], judge.ORACLE_H)["switch_time"]
            levels = [judge.judge_level(cell, r, n, q, t_s) for r, n in zip(runs, replays)]
            got, reasons, _ = judge.verdict(q, levels, scales, cell.bhp_min)
        ok = got == expected
        failures += not ok
        print(f"{'ok  ' if ok else 'FAIL'} {key} FIM, {name}: {got} (want {expected})"
              + ("" if ok else f" — {'; '.join(reasons)[:160]}"))
    # The oracle's own error must be checked too: with a step four times the BHP transient's
    # 1.2e-3 d time constant, the h/2 check must call the oracle unconverged.
    ids = [f"overdeliver-fim-{lv['key']}" for lv in ladder["levels"]]
    saved, judge.ORACLE_H = judge.ORACLE_H, 5e-3
    try:
        t_s = integrate(cell, 20.0, [horizon], judge.ORACLE_H)["switch_time"]
        levels = [judge.judge_level(cell, worker[i], native[i], 20.0, t_s) for i in ids]
        got, reasons, _ = judge.verdict(20.0, levels, scales, cell.bhp_min)
    finally:
        judge.ORACLE_H = saved
    ok = got == "inconclusive" and any("oracle" in r for r in reasons)
    failures += not ok
    print(f"{'ok  ' if ok else 'FAIL'} overdeliver FIM, oracle step 5e-3 d: {got} (want inconclusive, oracle)"
          + ("" if ok else f" — {'; '.join(reasons)[:160]}"))
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
