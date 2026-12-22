"""Cross-case sensitivity checks of the small-direct comparator (#217).

Runs with Flow's system Python via uv (`uv run --with numpy pytest`); the artifact-only
environment lacks numpy, so these tests skip there, like the other comparator tests.
"""
import unittest

try:
    from compare_small_direct import (
        SENSITIVITY_CHECKS,
        ressim_cumulative_at,
        sensitivity_checks,
    )
except ModuleNotFoundError:
    SENSITIVITY_CHECKS = None


def case(flow: float | None, runs: dict[str, float | None]) -> dict:
    key = f"{SENSITIVITY_CHECKS[0]['vector']}@{SENSITIVITY_CHECKS[0]['day']:g}"
    return {
        "runs": {run_id: {} for run_id in runs},
        "at_day": {"flow": {key: flow},
                   "runs": {run_id: {key: value} for run_id, value in runs.items()}},
    }


@unittest.skipIf(SENSITIVITY_CHECKS is None, "requires Flow's numpy environment")
class SensitivityChecks(unittest.TestCase):
    def setUp(self):
        spec = SENSITIVITY_CHECKS[0]
        self.low, self.high = spec["low"], spec["high"]

    def report(self, low: dict, high: dict) -> dict:
        return {self.low: low, self.high: high}

    def test_agreeing_change_passes(self):
        # The base-grid runs at 3fc1ad05: Flow +467.19 Sm3, FIM +466.95, IMPES +464.49.
        report = self.report(case(7000.0, {"sparse": 7000.1, "impes": 7001.0}),
                             case(7467.19, {"sparse": 7467.05, "impes": 7465.49}))
        lines, failures = sensitivity_checks(report)
        self.assertEqual(failures, [])
        self.assertEqual(len(lines), 2)

    def test_shift_at_the_fixed_day_fails_even_when_the_end_holds(self):
        # The review's tamper: 91.8 Sm3 more oil by day 120 in one case. Its final cumulative
        # is not part of this check, so the end point holding cannot hide it.
        report = self.report(case(7000.0, {"sparse": 7000.0}),
                             case(7467.19, {"sparse": 7467.19 + 91.8}))
        _, failures = sensitivity_checks(report)
        self.assertEqual(len(failures), 1)
        self.assertIn("sparse", failures[0])

    def test_opposite_sign_fails(self):
        report = self.report(case(7000.0, {"sparse": 7000.0}),
                             case(7000.0 + 1e-3, {"sparse": 7000.0 - 1e-3}))
        _, failures = sensitivity_checks(report)
        self.assertEqual(len(failures), 1)

    def test_unmeasured_day_fails(self):
        report = self.report(case(7000.0, {"sparse": None}), case(7467.19, {"sparse": 7467.0}))
        _, failures = sensitivity_checks(report)
        self.assertEqual(len(failures), 1)
        self.assertIn("not measured", failures[0])
        report = self.report(case(None, {"sparse": 7000.0}), case(7467.19, {"sparse": 7467.0}))
        _, failures = sensitivity_checks(report)
        self.assertIn("Flow has no report", failures[0])

    def test_run_on_one_case_only_fails(self):
        report = self.report(case(7000.0, {"sparse": 7000.0, "impes": 7000.0}),
                             case(7467.19, {"sparse": 7467.0}))
        _, failures = sensitivity_checks(report)
        self.assertEqual(len(failures), 1)
        self.assertIn("impes", failures[0])

    def test_partial_run_without_the_pair_checks_nothing(self):
        self.assertEqual(sensitivity_checks({self.low: case(1.0, {"sparse": 1.0})}), ([], []))


@unittest.skipIf(SENSITIVITY_CHECKS is None, "requires Flow's numpy environment")
class CumulativeAtDay(unittest.TestCase):
    # Rows are [end time, oil rate, water rate, gas rate, injection rate] per accepted substep.
    HISTORY = [[0.5, 10.0, 0, 0, 0], [1.0, 20.0, 0, 0, 0], [1.25, 40.0, 0, 0, 0],
               [2.0, 80.0, 0, 0, 0]]

    def test_integrates_the_substeps_ending_by_the_day(self):
        self.assertAlmostEqual(ressim_cumulative_at({"history": self.HISTORY}, "FOPT", 1.0), 15.0)
        self.assertAlmostEqual(ressim_cumulative_at({"history": self.HISTORY}, "FOPT", 2.0), 85.0)

    def test_no_substep_ending_on_the_day_is_not_a_value(self):
        self.assertIsNone(ressim_cumulative_at({"history": self.HISTORY}, "FOPT", 1.5))


if __name__ == "__main__":
    unittest.main()
