"""Compositional run-record comparison and scorecard merge contracts.

Runs with Flow's system Python via uv. The artifact-only environment lacks numpy, so these tests
skip there, like the inventory-accounting tests.
"""
import json
import shutil
import subprocess
import tempfile
import threading
import unittest
from contextlib import redirect_stdout
from io import StringIO
from pathlib import Path
from types import SimpleNamespace
from unittest.mock import patch

try:
    from compare_small_direct import (
        case_family,
        check,
        compare_comp_case,
        comp_record_cumulatives,
        coverage_error,
        flow_version,
        measured_text,
        merge_scorecard,
        main,
        provenance,
        read_flow_run,
        run_flow,
        scorecard_metrics,
        spe5_relative_gor,
    )
except ModuleNotFoundError:
    case_family = None
    check = None
    compare_comp_case = None
    comp_record_cumulatives = None
    coverage_error = None
    flow_version = None
    run_flow = None
    main = None
    measured_text = None
    merge_scorecard = None
    provenance = None
    read_flow_run = None
    scorecard_metrics = None
    spe5_relative_gor = None


@unittest.skipIf(compare_comp_case is None, "requires Flow's numpy environment")
class CompositionalRecordTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.dir = Path(self.tmp.name)
        self.reference = self.dir / "reference.json"
        self.reference.write_text(json.dumps({
            "schema": "ressim-compositional-reference/1",
            "report_steps": [{
                "pressure": [100.0],
                "sgas": [0.2],
                "zmf1": [0.5],
                "zmf2": [0.3],
                "zmf3": [0.2],
            }],
            "summary": {"TIME": [1.0]},
        }))
        self.record = {
            "case": "tiny",
            "solver": "compositional",
            "run": "comp",
            "wall_ms": 1.0,
            "warnings": [],
            "reports": [{
                "t": 1.0,
                "p": [100.0],
                "sw": [0.0],
                "sg": [0.2],
                "z": [[0.5], [0.3], [0.2]],
            }],
        }

    def tearDown(self):
        self.tmp.cleanup()

    def compare(self, record=None):
        (self.dir / "tiny.comp.json").write_text(json.dumps(record or self.record))
        return compare_comp_case("tiny", self.reference, SimpleNamespace(ressim_dir=self.dir))

    def test_finite_record_compares(self):
        worst = self.compare()["runs"]["comp"]["vs_flow"]["worst"]
        self.assertEqual(worst, {"p": 0.0, "sg": 0.0, "z": 0.0})

    def test_nonfinite_report_time_is_rejected(self):
        self.record["reports"][0]["t"] = float("nan")
        with self.assertRaisesRegex(SystemExit, r"non-finite report time"):
            self.compare()

    def test_null_final_saturation_is_rejected(self):
        self.record["reports"][0]["sg"] = [None]
        with self.assertRaisesRegex(SystemExit, r"non-finite"):
            self.compare()

    def test_null_water_saturation_is_rejected(self):
        self.record["reports"][0]["sw"] = [None]
        with self.assertRaisesRegex(SystemExit, r"non-finite"):
            self.compare()

    def test_whole_field_null_water_saturation_is_rejected(self):
        self.record["reports"][0]["sw"] = None
        with self.assertRaisesRegex(SystemExit, r"non-finite"):
            self.compare()

    def test_scalar_water_saturation_is_rejected(self):
        self.record["reports"][0]["sw"] = 0.0
        with self.assertRaisesRegex(SystemExit, r"must be 1-d"):
            self.compare()

    def test_one_dimensional_composition_is_rejected(self):
        self.record["reports"][0]["z"] = [0.5, 0.3, 0.2]
        with self.assertRaisesRegex(SystemExit, r"must be 2-d"):
            self.compare()

    def test_record_cell_count_must_match_reference(self):
        self.record["reports"][0].update({
            "p": [100.0, 100.0],
            "sw": [0.0, 0.0],
            "sg": [0.2, 0.2],
            "z": [[0.5, 0.5], [0.3, 0.3], [0.2, 0.2]],
        })
        with self.assertRaisesRegex(SystemExit, r"reference"):
            self.compare()

    def test_nonfinite_composition_is_rejected(self):
        self.record["reports"][0]["z"][1] = [float("nan")]
        with self.assertRaisesRegex(SystemExit, r"non-finite"):
            self.compare()

    def test_null_pressure_is_rejected(self):
        self.record["reports"][0]["p"] = [None]
        with self.assertRaisesRegex(SystemExit, r"non-finite"):
            self.compare()

    def test_final_surface_cumulatives_are_compared(self):
        reference = json.loads(self.reference.read_text())
        reference["summary"]["FOPT"] = [10.0]
        reference["summary"]["FGPT"] = [40.0]
        self.reference.write_text(json.dumps(reference))
        self.record["reports"][0]["surface"] = {
            "cumulative_liquid_m3": 10.5,
            "cumulative_vapour_m3": 41.0,
        }
        report = self.compare()
        cum = report["runs"]["comp"]["cum_rel_vs_flow"]
        self.assertAlmostEqual(cum["FOPT"], 0.05)
        self.assertAlmostEqual(cum["FGPT"], 0.025)
        self.assertEqual(report["flow"]["cum"], {"FOPT": 10.0, "FGPT": 40.0})

    def test_missing_surface_ledger_is_not_read_as_zero(self):
        reference = json.loads(self.reference.read_text())
        reference["summary"]["FOPT"] = [10.0]
        self.reference.write_text(json.dumps(reference))
        report = self.compare()
        self.assertEqual(report["runs"]["comp"]["cum_rel_vs_flow"], {})
        self.assertEqual(report["flow"]["cum_unreported"], ["FOPT"])

    def test_nonfinite_surface_cumulative_is_rejected(self):
        self.record["reports"][0]["surface"] = {
            "cumulative_liquid_m3": float("nan"),
            "cumulative_vapour_m3": 0.0,
        }
        with self.assertRaisesRegex(SystemExit, r"not finite"):
            self.compare()


@unittest.skipIf(main is None, "requires Flow's numpy environment")
class Spe5DiagnosticTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.out = self.dir / "comparison.json"
        reference = self.dir / "reference.json"
        reference.write_text(json.dumps({
            "schema": "ressim-spe5-reference/1",
            "completed": True,
            "watercut_limit": 0.8,
            "gor_limit_m3_m3": 300.0,
            "stopped": {"day": 2 * 30.4375, "reason": "watercut"},
            "reports": [{
                "day": month * 30.4375,
                "cell33_p_bar": 100.0,
                "cell33_sw": 0.2,
                "cell33_sg": 0.3,
                "mean_p_bar": 100.0,
                "producer_oil_m3_day": 30.0,
                "producer_gor_m3_m3": 200.0,
                "producer_watercut": 0.25 if month == 1 else 0.875,
            } for month in range(1, 241)],
        }))
        (self.dir / "trajectory_cases.json").write_text(json.dumps({
            "cases": [],
            "diagnostics": [{"case": "spe5", "reference": str(reference), "format": "spe5-summary-v1"}],
        }))
        self.record = {
            "case": "spe5",
            "solver": "compositional",
            "run": "comp",
            "wall_ms": 1.0,
            "reports": [{
                "t": month * 30.4375,
                "p": [101.0] * 147,
                "sw": [0.0] * 33 + [0.325] + [0.0] * 113,
                "sg": [0.3] * 147,
                "average_pressure_bar": 90.0 if month == 3 else 101.0,
                "surface": {"liquid_rate_m3_per_day": 20.0, "gas_liquid_ratio": 250.0,
                            "water_cut": {1: 0.125, 2: 0.75, 3: 0.99}[month]},
                "wall_ms": 1.0,
            } for month in (1, 2, 3)],
        }

    def run_cli(self, *options):
        (self.dir / "spe5.comp.json").write_text(json.dumps(self.record))
        argv = ["compare_small_direct.py", "--ressim-dir", str(self.dir),
                "--comp-reference-dir", str(self.dir), "--json", str(self.out), *options]
        with patch("sys.argv", argv), redirect_stdout(StringIO()) as output:
            self.assertEqual(main(), 0)
        return output.getvalue()

    def test_spe5_compares_cell_33_and_summary_over_the_declared_window(self):
        output = self.run_cli("--case", "spe5", "--markdown")
        entry = json.loads(self.out.read_text())["spe5"]
        self.assertIn("JutulDarcy", output)
        self.assertIn("2 of 240", output)
        self.assertIn("cell 33", output)
        self.assertIn("ResSim 0.750000", output)
        self.assertIn("JutulDarcy 0.875000", output)
        self.assertIsNone(entry["comparison_scope"]["ressim_stop"])
        run = entry["runs"]["comp"]
        self.assertEqual(run["vs_flow"]["worst"], {"p": 1.0, "sw": 0.125, "sg": 0.0})
        self.assertEqual(run["summary_errors"]["worst"], {
            "mean_p_bar": 1.0, "producer_oil_relative": 1 / 3, "producer_gor_relative": 0.2,
            "producer_water_cut": 0.125,
        })

    def test_spe5_stops_earlier_if_ressim_reaches_a_limit_first(self):
        self.record["reports"] = self.record["reports"][:1]
        surface = self.record["reports"][0]["surface"]
        for field, limit, reason in (("gas_liquid_ratio", 300.0, "gor"), ("water_cut", 0.8, "watercut")):
            with self.subTest(reason=reason), patch.dict(surface, {field: limit}):
                self.run_cli("--case", "spe5")
                scope = json.loads(self.out.read_text())["spe5"]["comparison_scope"]
                self.assertEqual(scope["reports"], 1)
                self.assertEqual(scope["ressim_stop"], {"report": 1, "day": 30.4375, "reason": reason})

    def test_spe5_requires_the_entire_window_and_matching_times(self):
        self.record["reports"][1]["t"] = 4 * 30.4375
        with self.assertRaisesRegex(SystemExit, r"report 1 is at"):
            self.run_cli("--case", "spe5")
        self.record["reports"] = self.record["reports"][:1]
        with self.assertRaisesRegex(SystemExit, r"ends before the reference shut-in"):
            self.run_cli("--case", "spe5")

    def test_diagnostic_is_excluded_from_the_default_coverage(self):
        with self.assertRaisesRegex(SystemExit, r"no compositional cases"):
            self.run_cli()

    def test_diagnostic_rejects_an_unknown_reference_format(self):
        path = self.dir / "trajectory_cases.json"
        manifest = json.loads(path.read_text())
        manifest["diagnostics"][0]["format"] = "unsupported"
        path.write_text(json.dumps(manifest))
        with self.assertRaisesRegex(SystemExit, r"unsupported diagnostic format"):
            self.run_cli("--case", "spe5")

    def test_diagnostic_cannot_check_or_write_a_scorecard(self):
        for flag in ("--check", "--write-scorecard"):
            with self.subTest(flag=flag), self.assertRaisesRegex(SystemExit, r"diagnostic"):
                self.run_cli("--case", "spe5", "--scorecard", str(self.dir / "card.json"), flag)
        self.assertFalse(self.out.exists())


@unittest.skipIf(main is None, "requires Flow's numpy environment")
class Spe5ShutInTests(unittest.TestCase):
    """#154: the sub-monthly comparison detects each side's stop over its own record."""

    INTERVAL = 30.4375 / 6

    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.out = self.dir / "comparison.json"
        self.reference_path = self.dir / "reference.json"
        # JutulDarcy fires the water-cut stop at its fourth report.
        self.reference = {
            "schema": "ressim-spe5-reference/1",
            "completed": True,
            "failed_at": None,
            "watercut_limit": 0.8,
            "gor_limit_m3_m3": 300.0,
            "stopped": {"day": 4 * self.INTERVAL, "reason": "watercut"},
            "reports": [{
                "day": i * self.INTERVAL,
                "cell33_p_bar": 100.0,
                "cell33_sw": 0.2,
                "cell33_sg": 0.3,
                "mean_p_bar": 100.0,
                "pv_mean_p_bar": 99.0,
                "producer_oil_m3_day": 30.0,
                "producer_gor_m3_m3": 200.0,
                "producer_watercut": [0.5, 0.6, 0.7, 0.85][i - 1],
            } for i in range(1, 5)],
        }
        (self.dir / "trajectory_cases.json").write_text(json.dumps({
            "cases": [],
            "diagnostics": [{"case": "spe5_shut_in", "reference": str(self.reference_path),
                             "format": "spe5-shut-in-v1"}],
        }))
        # ResSim crosses one report later than JutulDarcy, at report 5.
        self.record = {
            "case": "spe5_shut_in",
            "solver": "compositional",
            "run": "comp",
            "wall_ms": 1.0,
            "stop": {"day": 5 * self.INTERVAL, "reason": "watercut"},
            "reports": [self.ressim_report(i * self.INTERVAL, wc)
                        for i, wc in zip(range(1, 6), (0.5, 0.6, 0.7, 0.75, 0.81))],
        }

    @staticmethod
    def ressim_report(t, water_cut, scheduled=True):
        return {
            "t": t,
            "scheduled": scheduled,
            "p": [101.0] * 147,
            "sw": [0.0] * 33 + [0.25] + [0.0] * 113,
            "sg": [0.3] * 147,
            "average_pressure_bar": 101.0,
            "pv_average_pressure_bar": 99.5,
            "surface": {"liquid_rate_m3_per_day": 20.0, "gas_liquid_ratio": 250.0,
                        "water_cut": water_cut},
            "wall_ms": 1.0,
        }

    def run_cli(self, *options):
        self.reference_path.write_text(json.dumps(self.reference))
        (self.dir / "spe5_shut_in.comp.json").write_text(json.dumps(self.record))
        argv = ["compare_small_direct.py", "--ressim-dir", str(self.dir),
                "--comp-reference-dir", str(self.dir), "--json", str(self.out),
                "--case", "spe5_shut_in", *options]
        with patch("sys.argv", argv), redirect_stdout(StringIO()) as output:
            self.assertEqual(main(), 0)
        return output.getvalue(), json.loads(self.out.read_text())["spe5_shut_in"]

    def test_a_later_ressim_stop_is_found_and_the_trajectory_ends_at_the_earlier_one(self):
        output, entry = self.run_cli("--markdown")
        scope = entry["comparison_scope"]
        stops = scope["stops"]
        self.assertEqual(stops["reference"]["day"], 4 * self.INTERVAL)
        self.assertEqual(stops["ressim"]["day"], 5 * self.INTERVAL)
        self.assertEqual(stops["ressim"]["reason"], "watercut")
        self.assertTrue(stops["ressim"]["on_report_time"])
        self.assertAlmostEqual(stops["difference_days"], self.INTERVAL, places=12)
        self.assertTrue(stops["same_reason"])
        self.assertEqual(scope["reports"], 4)
        worst = entry["runs"]["comp"]["summary_errors"]["worst"]
        self.assertAlmostEqual(worst["producer_water_cut"], 0.1, places=12)
        self.assertAlmostEqual(worst["pv_mean_p_bar"], 0.5, places=12)
        worst_fields = entry["runs"]["comp"]["vs_flow"]["worst"]
        self.assertEqual(worst_fields["p"], 1.0)
        self.assertAlmostEqual(worst_fields["sw"], 0.05, places=12)
        self.assertEqual(worst_fields["sg"], 0.0)
        self.assertNotIn("between reports", output)
        self.assertIn("+5.0729 d", output)

    def test_a_ressim_stop_between_reports_ends_the_trajectory_before_it(self):
        # The per-step policy fired at 3.5 intervals, inside the fourth report interval.
        self.record["reports"] = self.record["reports"][:3] + [
            self.ressim_report(3.5 * self.INTERVAL, 0.82, scheduled=False)]
        self.record["stop"] = {"day": 3.5 * self.INTERVAL, "reason": "watercut"}
        output, entry = self.run_cli()
        scope = entry["comparison_scope"]
        self.assertFalse(scope["stops"]["ressim"]["on_report_time"])
        self.assertAlmostEqual(scope["stops"]["difference_days"], -0.5 * self.INTERVAL, places=12)
        self.assertEqual(scope["reports"], 3)
        self.assertEqual(scope["stops"]["ressim"]["report"], 4)
        self.assertEqual(scope["stops"]["difference_reports"], 0)
        self.assertIn("between reports", output)

    def test_a_stop_a_hair_before_a_report_is_not_taken_for_that_report(self):
        # 1e-5 d before report four is within a 1e-6 relative time tolerance there; the replay's
        # flag, not the time, decides that it is the stopping step.
        self.record["reports"] = self.record["reports"][:3] + [
            self.ressim_report(4 * self.INTERVAL - 1e-5, 0.82, scheduled=False)]
        self.record["stop"] = {"day": 4 * self.INTERVAL - 1e-5, "reason": "watercut"}
        output, entry = self.run_cli()
        scope = entry["comparison_scope"]
        self.assertEqual(scope["reports"], 3)
        self.assertFalse(scope["stops"]["ressim"]["on_report_time"])
        self.assertEqual(scope["stops"]["difference_reports"], 0)
        self.assertIn("between reports", output)

    def test_clock_roundoff_on_a_shared_report_stop_is_aligned_by_report(self):
        # Within the replay's report-boundary tolerance (interval * 1e-9) either side of report
        # four, where JutulDarcy also stops: the same report, compared over all four.
        self.record["reports"] = self.record["reports"][:4]
        self.record["reports"][3]["surface"]["water_cut"] = 0.81
        for offset in (-3e-9, 3e-9):
            with self.subTest(offset=offset):
                day = 4 * self.INTERVAL + offset
                self.record["reports"][3]["t"] = day
                self.record["stop"] = {"day": day, "reason": "watercut"}
                _, entry = self.run_cli()
                scope = entry["comparison_scope"]
                self.assertEqual(scope["reports"], 4)
                self.assertEqual(scope["stops"]["difference_reports"], 0)
                self.assertAlmostEqual(scope["stops"]["difference_days"], offset, places=12)

    def test_identical_gas_only_rates_score_no_gor_difference(self):
        # Both sides store the unbounded GOR as null beside the rates (#161).
        for report in self.record["reports"][:4]:
            report["surface"].update(liquid_rate_m3_per_day=0.0, vapour_rate_m3_per_day=5.0,
                                     gas_liquid_ratio=None)
        for report in self.reference["reports"]:
            report.update(producer_oil_m3_day=0.0, producer_gas_m3_day=5.0,
                          producer_gor_m3_m3=None)
        self.record["stop"] = {"day": self.INTERVAL, "reason": "gor"}
        self.reference["stopped"] = {"day": self.INTERVAL, "reason": "gor"}
        self.reference["gor_rule"] = "zero-oil-unbounded"
        _, entry = self.run_cli()
        scope = entry["comparison_scope"]
        self.assertTrue(scope["stops"]["reference"]["gor_unbounded"])
        self.assertTrue(scope["stops"]["ressim"]["gor_unbounded"])
        self.assertEqual(scope["stops"]["difference_reports"], 0)
        self.assertEqual(entry["runs"]["comp"]["summary_errors"]["worst"]["producer_gor_relative"], 0.0)

    def test_the_reference_stop_is_verified_on_the_zero_oil_rule(self):
        # Zero oil and 1e-12 m3/s of gas at report one: an unbounded GOR, so the generator records
        # its GOR stop there (#161). A marked fixture still recording the water-cut stop at report
        # four, as the pre-#161 oil floor did, is rejected.
        self.reference["gor_rule"] = "zero-oil-unbounded"
        self.reference["reports"][0].update(producer_oil_m3_day=0.0,
                                            producer_gas_m3_day=1e-12 * 86400,
                                            producer_gor_m3_m3=None)
        with self.assertRaisesRegex(SystemExit, r"differs from the first firing report"):
            self.run_cli()
        self.reference["stopped"] = {"day": self.INTERVAL, "reason": "gor"}
        _, entry = self.run_cli()
        stop = entry["comparison_scope"]["stops"]["reference"]
        self.assertEqual((stop["report"], stop["reason"]), (1, "gor"))
        self.assertTrue(stop["gor_unbounded"])

    def test_a_pre_161_fixture_keeps_its_recorded_stop(self):
        # Written before #161: zero oil and 1e-12 m3/s of gas stored as 1e-12 / 1e-14 = 100
        # m3/m3, below the limit, so its generator fired on water cut at report four. The stop is
        # checked on that stored ratio; scoring still reads the report as unbounded.
        self.reference["reports"][0].update(producer_oil_m3_day=0.0,
                                            producer_gas_m3_day=1e-12 * 86400,
                                            producer_gor_m3_m3=100.0)
        _, entry = self.run_cli()
        stop = entry["comparison_scope"]["stops"]["reference"]
        self.assertEqual((stop["report"], stop["reason"]), (4, "watercut"))
        self.assertEqual(entry["runs"]["comp"]["summary_errors"]["worst"]["producer_gor_relative"], 1.0)

    def test_a_pre_161_null_below_the_floor_keeps_its_recorded_stop(self):
        # The old generator also stored null for zero oil and gas at or below 1e-14 m3/s, and read
        # it as no GOR: water cut at report four. Without the `gor_rule` marker the same fields
        # verify on that rule; with it, the null is unbounded and the recorded stop is rejected.
        self.reference["reports"][0].update(producer_oil_m3_day=0.0,
                                            producer_gas_m3_day=1e-15 * 86400,
                                            producer_gor_m3_m3=None)
        _, entry = self.run_cli()
        stop = entry["comparison_scope"]["stops"]["reference"]
        self.assertEqual((stop["report"], stop["reason"]), (4, "watercut"))
        self.reference["gor_rule"] = "zero-oil-unbounded"
        with self.assertRaisesRegex(SystemExit, r"differs from the first firing report"):
            self.run_cli()

    def test_an_unknown_gor_rule_is_refused(self):
        self.reference["gor_rule"] = "floored"
        with self.assertRaisesRegex(SystemExit, r"unknown gor_rule 'floored'"):
            self.run_cli()

    def test_an_explicit_null_gor_rule_is_refused(self):
        # Only a missing key marks a pre-#161 fixture; an explicit null is a malformed marker.
        self.reference["gor_rule"] = None
        with self.assertRaisesRegex(SystemExit, r"unknown gor_rule None"):
            self.run_cli()

    def test_no_flow_in_the_reference_is_no_gor_stop(self):
        self.reference["reports"][0].update(producer_oil_m3_day=0.0, producer_gas_m3_day=0.0,
                                            producer_gor_m3_m3=None)
        _, entry = self.run_cli()
        stop = entry["comparison_scope"]["stops"]["reference"]
        self.assertEqual((stop["report"], stop["reason"]), (4, "watercut"))

    def test_a_stop_before_the_first_report_still_reports_both_stops(self):
        self.record["reports"] = [self.ressim_report(0.5 * self.INTERVAL, 0.82, scheduled=False)]
        self.record["stop"] = {"day": 0.5 * self.INTERVAL, "reason": "watercut"}
        output, entry = self.run_cli("--markdown")
        scope = entry["comparison_scope"]
        self.assertEqual(scope["reports"], 0)
        self.assertIsNone(scope["through_day"])
        self.assertEqual(scope["stops"]["ressim"]["report"], 1)
        self.assertEqual(scope["stops"]["reference"]["report"], 4)
        self.assertEqual(entry["runs"], {})
        self.assertIn("no trajectory to compare", output)
        self.assertIn("ResSim - JutulDarcy = -17.7552 d, -3 reports", output)

    def test_a_gas_only_report_is_an_unbounded_gor_shut_in(self):
        # Vapour with no liquid: the replay stores the unbounded GOR as null.
        self.record["reports"][4]["surface"].update(
            liquid_rate_m3_per_day=0.0, vapour_rate_m3_per_day=5.0, gas_liquid_ratio=None,
            water_cut=0.5)
        self.record["stop"]["reason"] = "gor"
        output, entry = self.run_cli()
        stop = entry["comparison_scope"]["stops"]["ressim"]
        self.assertEqual(stop["reason"], "gor")
        self.assertTrue(stop["gor_unbounded"])
        self.assertIsNone(stop["gor"])
        self.assertIn("GOR unbounded", output)

    def test_an_unbounded_gor_stays_out_of_the_finite_arithmetic(self):
        inf = float("inf")
        differences = spe5_relative_gor([inf, inf, 100.0, None, 0.0], [inf, 1e16, 50.0, None, 0.0], "c")
        self.assertEqual(differences.tolist(), [0.0, 1.0, 0.5, 0.0, 0.0])
        with self.assertRaises(SystemExit):
            spe5_relative_gor([float("nan")], [1.0], "c")

    def test_a_different_condition_is_reported(self):
        self.record["reports"][4]["surface"].update(water_cut=0.7, gas_liquid_ratio=310.0)
        self.record["stop"]["reason"] = "gor"
        _, entry = self.run_cli()
        stops = entry["comparison_scope"]["stops"]
        self.assertEqual(stops["ressim"]["reason"], "gor")
        self.assertFalse(stops["same_reason"])

    def test_either_side_that_never_stops_fails_clearly(self):
        self.record["reports"][4]["surface"]["water_cut"] = 0.79
        del self.record["stop"]
        with self.assertRaisesRegex(SystemExit, r"ResSim record never reaches a declared shut-in"):
            self.run_cli()
        self.setUp()
        self.reference["reports"][3]["producer_watercut"] = 0.79
        with self.assertRaisesRegex(SystemExit, r"reference never reaches a declared shut-in"):
            self.run_cli()

    def test_a_stop_that_disagrees_with_its_own_reports_is_rejected(self):
        self.record["stop"]["day"] = 4 * self.INTERVAL
        with self.assertRaisesRegex(SystemExit, r"replay stopped at"):
            self.run_cli()
        self.setUp()
        self.reference["stopped"]["day"] = 3 * self.INTERVAL
        with self.assertRaisesRegex(SystemExit, r"recorded stop"):
            self.run_cli()

    def test_the_reference_must_report_at_the_scenario_interval(self):
        self.reference["reports"][1]["day"] = 30.4375
        with self.assertRaisesRegex(SystemExit, r"every 30.4375/6 d"):
            self.run_cli()

    def test_ressim_must_cover_the_shared_window(self):
        self.record["reports"] = self.record["reports"][:1] + [
            self.ressim_report(4.5 * self.INTERVAL, 0.82, scheduled=False)]
        self.record["stop"] = {"day": 4.5 * self.INTERVAL, "reason": "watercut"}
        with self.assertRaisesRegex(SystemExit, r"not in the interval after the last report \(5.0729 d\)"):
            self.run_cli()
        self.setUp()
        # ResSim stops later on a report, but its record has a single report.
        self.record["reports"] = self.record["reports"][:1]
        self.record["reports"][0]["surface"]["water_cut"] = 0.81
        self.record["stop"] = {"day": self.INTERVAL, "reason": "watercut"}
        self.reference["reports"][0]["producer_watercut"] = 0.85
        self.reference["stopped"]["day"] = self.INTERVAL
        _, entry = self.run_cli()
        self.assertEqual(entry["comparison_scope"]["reports"], 1)
        self.setUp()
        self.record["reports"] = self.record["reports"][:2]
        self.record["reports"][1]["surface"]["water_cut"] = 0.81
        self.record["stop"] = {"day": 2 * self.INTERVAL, "reason": "watercut"}
        self.reference["reports"] = self.reference["reports"][:1]
        self.reference["reports"][0]["producer_watercut"] = 0.1
        self.reference["reports"].append(dict(self.reference["reports"][0], day=2 * self.INTERVAL,
                                              producer_watercut=0.1))
        self.reference["reports"].append(dict(self.reference["reports"][0], day=3 * self.INTERVAL,
                                              producer_watercut=0.85))
        self.reference["stopped"]["day"] = 3 * self.INTERVAL
        _, entry = self.run_cli()
        self.assertEqual(entry["comparison_scope"]["reports"], 2)

    def test_scheduled_reports_must_sit_on_the_report_times(self):
        self.record["reports"] = [self.record["reports"][0], self.record["reports"][4]]
        with self.assertRaisesRegex(SystemExit, r"report 1 is at 25.36\d+ d, the reference says 10.14"):
            self.run_cli()
        self.setUp()
        self.record["reports"][1]["scheduled"] = False
        with self.assertRaisesRegex(SystemExit, r"only the last report may fall between"):
            self.run_cli()
        self.setUp()
        del self.record["reports"][2]["scheduled"]
        with self.assertRaisesRegex(SystemExit, r"needs its `scheduled` flag"):
            self.run_cli()


@unittest.skipIf(main is None, "requires Flow's numpy environment")
class ScoredShutInTests(unittest.TestCase):
    """#183: a `scored` diagnostic has absolute acceptance bands and a shared-scorecard entry.

    The synthetic pair from Spe5ShutInTests differs by 0.5 bar in pore-volume-weighted pressure,
    33% in oil rate, 20% in GOR and 0.1 in water cut, and ResSim stops one report later.
    """

    INTERVAL = Spe5ShutInTests.INTERVAL
    setUp = Spe5ShutInTests.setUp
    ressim_report = staticmethod(Spe5ShutInTests.ressim_report)
    ACCEPTANCE = {
        "summary": {"producer_oil_relative": 0.5, "producer_gor_relative": 0.25,
                    "pv_mean_p_bar": 0.6, "producer_water_cut": 0.2},
        "stop_reports": 1,
        "same_stop_reason": True,
    }

    def manifest(self, cases=(), **entry):
        """A scored entry gets the complete ACCEPTANCE unless the test passes its own;
        `acceptance=None` leaves the block out."""
        if entry.get("scored") and "acceptance" not in entry:
            entry["acceptance"] = self.ACCEPTANCE
        if entry.get("acceptance", ...) is None:
            del entry["acceptance"]
        diagnostic = {"case": "spe5_shut_in", "reference": str(self.reference_path),
                      "format": "spe5-shut-in-v1", **entry}
        (self.dir / "trajectory_cases.json").write_text(json.dumps({
            "cases": list(cases), "diagnostics": [diagnostic]}))

    def run_main(self, *options, case=("--case", "spe5_shut_in")):
        self.reference_path.write_text(json.dumps(self.reference))
        (self.dir / "spe5_shut_in.comp.json").write_text(json.dumps(self.record))
        argv = ["compare_small_direct.py", "--ressim-dir", str(self.dir),
                "--comp-reference-dir", str(self.dir), *case, *options]
        with patch("sys.argv", argv), redirect_stdout(StringIO()) as output:
            status = main()
        return status, output.getvalue()

    def acceptance(self, summary=None, **bands):
        """ACCEPTANCE with some bands replaced."""
        return {**self.ACCEPTANCE, "summary": {**self.ACCEPTANCE["summary"], **(summary or {})},
                **bands}

    def test_acceptance_bands_are_printed_beside_the_measured_values(self):
        self.manifest(scored=True)
        status, output = self.run_main()
        self.assertEqual(status, 0, output)
        self.assertIn("spe5_shut_in pv_mean_p_bar: 0.5 bar, band 0.6 bar", output)
        self.assertIn("spe5_shut_in stop reports apart: 1, band 1", output)
        self.assertIn("spe5_shut_in stop days apart: ", output)
        self.assertIn("acceptance check: OK", output)

    def test_a_value_outside_its_band_fails(self):
        cases = {
            "pressure": (self.acceptance({"pv_mean_p_bar": 0.4}), "pv_mean_p_bar: 0.5 bar, band 0.4 bar"),
            "oil": (self.acceptance({"producer_oil_relative": 0.3}), "producer_oil_relative"),
            "stop": (self.acceptance(stop_reports=0), "stop reports apart: 1, band 0"),
        }
        for name, (acceptance, text) in cases.items():
            with self.subTest(name):
                self.manifest(scored=True, acceptance=acceptance)
                status, output = self.run_main()
                self.assertEqual(status, 1, output)
                self.assertIn(f"OUTSIDE BAND: spe5_shut_in {text}", output)
                self.assertIn("acceptance check: FAILED", output)

    def test_an_incomplete_acceptance_block_is_refused_before_any_check(self):
        """Codex on #184: a block reduced to a comment printed `acceptance check: OK`."""
        partial = dict(self.ACCEPTANCE["summary"])
        del partial["pv_mean_p_bar"]
        cases = {
            "missing": (None, "block is missing"),
            "comment only": ({"$comment": "bands go here"}, "`summary` must band exactly"),
            "summary key missing": (self.acceptance() | {"summary": partial}, "`summary` must band exactly"),
            "unknown summary key": (self.acceptance({"no_such_metric": 1.0}), "`summary` must band exactly"),
            "unknown key": (self.acceptance(stop_days=5.07), "unknown key(s) stop_days"),
            "negative band": (self.acceptance({"pv_mean_p_bar": -0.1}), "`summary.pv_mean_p_bar`"),
            "text band": (self.acceptance({"pv_mean_p_bar": "0.3"}), "`summary.pv_mean_p_bar`"),
            "no stop band": ({k: v for k, v in self.ACCEPTANCE.items() if k != "stop_reports"},
                             "`stop_reports`"),
            "fractional stop band": (self.acceptance(stop_reports=1.5), "`stop_reports`"),
            "no reason band": (self.acceptance(same_stop_reason=False), "`same_stop_reason` must be true"),
        }
        for name, (acceptance, text) in cases.items():
            for options in ((), ("--check",), ("--write-scorecard", "--provenance-command", "t")):
                with self.subTest(name, options=options):
                    self.manifest(scored=True, acceptance=acceptance)
                    card = self.dir / "card.json"
                    card.unlink(missing_ok=True)
                    scorecard = ("--scorecard", str(card)) if options else ()
                    with self.assertRaises(SystemExit) as raised:
                        self.run_main(*scorecard, *options)
                    self.assertIn(text, str(raised.exception))
                    self.assertFalse(card.exists())

    def test_a_breach_is_never_written_as_a_baseline(self):
        card_path = self.dir / "card.json"
        self.manifest(scored=True, acceptance=self.acceptance({"pv_mean_p_bar": 0.4}))
        status, output = self.run_main("--scorecard", str(card_path), "--write-scorecard",
                                       "--provenance-command", "t")
        self.assertEqual(status, 1, output)
        self.assertFalse(card_path.exists())

    def test_a_different_stop_condition_fails_the_band(self):
        self.record["reports"][4]["surface"].update(water_cut=0.7, gas_liquid_ratio=310.0)
        self.record["stop"]["reason"] = "gor"
        self.manifest(scored=True)
        status, output = self.run_main()
        self.assertEqual(status, 1, output)
        self.assertIn("fire on different conditions", output)

    def test_no_trajectory_fails_a_summary_band(self):
        self.record["reports"] = [self.ressim_report(0.5 * self.INTERVAL, 0.82, scheduled=False)]
        self.record["stop"] = {"day": 0.5 * self.INTERVAL, "reason": "watercut"}
        self.manifest(scored=True)
        status, output = self.run_main()
        self.assertEqual(status, 1, output)
        self.assertIn("pv_mean_p_bar: not measured", output)

    def test_a_scored_diagnostic_merges_into_and_is_checked_by_the_shared_scorecard(self):
        card_path = self.dir / "card.json"
        card_path.write_text(json.dumps({
            "provenance": {"commit": "x", "dirty": False, "date": "d", "flow": None},
            "cases": {"other": {"flow": {"substeps": None, "newton": None}, "pairs": {},
                                "runs": {"comp": {"metrics": {"p": 0.1}, "warnings": 0,
                                                  "wall_ms": 1.0}}}},
        }))
        self.manifest(scored=True)
        status, output = self.run_main("--scorecard", str(card_path), "--write-scorecard",
                                       "--provenance-command", "test")
        self.assertEqual(status, 0, output)
        card = json.loads(card_path.read_text())
        self.assertEqual(set(card["cases"]), {"other", "spe5_shut_in"})
        metrics = card["cases"]["spe5_shut_in"]["runs"]["comp"]["metrics"]
        self.assertAlmostEqual(metrics["summary.pv_mean_p_bar"], 0.5, places=12)
        self.assertAlmostEqual(metrics["summary.producer_water_cut"], 0.1, places=12)
        self.assertEqual((metrics["stop.reports"], metrics["stop.reason_differs"]), (1, 0))

        status, output = self.run_main("--scorecard", str(card_path), "--check")
        self.assertEqual(status, 0, output)
        self.assertIn("not measured in this invocation, kept: other", output)
        # The header names the checked case's own baseline, not the last write's.
        self.assertIn(f"baselines measured at {card['cases']['spe5_shut_in']['measured']['commit']}",
                      output)

        for report in self.record["reports"]:
            report["pv_average_pressure_bar"] = 100.0  # 1.0 bar from the reference's 99
        status, output = self.run_main("--scorecard", str(card_path), "--check")
        self.assertEqual(status, 1, output)
        # Both gates report: the acceptance band and the ratchet.
        self.assertIn("OUTSIDE BAND: spe5_shut_in pv_mean_p_bar: 1 bar, band 0.6 bar", output)
        self.assertIn("REGRESSION: spe5_shut_in/comp summary.pv_mean_p_bar", output)

    def test_an_explicit_check_requires_the_scored_row_and_its_metrics(self):
        """Codex on #184: with the row removed, `--check` called it ungated and exited 0."""
        card_path = self.dir / "card.json"
        self.manifest(scored=True)
        self.run_main("--scorecard", str(card_path), "--write-scorecard", "--provenance-command", "t")
        card = json.loads(card_path.read_text())

        without_row = {**card, "cases": {}}
        card_path.write_text(json.dumps(without_row))
        status, output = self.run_main("--scorecard", str(card_path), "--check")
        self.assertEqual(status, 1, output)
        self.assertIn("REGRESSION: spe5_shut_in: not in the scorecard", output)

        for metric in ("summary.producer_water_cut", "stop.reports"):
            with self.subTest(metric):
                thinned = json.loads(json.dumps(card))
                del thinned["cases"]["spe5_shut_in"]["runs"]["comp"]["metrics"][metric]
                card_path.write_text(json.dumps(thinned))
                status, output = self.run_main("--scorecard", str(card_path), "--check")
                self.assertEqual(status, 1, output)
                self.assertIn(f"REGRESSION: spe5_shut_in/comp {metric}: measured but has no "
                              "scorecard baseline", output)

    def test_a_non_finite_value_never_passes_the_ratchet(self):
        """Codex on #184: a 1e309 baseline (read as infinity) let a 10 bar regression pass."""
        card_path = self.dir / "card.json"
        self.manifest(scored=True)
        self.run_main("--scorecard", str(card_path), "--write-scorecard", "--provenance-command", "t")
        written = card_path.read_text()
        for name, value in (("1e309", "1e309"), ("Infinity", "Infinity"), ("NaN", "NaN"),
                            ("text", '"0.5"')):
            with self.subTest(name):
                card = json.loads(written)
                metrics = card["cases"]["spe5_shut_in"]["runs"]["comp"]["metrics"]
                metrics["summary.pv_mean_p_bar"] = "SENTINEL"
                card_path.write_text(json.dumps(card).replace('"SENTINEL"', value))
                status, output = self.run_main("--scorecard", str(card_path), "--check")
                self.assertEqual(status, 1, output)
                self.assertIn("REGRESSION: spe5_shut_in/comp summary.pv_mean_p_bar: scorecard value",
                              output)
                self.assertIn("is not a finite number", output)

    def test_a_non_finite_measurement_is_never_written(self):
        """Codex on #184: a 1e309 Newton count passed the bands and was written as the baseline,
        after which the unmodified replay failed its check."""
        card_path = self.dir / "card.json"
        for report in self.record["reports"]:
            report.update(substeps=1, newton=5)
        self.manifest(scored=True)
        self.run_main("--scorecard", str(card_path), "--write-scorecard", "--provenance-command", "t")
        before = card_path.read_text()
        self.assertIn('"newton": 20', before)  # four reports in the window
        record = json.loads(json.dumps(self.record))
        for name, value in (("1e309", 1e309), ("NaN", float("nan"))):
            with self.subTest(name):
                self.record = json.loads(json.dumps(record))
                self.record["reports"][0]["newton"] = value
                status, output = self.run_main("--scorecard", str(card_path), "--write-scorecard",
                                               "--provenance-command", "t")
                self.assertEqual(status, 1, output)
                self.assertIn("scorecard not written", output)
                self.assertIn("spe5_shut_in/comp newton:", output)
                self.assertEqual(card_path.read_text(), before)
        self.record = record
        status, output = self.run_main("--scorecard", str(card_path), "--check")
        self.assertEqual(status, 0, output)

    def test_the_stop_is_ratcheted_exactly(self):
        card_path = self.dir / "card.json"
        self.manifest(scored=True)
        self.run_main("--scorecard", str(card_path), "--write-scorecard", "--provenance-command", "t")
        # ResSim now stops with JutulDarcy, at report four: an improvement, not a regression.
        self.record["reports"] = self.record["reports"][:4]
        self.record["reports"][3]["surface"]["water_cut"] = 0.81
        self.record["stop"] = {"day": 4 * self.INTERVAL, "reason": "watercut"}
        status, output = self.run_main("--scorecard", str(card_path), "--check")
        self.assertEqual(status, 0, output)
        self.assertIn("improved: spe5_shut_in/comp stop.reports", output)

    def test_a_complete_run_does_not_require_the_scored_diagnostic(self):
        reference = self.dir / "tiny_reference.json"
        reference.write_text(json.dumps({
            "schema": "ressim-compositional-reference/1",
            "report_steps": [{"pressure": [100.0], "sgas": [0.2], "zmf1": [1.0]}],
            "summary": {"TIME": [1.0]},
        }))
        (self.dir / "tiny.comp.json").write_text(json.dumps({
            "case": "tiny", "run": "comp", "wall_ms": 1.0, "warnings": [],
            "reports": [{"t": 1.0, "p": [100.0], "sw": [0.0], "sg": [0.2], "z": [[1.0]]}],
        }))
        self.manifest(cases=[{"case": "tiny", "reference": str(reference)}], scored=True)
        card_path = self.dir / "card.json"
        self.run_main("--scorecard", str(card_path), "--write-scorecard", "--provenance-command", "t")
        status, output = self.run_main("--scorecard", str(card_path), "--write-scorecard",
                                       "--provenance-command", "t", case=())
        self.assertEqual(status, 0, output)
        status, output = self.run_main("--scorecard", str(card_path), "--check", case=())
        self.assertEqual(status, 0, output)
        self.assertIn("not measured in this invocation, kept: spe5_shut_in", output)
        # A graded case is still required.
        card = json.loads(card_path.read_text())
        card["cases"]["gone"] = card["cases"]["tiny"]
        card_path.write_text(json.dumps(card))
        with self.assertRaisesRegex(SystemExit, r"incomplete compositional coverage: missing gone"):
            self.run_main("--scorecard", str(card_path), "--check", case=())

    def test_demoting_a_graded_case_to_an_unscored_diagnostic_fails_coverage(self):
        """Codex on #184: the exemption covered every diagnostic, so listing a graded case as a
        plain diagnostic dropped it from a complete run without a word."""
        reference = self.dir / "tiny_reference.json"
        reference.write_text(json.dumps({
            "schema": "ressim-compositional-reference/1",
            "report_steps": [{"pressure": [100.0], "sgas": [0.2], "zmf1": [1.0]}],
            "summary": {"TIME": [1.0]},
        }))
        (self.dir / "tiny.comp.json").write_text(json.dumps({
            "case": "tiny", "run": "comp", "wall_ms": 1.0, "warnings": [],
            "reports": [{"t": 1.0, "p": [100.0], "sw": [0.0], "sg": [0.2], "z": [[1.0]]}],
        }))
        self.manifest(cases=[{"case": "tiny", "reference": str(reference)}])
        card_path = self.dir / "card.json"
        self.run_main("--scorecard", str(card_path), "--write-scorecard", "--provenance-command", "t",
                      case=())
        card = json.loads(card_path.read_text())
        card["cases"]["spe5_shut_in"] = card["cases"]["tiny"]  # graded earlier, now a diagnostic
        card_path.write_text(json.dumps(card))
        with self.assertRaisesRegex(SystemExit, r"incomplete compositional coverage: missing spe5_shut_in"):
            self.run_main("--scorecard", str(card_path), "--check", case=())
        # Codex on #184: a quoted flag is truthy in Python and exempted the case.
        for flag in ("false", "true", 1, None):
            with self.subTest(scored=flag):
                self.manifest(cases=[{"case": "tiny", "reference": str(reference)}], scored=flag,
                              acceptance=None)
                with self.assertRaisesRegex(SystemExit, r"spe5_shut_in: `scored` must be true or false"):
                    self.run_main("--scorecard", str(card_path), "--check", case=())

    def test_a_scored_diagnostic_cannot_prune_the_scorecard(self):
        self.manifest(scored=True)
        with self.assertRaisesRegex(SystemExit, r"--prune-scorecard"):
            self.run_main("--scorecard", str(self.dir / "card.json"), "--write-scorecard",
                          "--prune-scorecard")


@unittest.skipIf(comp_record_cumulatives is None, "requires Flow's numpy environment")
class CumulativeReportTests(unittest.TestCase):
    def test_only_the_final_report_is_read(self):
        run = {
            "reports": [
                {"surface": {"cumulative_liquid_m3": 9.0, "cumulative_vapour_m3": 99.0}},
                {"p": [100.0]},
            ]
        }
        self.assertEqual(comp_record_cumulatives(run), {})

    def test_final_report_carries_the_cumulatives(self):
        run = {
            "reports": [
                {"surface": {"cumulative_liquid_m3": 9.0, "cumulative_vapour_m3": 99.0}},
                {"surface": {"cumulative_liquid_m3": 10.0, "cumulative_vapour_m3": 100.0}},
            ]
        }
        self.assertEqual(
            comp_record_cumulatives(run),
            {"FOPT": 10.0, "FGPT": 100.0},
        )


@unittest.skipIf(merge_scorecard is None, "requires Flow's numpy environment")
class ScorecardMergeTests(unittest.TestCase):
    def old_provenance(self):
        return {
            "commit": "abc1234",
            "dirty": False,
            "date": "2026-01-01",
            "flow": "flow 2026.04",
            "command": "bash scripts/validate-cross-solver.sh --update",
        }

    def new_provenance(self):
        return {
            "commit": "def5678",
            "dirty": False,
            "date": "2026-01-02",
            "flow": "flow 2026.04",
            "command": "bash scripts/validate-compositional.sh update-scorecard",
            "cases": ["new"],
        }

    def test_preserved_case_inherits_legacy_provenance(self):
        existing = {
            "provenance": self.old_provenance(),
            "cases": {"old": {"flow": {}, "runs": {}, "pairs": {}}},
        }
        measured = {"new": {"flow": {}, "runs": {}, "pairs": {}, "measured": self.new_provenance()}}
        card, kept = merge_scorecard(existing, measured, self.new_provenance(), prune=False)
        self.assertEqual(kept, 1)
        self.assertEqual(card["cases"]["old"]["measured"], self.old_provenance())
        self.assertEqual(card["cases"]["new"]["measured"]["commit"], "def5678")
        self.assertEqual(card["provenance"]["cases"], ["new"])

    def test_existing_per_case_provenance_wins(self):
        existing = {
            "provenance": self.old_provenance(),
            "cases": {"old": {"measured": {"commit": "earlier"}}},
        }
        card, _ = merge_scorecard(existing, {}, self.new_provenance(), prune=False)
        self.assertEqual(card["cases"]["old"]["measured"], {"commit": "earlier"})

    def test_prune_drops_preserved_cases(self):
        existing = {
            "provenance": self.old_provenance(),
            "cases": {"old": {"flow": {}, "runs": {}, "pairs": {}}},
        }
        card, kept = merge_scorecard(existing, {}, self.new_provenance(), prune=True)
        self.assertEqual(kept, 0)
        self.assertNotIn("old", card["cases"])


@unittest.skipIf(coverage_error is None, "requires Flow's numpy environment")
class CoverageTests(unittest.TestCase):
    def test_empty_family_is_rejected(self):
        error = coverage_error({}, set(), "compositional", partial=False)
        self.assertIn("no compositional cases", error)

    def test_missing_case_is_rejected(self):
        error = coverage_error({"1d_comp": {}}, {"1d_comp", "injection"}, "compositional", partial=False)
        self.assertIn("injection", error)
        self.assertIn("--case", error)

    def test_complete_run_passes(self):
        self.assertIsNone(coverage_error({"a": {}}, {"a"}, "compositional", partial=False))

    def test_partial_run_is_allowed(self):
        self.assertIsNone(coverage_error({}, {"a", "b"}, "compositional", partial=True))

    def test_family_comes_from_run_ids(self):
        self.assertEqual(case_family({"runs": {"comp": {}}}), "compositional")
        self.assertEqual(case_family({"runs": {"sparse": {}, "dense": {}}}), "black-oil")


@unittest.skipIf(scorecard_metrics is None, "requires Flow's numpy environment")
class WorkRatioTests(unittest.TestCase):
    def entry(self, run_newton):
        return {
            "flow": {"conv": {"substeps": 20, "newton": 50, "retries": 0, "retry_newton": 0}},
            "runs": {
                "sparse": {
                    "vs_flow": {
                        "worst": {"p": 0.1, "sw": 0.0, "sg": 0.0},
                        "final": {"p": 0.1, "sw": 0.0, "sg": 0.0},
                    },
                    "cum_rel_vs_flow": {},
                    "conv": {"substeps": 20, "newton": run_newton, "retries": 0, "retry_newton": 0},
                    "warnings": [],
                    "wall_ms": 1.0,
                }
            },
            "pairs": {},
        }

    def test_fim_newton_ratio_is_recorded(self):
        metrics = scorecard_metrics(self.entry(60))["runs"]["sparse"]["metrics"]
        self.assertAlmostEqual(metrics["newton_ratio"], 1.2)

    def test_impes_without_a_newton_count_omits_the_ratio(self):
        metrics = scorecard_metrics(self.entry(None))["runs"]["sparse"]["metrics"]
        self.assertNotIn("newton_ratio", metrics)


@unittest.skipIf(run_flow is None, "requires Flow's numpy environment")
class FlowCacheTests(unittest.TestCase):
    """A cached Flow run is reused only for the same deck run by the same Flow version (#166)."""

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        root = Path(self.tmp.name)
        (root / "decks" / "case-a").mkdir(parents=True)
        (root / "decks" / "case-a" / "CASE.DATA").write_text("-- Run with: flow CASE.DATA\nRUNSPEC\n")
        self.roots = [root / "decks"]
        self.out = root / "flow" / "case-a"
        flow_version.cache_clear()

    def tearDown(self):
        flow_version.cache_clear()
        self.tmp.cleanup()

    def run_with(self, version, infostep="", fail=False, version_rc=0):
        calls = []

        def fake_run(argv, **kwargs):
            if argv[:2] == ["flow", "--version"]:
                return SimpleNamespace(returncode=version_rc, stdout=f"{version}\n", stderr="")
            calls.append(argv)
            out = Path(next(a for a in argv if a.startswith("--output-dir=")).split("=", 1)[1])
            (out / "CASE.INFOSTEP").write_text(infostep)
            if fail:
                raise subprocess.CalledProcessError(1, argv)
            return SimpleNamespace(returncode=0, stdout="", stderr="")

        flow_version.cache_clear()
        with patch("compare_small_direct.subprocess.run", side_effect=fake_run):
            wall = run_flow("case-a", self.out, self.roots)
        return wall, calls

    def test_same_deck_and_version_reuses_the_run(self):
        self.run_with("flow 2026.10")
        wall, calls = self.run_with("flow 2026.10")
        self.assertIsNone(wall)
        self.assertEqual(calls, [])

    def test_a_new_flow_version_reruns_the_deck(self):
        self.run_with("flow 2026.04")
        wall, calls = self.run_with("flow 2026.10")
        self.assertIsNotNone(wall)
        self.assertEqual(len(calls), 1)

    def test_a_failed_rerun_leaves_the_cached_run_and_its_stamp_alone(self):
        # #166 review: Flow wrote a modified deck's output, then failed. The old stamp still
        # matched the original deck, so restoring it reused the modified output.
        self.run_with("flow 2026.10", infostep="original")
        deck = self.roots[0] / "case-a" / "CASE.DATA"
        original = deck.read_text()
        deck.write_text(original + "-- modified\n")
        with self.assertRaises(subprocess.CalledProcessError):
            self.run_with("flow 2026.10", infostep="modified", fail=True)
        self.assertEqual((self.out / "CASE.INFOSTEP").read_text(), "original")
        self.assertEqual(sorted(p.name for p in self.out.parent.iterdir() if p.is_dir()), ["case-a"])

        deck.write_text(original)
        wall, calls = self.run_with("flow 2026.10")
        self.assertIsNone(wall)
        self.assertEqual(calls, [])
        self.assertEqual((self.out / "CASE.INFOSTEP").read_text(), "original")

    def test_a_rerun_cannot_replace_the_run_while_it_is_read(self):
        # #166 review: the reader checked the stamp, a rerun of a modified deck replaced the
        # directory, and the rest of the read came from the other run.
        self.run_with("flow 2026.10", infostep="original")
        deck = self.roots[0] / "case-a" / "CASE.DATA"
        state = {}

        def fields(out):
            deck.write_text(deck.read_text() + "-- porosity 0.30\n")
            state["thread"] = threading.Thread(
                target=self.run_with, args=("flow 2026.10",), kwargs={"infostep": "modified"})
            state["thread"].start()
            state["thread"].join(timeout=0.5)
            state["blocked"] = state["thread"].is_alive()
            return []

        with patch("compare_small_direct.flow_fields", side_effect=fields), \
                patch("compare_small_direct.flow_cumulatives", return_value={}), \
                patch("compare_small_direct.flow_convergence",
                      side_effect=lambda out: (out / "CASE.INFOSTEP").read_text()):
            flow = read_flow_run("case-a", self.out, self.roots)
        state["thread"].join(timeout=10)

        self.assertTrue(state["blocked"])
        self.assertEqual(flow["conv"], "original")
        self.assertEqual((self.out / "CASE.INFOSTEP").read_text(), "modified")

    def test_a_cache_lookup_during_a_rerun_swap_waits_for_the_new_run(self):
        # #166 review: a rerun had removed the old run and not yet renamed the new one in. The
        # unlocked lookup found no run there (and reran Flow) or a run without its stamp
        # (FileNotFoundError on deck.sha).
        self.run_with("flow 2026.04", infostep="old")
        calls, gap = [], {}
        remove = shutil.rmtree

        def fake_run(argv, **kwargs):
            if argv[:2] == ["flow", "--version"]:
                return SimpleNamespace(returncode=0, stdout="flow 2026.10\n", stderr="")
            calls.append(argv)
            out = Path(next(a for a in argv if a.startswith("--output-dir=")).split("=", 1)[1])
            (out / "CASE.INFOSTEP").write_text("new")
            return SimpleNamespace(returncode=0, stdout="", stderr="")

        def lookup():
            gap["wall"] = run_flow("case-a", self.out, self.roots)

        def rmtree(path, *args, **kwargs):
            remove(path, *args, **kwargs)
            if Path(path) == self.out and "thread" not in gap:
                # The old run is gone and the new one is not yet in place.
                gap["thread"] = threading.Thread(target=lookup)
                gap["thread"].start()
                gap["thread"].join(timeout=0.5)
                gap["blocked"] = gap["thread"].is_alive()

        flow_version.cache_clear()
        with patch("compare_small_direct.subprocess.run", side_effect=fake_run), \
                patch("compare_small_direct.shutil.rmtree", side_effect=rmtree):
            self.assertIsNotNone(run_flow("case-a", self.out, self.roots))
            gap["thread"].join(timeout=10)

        self.assertTrue(gap["blocked"])
        self.assertIsNone(gap.get("wall", "the lookup raised"))
        self.assertEqual(len(calls), 1)
        self.assertEqual((self.out / "CASE.INFOSTEP").read_text(), "new")

    def test_a_run_replaced_before_it_is_read_is_refused(self):
        self.run_with("flow 2026.10", infostep="original")
        (self.out / "deck.sha").write_text("another deck\nflow 2026.10\n")
        with self.assertRaisesRegex(SystemExit, "replaced by a run of another deck"):
            read_flow_run("case-a", self.out, self.roots)

    def test_a_rerun_replaces_the_previous_output_entirely(self):
        self.run_with("flow 2026.04", infostep="old")
        (self.out / "STALE.RSM").write_text("from an earlier deck")
        self.run_with("flow 2026.10", infostep="new")
        self.assertEqual((self.out / "CASE.INFOSTEP").read_text(), "new")
        self.assertFalse((self.out / "STALE.RSM").exists())

    def test_a_flow_that_cannot_report_its_version_is_never_stamped(self):
        for version, rc in (("Error: unknown option", 2), ("", 0)):
            with self.subTest(version=version, rc=rc):
                with self.assertRaises(SystemExit) as raised:
                    self.run_with(version, version_rc=rc)
                self.assertIn("flow --version", str(raised.exception))
                self.assertFalse(self.out.exists())

    def test_no_flow_on_path_is_an_error_not_a_none_stamp(self):
        flow_version.cache_clear()
        with patch("compare_small_direct.subprocess.run", side_effect=FileNotFoundError):
            with self.assertRaises(SystemExit):
                run_flow("case-a", self.out, self.roots)
        self.assertFalse(self.out.exists())

    def test_a_deck_only_stamp_from_before_the_fix_reruns(self):
        self.run_with("flow 2026.10")
        stamp = self.out / "deck.sha"
        stamp.write_text(stamp.read_text().splitlines()[0] + "\n")
        wall, calls = self.run_with("flow 2026.10")
        self.assertIsNotNone(wall)
        self.assertEqual(len(calls), 1)



@unittest.skipIf(main is None, "requires Flow's numpy environment")
class ScorecardProvenanceTests(unittest.TestCase):
    """The scorecard's `flow` is the black-oil Flow; only a black-oil write asks for it (#166)."""

    def broken_flow(self):
        return patch("compare_small_direct.flow_version", side_effect=SystemExit("`flow --version` failed"))

    def test_a_compositional_write_never_queries_flow(self):
        with self.broken_flow():
            prov = provenance("bash scripts/validate-compositional.sh update-scorecard", black_oil=False)
        self.assertIsNone(prov["flow"])

    def test_a_black_oil_write_still_requires_a_working_flow(self):
        with self.broken_flow(), self.assertRaisesRegex(SystemExit, "flow --version"):
            provenance("bash scripts/validate-cross-solver.sh --update", black_oil=True)

    def test_a_preserved_row_keeps_its_own_flow_after_another_family_is_written(self):
        """Codex on #184: after a compositional write the top-level provenance has no Flow, and
        the Flow-change note on a black-oil row said `measured with None`."""
        black_oil_prov = {"commit": "abc1234", "dirty": False, "date": "2026-11-30",
                          "flow": "flow 2026.10", "command": "bash scripts/validate-cross-solver.sh --update"}
        comp_prov = {"commit": "def5678", "dirty": False, "date": "2026-12-05", "flow": None,
                     "command": "bash scripts/validate-compositional.sh update-scorecard-spe5"}
        row = {"flow": {"substeps": 10, "newton": 20}, "pairs": {},
               "runs": {"sparse": {"metrics": {"p": 0.1}, "warnings": 0, "wall_ms": 1.0}},
               "measured": black_oil_prov}
        comp_row = {"flow": {"substeps": None, "newton": None}, "pairs": {},
                    "runs": {"comp": {"metrics": {}, "warnings": 0, "wall_ms": 1.0}},
                    "measured": comp_prov}
        card, kept = merge_scorecard({"provenance": black_oil_prov, "cases": {"bo": row}},
                                     {"spe5_shut_in": comp_row}, comp_prov, prune=False)
        self.assertEqual((kept, card["provenance"]["commit"]), (1, "def5678"))

        run = {"solver": "impes", "warnings": [], "wall_ms": 1.0, "cum_rel_vs_flow": {},
               "conv": {"substeps": 10, "newton": None},
               "vs_flow": {"worst": {"p": 0.1}, "final": {"p": 0.1}}}
        report = {"bo": {"flow": {"conv": {"substeps": 11, "newton": 20}}, "pairs": {},
                         "runs": {"sparse": run}}}
        with patch("compare_small_direct.flow_version", return_value="flow 2026.10"):
            _, _, notes = check(report, card)
        self.assertIn("bo: Flow itself changed ({'substeps': 11, 'newton': 20} vs "
                      "{'substeps': 10, 'newton': 20}); scorecard was measured with flow 2026.10", notes)
        self.assertEqual(measured_text(card, report),
                         "baselines measured at abc1234, 2026-11-30, flow 2026.10")


if __name__ == "__main__":
    unittest.main()
