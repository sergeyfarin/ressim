#!/usr/bin/env python3
"""#216: check that judge.py refuses evidence it should not accept.

Tampers with copies of the recorded `stay` FIM runs (records/, from run_worker.mjs and
run_native.py) and asserts each verdict. Exits non-zero when the judge gets one wrong.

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


def no_flowing_bhp_after_switch(runs):
    for r in runs:
        for s in r["states"]:
            s["producerFlowingBhp"] = None


CASES = (
    ("stay", 0.0037, "untouched", lambda runs: None, "supported"),
    ("stay", 0.0037, "every step BHP-limited", all_bhp_limited, "contradicted"),
    ("stay", 0.0037, "no rate history and a worker error", no_history_and_error, "contradicted"),
    ("stay", 0.0037, "no rate history at L2", no_history_at_one_level, "inconclusive"),
    ("stay", 0.0037, "no terminal message at L4", no_terminal_message, "inconclusive"),
    ("q209", 1.0, "no flowing BHP after the switch", no_flowing_bhp_after_switch, "inconclusive"),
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
    for key, q, name, tamper, expected in CASES:
        ids = [f"{key}-fim-{lv['key']}" for lv in ladder["levels"]]
        runs = [copy.deepcopy(worker[i]) for i in ids]
        tamper(runs)
        t_s = integrate(cell, q, [horizon], judge.ORACLE_H)["switch_time"]
        levels = [judge.judge_level(cell, r, native[i], q, t_s) for r, i in zip(runs, ids)]
        got, reasons, _ = judge.verdict(q, levels, scales, cell.bhp_min)
        ok = got == expected
        failures += not ok
        print(f"{'ok  ' if ok else 'FAIL'} {key} FIM, {name}: {got} (want {expected})"
              + ("" if ok else f" — {'; '.join(reasons)[:160]}"))
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
