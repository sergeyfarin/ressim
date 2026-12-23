#!/usr/bin/env python3
"""#218: check that judge.py refuses evidence it should not accept.

Tampers with copies of the records and oracles for one row and asserts which of the row's five
verdicts change. Also checks what the oracle scripts' `--check` accepts. Exits non-zero on a miss.

    python3 tools/compositional_phase_appearance/check_judge.py
"""

from __future__ import annotations

import copy

import judge
from ptflash import FALLBACK, RECORDS, REFERENCE, SATURATION, STUDY, differences, load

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

        self.fallback_columns = self.fallback["columns"]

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


def onset_above_saturation(row: Row) -> None:
    """Within one step's pressure change of `p_sat`, but on the wrong side of it."""
    row.ours()["rows"][row.onset()]["snapshot"]["pressure"][0] = row.sat["saturation_bar"] + 0.01


def surface_liquid_doubled(row: Row) -> None:
    for r in row.ours()["rows"]:
        r["snapshot"]["cumulative_well_surface_volumes"][0]["liquid_m3"] *= 2


def no_reference_surface_liquid(row: Row) -> None:
    at = row.fallback_columns.index("surface_liquid_m3")
    for run in (*row.fallback["runs"], *row.reference["runs"]):
        for r in run["rows"]:
            r[at] = None


def pressure_does_not_contract(row: Row) -> None:
    """The medium level's 1 d pressure moved far less than any band, but past the finest one's."""
    for r in row.ours(8)["rows"]:
        s = r["snapshot"]
        if abs(s["time_days"] - 1.0) < 1e-7:
            s["pressure"][0] = row_pressure(row, 16) - 0.005


def row_pressure(row: Row, split: int) -> float:
    return next(r["snapshot"]["pressure"][0] for r in row.ours(split)["rows"]
                if abs(r["snapshot"]["time_days"] - 1.0) < 1e-7)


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


def reference_cut_a_step(row: Row) -> None:
    row.theirs()["steps_accepted"] += 1


def no_fallback(row: Row) -> None:
    row.fallback["runs"] = []


def no_fallback_for_one_aborted_level(row: Row) -> None:
    """`flowexp_comp` completes /2 only at its default tolerance, which may not referee it."""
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
BASE = {"transition": S, "time": S, "trajectory": S, "closure": C, "refinement": S, "worker": False}
# At 112 and 109 bar the balance drift keeps the late cumulatives from contracting. A tampered
# finest level breaks its own sequence the same way.
DRIFTS = {"refinement": I}
CASES = (
    ("deck", "b080", untouched, {}),
    ("pinned", "b080", untouched, {}),
    ("deck", "b112", untouched, DRIFTS),
    ("deck", "b080", closed_balance, {"closure": S}),
    ("deck", "b080", saturation_moved, {"transition": C}),
    ("deck", "b080", never_two_phase, {"transition": C, "time": C, "trajectory": C, "refinement": I}),
    ("deck", "b112", vapour_in_the_control, {**DRIFTS, "transition": C, "time": C}),
    ("deck", "b080", one_step_late, {"time": C}),
    ("deck", "b080", broken_split, {"transition": C}),
    ("deck", "b080", out_of_equilibrium, {"transition": C}),
    ("deck", "b080", pressure_moved, {"trajectory": C}),
    ("deck", "b080", production_moved, {"trajectory": C, "refinement": I}),
    ("deck", "b080", stopped_short, {"transition": C, "time": C, "trajectory": C, "refinement": I}),
    ("deck", "b080", reference_aborted, {"time": I, "trajectory": I}),
    ("deck", "b080", reference_cut_a_step, {"time": I, "trajectory": I}),
    ("deck", "b080", reference_exit_code, {"time": I, "trajectory": I}),
    ("deck", "b109", untouched, DRIFTS),
    ("pinned", "b109", untouched, DRIFTS),
    ("deck", "b109", no_fallback, {**DRIFTS, "time": I, "trajectory": I}),
    ("deck", "b109", fallback_aborted, {**DRIFTS, "time": I, "trajectory": I}),
    ("deck", "b109", pressure_moved, {**DRIFTS, "trajectory": C}),
    ("deck", "b109", one_step_late, {**DRIFTS, "time": C}),
    ("pinned", "b109", no_fallback_for_one_aborted_level, {**DRIFTS, "time": I, "trajectory": I}),
    ("deck", "b080", onset_above_saturation, {"transition": C}),
    ("deck", "b080", surface_liquid_doubled, {"trajectory": C, "refinement": I}),
    ("deck", "b109", surface_liquid_doubled, {**DRIFTS, "trajectory": C}),
    ("deck", "b109", no_reference_surface_liquid, {**DRIFTS, "trajectory": I}),
    ("deck", "b080", pressure_does_not_contract, {"refinement": I}),
    ("deck", "b080", native_level_missing, {"transition": I, "time": I, "trajectory": I, "refinement": I}),
    ("deck", "b080", reports_missing, {"trajectory": I}),
    ("pinned", "b080", worker_pressure_moved, {"worker": True}),
    ("pinned", "b080", worker_terminal_error, {"worker": True}),
    ("pinned", "b080", worker_missing, {"worker": True}),
)


def fixture_checks(reference: dict, saturation: dict) -> int:
    """`--check` must pass a last-digit change and nothing that matters."""
    columns = reference["columns"]

    def cell(name: str, change):
        def apply(fixture):
            row = fixture["runs"][0]["rows"][-1]
            row[columns.index(name)] = change(row[columns.index(name)])
        return apply

    def aborted(fixture):
        return next(r for r in fixture["runs"] if r["exit_code"])

    cases = (
        ("nothing", lambda f: None, True),
        ("pressure, last digit", cell("pressure_bar", lambda v: v + 1e-6), True),
        ("pressure, 0.001 bar", cell("pressure_bar", lambda v: v + 1e-3), False),
        ("composition, 1e-5", cell("z0", lambda v: v + 1e-5), False),
        ("moles, last digit", cell("produced2_mol", lambda v: v * (1 + 1e-7)), True),
        ("moles, 0.01%", cell("produced2_mol", lambda v: v * (1 + 1e-4)), False),
        ("report time", cell("time_days", lambda v: v + 1e-6), False),
        ("an aborted run's cuts", lambda f: aborted(f).update(steps_accepted=1), True),
        ("an aborted run completes", lambda f: aborted(f).update(exit_code=0), False),
        ("a completed run cuts a step", lambda f: f["runs"][0].update(steps_accepted=1), False),
        ("a row is missing", lambda f: f["runs"][0]["rows"].pop(), False),
    )
    failures = 0
    for name, tamper, passes in cases:
        fresh = copy.deepcopy(reference)
        tamper(fresh)
        wrong = (not differences(reference, fresh)) != passes
        failures += wrong
        print(f"{'FAIL' if wrong else 'ok  '} --check, {name}: {'passes' if passes else 'fails'}")
    fresh = copy.deepcopy(saturation)
    fresh["fluids"]["deck"]["saturation_bar"] += 1e-4
    wrong = not differences(saturation, fresh)
    print(f"{'FAIL' if wrong else 'ok  '} --check, saturation pressure 1e-4 bar: fails")
    return failures + wrong


def main() -> int:
    data = {"study": load(STUDY), "saturation": load(SATURATION), "reference": load(REFERENCE),
            "fallback": load(FALLBACK),
            "native": load(RECORDS / "native.json"), "worker": load(RECORDS / "worker.json")}
    failures = fixture_checks(data["reference"], data["saturation"])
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
