"""Which case judges an IMPES end state (#326): `END_STATE_JUDGED_BY` in the comparator.

Runs with Flow's system Python via uv (`uv run --with numpy pytest`); the artifact-only
environment lacks numpy, so these tests skip there, like the other comparator tests.
"""
import copy
import json
import unittest
from pathlib import Path

try:
    from compare_small_direct import (
        DECKS,
        END_STATE_JUDGED_BY,
        END_STATE_METRICS,
        band_for,
        check,
    )
except ModuleNotFoundError:
    END_STATE_JUDGED_BY = None

COARSE, FINE = "spe1-10x10x3", "spe1-10x10x3-dt10"


def report_from(scorecard: dict) -> dict:
    """A comparison report that measures exactly what the scorecard records."""
    report = {}
    for case, entry in scorecard["cases"].items():
        runs = {}
        for run_id, run in entry["runs"].items():
            m = run["metrics"]
            runs[run_id] = {
                "vs_flow": {"worst": {k: m[k] for k in ("p", "sw", "sg")},
                            "final": {k: m[f"final.{k}"] for k in ("p", "sw", "sg")}},
                "cum_rel_vs_flow": {k.removeprefix("cum."): v for k, v in m.items() if k.startswith("cum.")},
                "conv": {"substeps": m["substeps"], "newton": m.get("newton")},
                "warnings": [],
                "wall_ms": 0.0,
            }
        report[case] = {"flow": {"conv": dict(entry["flow"])}, "runs": runs, "pairs": {}}
    return report


@unittest.skipIf(END_STATE_JUDGED_BY is None, "requires Flow's numpy environment")
class EndStateGate(unittest.TestCase):
    """Against the committed scorecard's own SPE1 rows, so the bands tested are the live ones."""

    def setUp(self):
        card = json.loads((Path(DECKS) / "scorecard.json").read_text())
        self.card = {"provenance": card["provenance"], "cases": {}}
        for case in (COARSE, FINE):
            entry = copy.deepcopy(card["cases"][case])
            # Which Flow measured a row is another test's subject, and CI has no Flow to ask.
            entry.pop("measured", None)
            self.card["cases"][case] = entry

    def drifted(self, case: str, run_id: str, metric: str, value: float | None = None) -> dict:
        """The recorded report with one metric moved just past its band (or to `value`)."""
        report = report_from(self.card)
        base = self.card["cases"][case]["runs"][run_id]["metrics"][metric]
        rel, floor = band_for(metric)
        value = (base * (1 + rel) + floor) * 1.01 if value is None else value
        part, _, name = metric.rpartition(".")
        report[case]["runs"][run_id]["vs_flow"]["final" if part else "worst"][name] = value
        return report

    def test_the_recorded_report_passes(self):
        failures, improvements, _ = check(report_from(self.card), self.card)
        self.assertEqual((failures, improvements), ([], []))

    def test_an_end_state_drift_at_ten_days_is_a_regression(self):
        for metric in END_STATE_METRICS:
            failures, _, _ = check(self.drifted(FINE, "impes", metric), self.card)
            self.assertEqual(len(failures), 1, metric)
            self.assertTrue(failures[0].startswith(f"{FINE}/impes {metric}:"), failures[0])

    def test_the_thirty_day_end_state_is_printed_but_does_not_fail(self):
        for metric in END_STATE_METRICS:
            failures, improvements, notes = check(self.drifted(COARSE, "impes", metric), self.card)
            self.assertEqual((failures, improvements), ([], []))
            printed = [n for n in notes if n.startswith(f"{COARSE}/impes {metric}:")]
            self.assertEqual(len(printed), 1, notes)
            self.assertIn(f"{FINE} judges it", printed[0])

    def test_a_run_without_the_ten_day_case_says_the_end_state_was_not_judged(self):
        report = self.drifted(COARSE, "impes", "final.p")
        del report[FINE]
        failures, _, notes = check(report, self.card)
        self.assertEqual(failures, [])
        printed = [n for n in notes if n.startswith(f"{COARSE}/impes final.")]
        self.assertEqual(len(printed), len(END_STATE_METRICS), notes)
        for note in printed:
            self.assertIn(f"NOT JUDGED in this run; add `--case {FINE}`", note)
            self.assertNotIn("judges it", note)

    def test_everything_else_at_thirty_days_keeps_its_band(self):
        gated = [("impes", "p"), ("impes", "sg"), ("impes", "final.sw"),
                 ("sparse", "final.p"), ("sparse", "final.sg")]
        for run_id, metric in gated:
            failures, _, _ = check(self.drifted(COARSE, run_id, metric), self.card)
            self.assertEqual(len(failures), 1, f"{run_id} {metric}")

    def test_without_the_ten_day_row_the_thirty_day_gate_returns(self):
        report = self.drifted(COARSE, "impes", "final.p")
        del report[FINE], self.card["cases"][FINE]
        failures, _, _ = check(report, self.card)
        self.assertEqual(len(failures), 1)
        self.assertTrue(failures[0].startswith(f"{COARSE}/impes final.p:"), failures[0])

    def test_a_non_finite_thirty_day_value_still_fails(self):
        failures, _, _ = check(self.drifted(COARSE, "impes", "final.p", float("nan")), self.card)
        self.assertEqual(len(failures), 1)
        self.assertIn("not a finite number", failures[0])

    def test_every_replacement_is_in_the_committed_scorecard(self):
        card = json.loads((Path(DECKS) / "scorecard.json").read_text())["cases"]
        for (case, run_id), judge in END_STATE_JUDGED_BY.items():
            self.assertIn(run_id, card[case]["runs"])
            for metric in END_STATE_METRICS:
                self.assertIn(metric, card[judge]["runs"][run_id]["metrics"], f"{judge} {metric}")


if __name__ == "__main__":
    unittest.main()
