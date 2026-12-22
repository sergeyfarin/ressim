#!/usr/bin/env python3
"""#218: check that judge.py refuses evidence it should not accept.

Tampers with copies of the records and oracles for one row and asserts which of the row's four
verdicts change. Exits non-zero when the judge gets one wrong.

    python3 tools/compositional_phase_appearance/check_judge.py
"""

from __future__ import annotations

import copy

import judge
from ptflash import FALLBACK, RECORDS, REFERENCE, SATURATION, STUDY, load

FINEST = 16


class Row:
    """The study cut down to one fluid and one BHP, with its own copy of every record."""

    def __init__(self, data: dict, fluid: str, variant: str):
        self.study = {**data["study"],
                      "fluids": {fluid: data["study"]["fluids"][fluid]},
                      "variants": [v for v in data["study"]["variants"] if v["key"] == variant]}
        self.saturation = copy.deepcopy(data["saturation"])
        self.sat = self.saturation["fluids"][fluid]
        self.reference, self.fallback, self.native, self.worker = (
            {**data[name], "runs": [copy.deepcopy(r) for r in data[name]["runs"]
                                    if (r["fluid"], r["variant"]) == (fluid, variant)]}
            for name in ("reference", "fallback", "native", "worker"))

    def ours(self, split: int = FINEST) -> dict:
        return next(r for r in self.native["runs"] if r["split"] == split)

    def theirs(self, split: int = FINEST) -> dict:
        return next(r for r in self.reference["runs"] if r["split"] == split)

    def by_worker(self, split: int = FINEST) -> dict:
        return next(r for r in self.worker["runs"] if r["split"] == split)

    def onset(self, split: int = FINEST) -> int:
        return next(i for i, r in enumerate(self.ours(split)["rows"])
                    if r["snapshot"]["vapour_saturation"][0] > 0)

    def judged(self) -> dict:
        return judge.judge(self.study, self.saturation, self.reference, self.fallback,
                           self.native, self.worker)[0]


def untouched(_: Row) -> None:
    pass


def closed_balance(row: Row) -> None:
    """Every step's inventory made to equal its ledger: what a conserving engine would report."""
    for run in row.native["runs"]:
        for r in run["rows"]:
            s = r["snapshot"]
            s["inventory"] = [a + b for a, b in zip(run["initial"]["inventory"],
                                                    s["cumulative_well_moles"][0])]


def saturation_moved(row: Row) -> None:
    row.sat["saturation_bar"] += 0.5


def never_two_phase(row: Row) -> None:
    for r in row.ours()["rows"]:
        r["snapshot"]["vapour_saturation"][0] = 0.0


def vapour_in_the_control(row: Row) -> None:
    row.ours()["rows"][-1]["snapshot"]["vapour_saturation"][0] = 1e-9


def one_step_late(row: Row) -> None:
    row.ours()["rows"][row.onset()]["snapshot"]["vapour_saturation"][0] = 0.0


def broken_split(row: Row) -> None:
    row.ours()["rows"][row.onset()]["beta"] += 1e-6


def out_of_equilibrium(row: Row) -> None:
    row.ours()["rows"][row.onset()]["equilibrium_residual"] = 1e-9


def pressure_moved(row: Row) -> None:
    row.ours()["rows"][-1]["snapshot"]["pressure"][0] += 0.03


def production_moved(row: Row) -> None:
    for r in row.ours()["rows"]:
        r["snapshot"]["cumulative_well_moles"][0][2] *= 1.02


def stopped_short(row: Row) -> None:
    run = row.ours()
    del run["rows"][-20:]
    run["failure"] = "tampered"


def reference_aborted(row: Row) -> None:
    run = row.theirs()
    run["steps_written"] -= 20
    del run["rows"][-2:]


def reference_exit_code(row: Row) -> None:
    row.theirs()["exit_code"] = 1


def no_fallback(row: Row) -> None:
    row.fallback["runs"] = []


def fallback_only_at_the_wrong_onset(row: Row) -> None:
    """`flowexp_comp` alone cannot place this level's onset, and here the fallback is gone too."""
    row.fallback["runs"] = [r for r in row.fallback["runs"] if r["split"] != 2]


def fallback_aborted(row: Row) -> None:
    for r in row.fallback["runs"]:
        r["exit_code"] = 1


def native_level_missing(row: Row) -> None:
    row.native["runs"].remove(row.ours())


def reports_missing(row: Row) -> None:
    del row.ours()["rows"][500:600]


def worker_pressure_moved(row: Row) -> None:
    row.by_worker()["states"][-1]["pressure"][0] += 1e-13


def worker_terminal_error(row: Row) -> None:
    row.by_worker()["terminal"][-1]["type"] = "error"


def worker_missing(row: Row) -> None:
    row.worker["runs"].remove(row.by_worker())


# (fluid, variant, what, tamper, the verdicts that must differ from the untouched row's). The
# `worker` entry is the parity column: whether a difference must be reported.
S, C, I = "supported", "contradicted", "inconclusive"
BASE = {"transition": S, "time": S, "trajectory": S, "closure": C, "worker": False}
CASES = (
    ("deck", "b080", untouched, {}),
    ("pinned", "b080", untouched, {}),
    ("deck", "b112", untouched, {}),
    ("deck", "b080", closed_balance, {"closure": S}),
    ("deck", "b080", saturation_moved, {"transition": C}),
    ("deck", "b080", never_two_phase, {"transition": C, "time": C, "trajectory": C}),
    ("deck", "b112", vapour_in_the_control, {"transition": C, "time": C}),
    ("deck", "b080", one_step_late, {"time": C}),
    ("deck", "b080", broken_split, {"transition": C}),
    ("deck", "b080", out_of_equilibrium, {"transition": C}),
    ("deck", "b080", pressure_moved, {"trajectory": C}),
    ("deck", "b080", production_moved, {"trajectory": C}),
    ("deck", "b080", stopped_short, {"transition": C, "time": C, "trajectory": C}),
    ("deck", "b080", reference_aborted, {"time": I, "trajectory": I}),
    ("deck", "b080", reference_exit_code, {"time": I, "trajectory": I}),
    ("deck", "b109", untouched, {}),
    ("pinned", "b109", untouched, {}),
    ("deck", "b109", no_fallback, {"time": I, "trajectory": I}),
    ("deck", "b109", fallback_aborted, {"time": I, "trajectory": I}),
    ("deck", "b109", pressure_moved, {"trajectory": C}),
    ("deck", "b109", one_step_late, {"time": C}),
    ("pinned", "b109", fallback_only_at_the_wrong_onset, {"time": I}),
    ("deck", "b080", native_level_missing, {"transition": I, "time": I, "trajectory": I}),
    ("deck", "b080", reports_missing, {"trajectory": I}),
    ("pinned", "b080", worker_pressure_moved, {"worker": True}),
    ("pinned", "b080", worker_terminal_error, {"worker": True}),
    ("pinned", "b080", worker_missing, {"worker": True}),
)


def main() -> int:
    data = {"study": load(STUDY), "saturation": load(SATURATION), "reference": load(REFERENCE),
            "fallback": load(FALLBACK),
            "native": load(RECORDS / "native.json"), "worker": load(RECORDS / "worker.json")}
    failures = 0
    for fluid, variant, tamper, changes in CASES:
        row = Row(data, fluid, variant)
        tamper(row)
        judged = row.judged()
        got = {**judged["verdicts"], "worker": judged["parity"] is not None}
        wrong = {k: got[k] for k, v in {**BASE, **changes}.items() if got[k] != v}
        failures += bool(wrong)
        print(f"{'FAIL' if wrong else 'ok  '} {fluid} {variant}, {tamper.__name__}: "
              f"{changes or 'unchanged'}" + (f" — got {wrong}" if wrong else ""))
    return 1 if failures else 0


if __name__ == "__main__":
    raise SystemExit(main())
