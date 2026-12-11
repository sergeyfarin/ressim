"""Regression tests for the #116 SPE5 tools (stdlib only).

    python3 -I -m unittest discover -s tools/jutul/tests
"""
import contextlib
import copy
import io
import json
import math
import os
import shutil
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

TOOLS = os.path.abspath(os.path.join(os.path.dirname(__file__), ".."))
sys.path.insert(0, TOOLS)

import spe5_compare  # noqa: E402
import spe5_cross_flash_fixture as fixture_tool  # noqa: E402
import spe5_m1_points  # noqa: E402

ROOT = os.path.abspath(os.path.join(TOOLS, "..", ".."))
FIXTURE = os.path.join(ROOT, "opm", "compositional", "spe5", "cross_flash_205_216.json")


class CrossFlashMatrixTests(unittest.TestCase):
    def setUp(self):
        with open(FIXTURE) as f:
            self.points, self.ressim, self.jutul = fixture_tool.split_fixture(json.load(f))

    def test_committed_fixture_is_valid(self):
        self.assertEqual(fixture_tool.validate(self.points, self.ressim, self.jutul), [])

    def replace(self, target, source, label):
        """Replace `target` by a copy of `source` under `label`, flash outputs included."""
        points = [p for p in self.points if p["label"] != target]
        dup = copy.deepcopy(next(p for p in self.points if p["label"] == source))
        dup["label"] = label
        points.append(dup)
        ressim, jutul = dict(self.ressim), dict(self.jutul)
        for side in (ressim, jutul):
            del side[target]
            side[label] = {**copy.deepcopy(side[source]), "label": label}
        return fixture_tool.validate(points, ressim, jutul)

    def test_duplicate_under_a_new_label_is_refused(self):
        problems = self.replace("m205 c33 ressim", "m205 c32 ressim", "m205 c32 ressim (copy)")
        self.assertTrue(any("duplicates" in p for p in problems), problems)
        self.assertTrue(any("required points missing" in p for p in problems), problems)

    def test_duplicate_under_the_missing_label_is_refused(self):
        problems = self.replace("m205 c33 ressim", "m205 c32 ressim", "m205 c33 ressim")
        self.assertTrue(any("duplicates" in p for p in problems), problems)

    def test_label_not_matching_metadata_is_refused(self):
        points = copy.deepcopy(self.points)
        next(p for p in points if p["label"] == "m205 c33 ressim")["cell"] = 39
        problems = fixture_tool.validate(points, self.ressim, self.jutul)
        self.assertTrue(any("does not match its metadata" in p for p in problems), problems)

    def test_duplicate_disguised_as_the_missing_point_is_refused(self):
        """Another cell's state with metadata and label rewritten to the missing point's: only the
        swaps, which must reuse each original's p and z, can tell."""
        points = [p for p in self.points if p["label"] != "m205 c33 ressim"]
        dup = copy.deepcopy(next(p for p in self.points if p["label"] == "m205 c32 ressim"))
        dup.update(label="m205 c33 ressim", cell=33)
        points.append(dup)
        problems = fixture_tool.validate(points, self.ressim, self.jutul)
        self.assertTrue(any("p or z differs from the originals" in p for p in problems), problems)

    def test_swap_not_built_from_the_originals_is_refused(self):
        points = copy.deepcopy(self.points)
        swap = next(p for p in points if p["label"] == "m210 c39 ressim-z@jutul-p")
        swap["p_bar"] += 1e-9
        problems = fixture_tool.validate(points, self.ressim, self.jutul)
        self.assertEqual(problems, ["'m210 c39 ressim-z@jutul-p': p or z differs from the originals"])


def snapshot(month):
    cells = 147
    return {
        "time_days": 30.4375 * month,
        "pressure": [200.0 + month] * cells,
        "component_ids": ["c1", "c2"],
        "composition": [[0.25] * cells, [0.75] * cells],
        "well_surface_rates": [{"liquid_m3_per_day": -10.0 - month, "vapour_m3_per_day": -50.0,
                                "water_m3_per_day": -1.0}],
        "water": {"saturation": [0.2] * cells},
        "vapour_saturation": [0.01 * month] * cells,
        "well_bhp_bar": [100.0],
        "cumulative_well_surface_production_volumes": [{"liquid_m3": 100.0 * month,
                                                        "vapour_m3": 500.0 * month,
                                                        "water_m3": 2.0 * month}],
    }


def replay(months, stopped, cap=None):
    return {"schema": "ressim-spe5-replay/1",
            "settings": {"max_dt_days": cap},
            "stopped": stopped,
            "months": [{"month": m, "accepted_steps": 2, "failed_attempts": 0,
                        "accepted_newton": 8, "wall_s": 1.0, "balance_rel": [1e-12, -2e-12],
                        "snapshot": snapshot(m)} for m in months]}


def jutul_reports(path):
    return {m: {"mean_p_bar": 200.0 + m, "cell33_p_bar": 200.0 + m, "producer_oil_m3_day": 10.0 + m,
                "producer_gor_m3_m3": 5.0, "producer_watercut": 0.1, "cell33_sg": 0.01 * m,
                "producer_control": "orat"} for m in range(1, 241)}, None


WALL_BUDGET = {"reason": "wall budget", "month": 3, "day": 70.0,
               "month_so_far": {"calls": 1, "accepted_steps": 0}}
FAILED = {"reason": "step failed", "month": 218, "day": 6612.703, "attempts": 10,
          "failure": 'Some(StepFailure { kind: "Budget", message: "last failure was Nonlinear: '
                     'Newton did not converge in 20 iterations (scaled residual 6.39e-8)" })'}


class Spe5RecordTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.input = self.dir / "replay.json"

    def write_record(self, months, **settings):
        data = replay(months, None)
        data["settings"].update({
            "seed": "scratch", "start_day": 0.0, "max_dt_days": None, "max_attempts": 10,
            "wall_budget_s": None, "tolerance": 1e-8, "dt_memory_growth": None,
            "flash_refinement": False, "n1": False, "seed_recovery": False,
            "line_search": False, "step_damping": 1.0,
            "request": "end - now from the snapshot time, or the cap",
        })
        data["settings"].update(settings)
        self.input.write_text(json.dumps(data))
        spe5_compare.write_comp_record(self.input, self.dir)
        return json.loads((self.dir / "spe5.comp.json").read_text())

    def test_exports_monthly_grid_and_positive_producer_rates(self):
        record = self.write_record([1, 2])
        self.assertNotIn("injected", record)
        self.assertEqual(record["wall_ms"], 2000.0)
        first = record["reports"][0]
        self.assertEqual(first["sw"], [0.2] * 147)
        self.assertEqual(first["t"], 30.4375)
        self.assertEqual(first["average_pressure_bar"], 201.0)
        self.assertEqual(first["z"][0], [0.25] * 147)
        self.assertEqual(first["surface"]["liquid_rate_m3_per_day"], 11.0)
        self.assertAlmostEqual(first["surface"]["gas_liquid_ratio"], 50 / 11)
        self.assertAlmostEqual(first["surface"]["water_cut"], 1 / 12)
        self.assertEqual(first["surface"]["cumulative_water_m3"], 2.0)
        self.assertEqual(first["newton"], 8)

    def test_refuses_a_checkpoint_missing_report_or_experimental_settings(self):
        with self.assertRaisesRegex(SystemExit, "contiguous"):
            self.write_record([1, 3])
        for key, value in (("seed", "checkpoint.json"), ("n1", True), ("flash_refinement", True),
                           ("line_search", True), ("step_damping", 0.5), ("max_dt_days", 0.5),
                           ("max_attempts", 12), ("dt_memory_growth", 2.0), ("seed_recovery", True)):
            with self.subTest(key=key), self.assertRaisesRegex(SystemExit, f"default.*{key}"):
                self.write_record([1, 2], **{key: value})
        self.assertFalse((self.dir / "spe5.comp.json").exists())


class Spe5MonthTableTests(unittest.TestCase):
    """A GOR stored as null (gas with no oil, #161) prints as "—" and is compared as unbounded."""

    def run_main(self, ressim_month, reference_month):
        """`spe5_compare.main` over 240 identical months but the two edits."""
        with tempfile.TemporaryDirectory() as tmp:
            states = []
            for m in range(1, 241):
                snap = snapshot(m)
                ressim_month(m, snap["well_surface_rates"][0])
                states.append({"month": m, "snapshot": snap})
            reports = []
            for m in range(1, 241):
                report = {"day": 30.4375 * m, "mean_p_bar": 200.0 + m, "cell33_p_bar": 200.0 + m,
                          "cell33_sw": 0.2, "cell33_sg": 0.01 * m,
                          "producer_oil_m3_day": 10.0 + m, "producer_gas_m3_day": 50.0,
                          "producer_water_m3_day": 1.0, "producer_gor_m3_m3": 50.0 / (10.0 + m),
                          "producer_watercut": 0.1, "producer_control": "orat",
                          "diagnostics": {"ministeps": 1, "newton_iterations": 3}}
                reference_month(m, report)
                reports.append(report)
            ressim = Path(tmp) / "ressim.json"
            reference = Path(tmp) / "reference.json"
            ressim.write_text(json.dumps({"states": states}))
            reference.write_text(json.dumps({"reports": reports}))
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                spe5_compare.main(str(ressim), str(reference))
        return out.getvalue()

    @staticmethod
    def gas_only(months):
        def edit(m, report):
            if m in months:
                report.update(producer_oil_m3_day=0.0, producer_gor_m3_m3=None)
        return edit

    def test_gas_only_months_print(self):
        def ressim(m, rates):
            if m == 24:
                rates.update(liquid_m3_per_day=0.0, water_m3_per_day=0.0)
        text = self.run_main(ressim, self.gas_only({24, 48}))
        self.assertIn("| GOR, m³/m³ | — | — |", text)
        self.assertIn("| 48 | 1461.00 |", text)
        self.assertIn("| 0.9 / — |", text)

    def test_two_gas_only_months_agree(self):
        def ressim(m, rates):
            if m == 24:
                rates.update(liquid_m3_per_day=0.0)
        text = self.run_main(ressim, self.gas_only({24}))
        self.assertIn("| GOR, relative | 0.0% |", text)

    def test_gas_only_against_oil_only_is_a_full_gor_difference(self):
        # ResSim produces oil and no gas (GOR 0) where JutulDarcy produces gas and no oil
        # (unbounded): 100%, not the 0% that reading both nulls as zero gave.
        def ressim(m, rates):
            if m == 30:
                rates.update(vapour_m3_per_day=0.0)
        text = self.run_main(ressim, self.gas_only({30}))
        self.assertIn("| GOR, relative | 100.0% | 30 |", text)

    def test_gor_difference_rule(self):
        inf = float("inf")
        gor = spe5_compare.report_gor
        self.assertEqual(gor({"producer_gor_m3_m3": 100.0, "producer_oil_m3_day": 0.0,
                              "producer_gas_m3_day": 5.0}), 100.0)
        self.assertEqual(gor({"producer_gor_m3_m3": None, "producer_oil_m3_day": 0.0,
                              "producer_gas_m3_day": 5.0}), inf)
        self.assertIsNone(gor({"producer_gor_m3_m3": None, "producer_oil_m3_day": 0.0,
                               "producer_gas_m3_day": 0.0}))
        cases = [((inf, inf), 0.0), ((inf, 0.0), 1.0), ((None, inf), 1.0), ((None, None), 0.0),
                 ((100.0, 50.0), 0.5)]
        for (a, b), expected in cases:
            self.assertEqual(spe5_compare.difference(a, b, "gor"), expected, (a, b))
        self.assertEqual(spe5_compare.difference(3.0, 1.0, False), 2.0)


class M1PointLookupTests(unittest.TestCase):
    def test_cell_is_part_of_the_point_key(self):
        points = [
            {"tag": "cap5 switch -1e-15", "cell": 25, "z": [25]},
            {"tag": "cap5 switch -1e-15", "cell": 31, "z": [31]},
            {"tag": "cap5 iterate 20 (single side)", "cell": 25, "z": [250]},
            {"tag": "cap5 iterate 20 (single side)", "cell": 31, "z": [310]},
        ]
        self.assertEqual(
            spe5_m1_points.point_for(points, "cap5", 31, "switch -1e-15")["z"], [31]
        )
        self.assertEqual(
            spe5_m1_points.point_for(points, "cap5", 31, "iterate 20 (single side)")["z"],
            [310],
        )
        self.assertEqual(
            spe5_m1_points.point_for(points, "cap5", 25, "iterate 20 (single side)")["z"],
            [250],
        )
        self.assertIsNone(spe5_m1_points.point_for(points, "cap5", 39, "switch -1e-15"))

    def test_missing_tag_or_cell_is_none(self):
        points = [{"tag": "cap5 switch -1e-15", "cell": 25}]
        self.assertIsNone(spe5_m1_points.point_for(points, "memory", 25, "switch -1e-15"))
        self.assertIsNone(spe5_m1_points.point_for(points, "cap5", 31, "switch -1e-15"))


INTERVAL = 30.4375 / 6


def shut_in_replay(days, stop_day=None, cap=None, failed=None):
    """A `ressim-spe5-shut-in/1` replay: water cut climbs 0.1 per report."""
    reports = [{
        "day": day, "pressure": [100.0] * 49 + [110.0] * 49 + [120.0] * 49,
        "sw": [0.2] * 147, "sg": [0.1] * 147,
        "producer_oil_m3_day": 10.0, "producer_gas_m3_day": 500.0, "producer_water_m3_day": 1.0,
        "producer_gor_m3_m3": 50.0, "producer_watercut": 0.1 * (i + 1),
        "cumulative_liquid_m3": 1.0, "cumulative_vapour_m3": 2.0, "cumulative_water_m3": 3.0,
        "accepted_steps": 1, "failed_attempts": 0, "accepted_newton": 4, "wall_s": 0.5,
    } for i, day in enumerate(days)]
    stop = None
    if stop_day is not None:
        # The replay's own boundary tolerance, `INTERVAL_DAYS * 1e-9`; off it, the stop belongs
        # to the interval that ends at the next report.
        nearest = round(stop_day / INTERVAL)
        on_boundary = abs(stop_day - nearest * INTERVAL) <= INTERVAL * 1e-9
        stop = {"day": stop_day, "reason": "watercut", "producer_watercut": 0.85,
                "interval": nearest if on_boundary else math.ceil(stop_day / INTERVAL),
                "on_report_boundary": on_boundary}
    return {
        "schema": "ressim-spe5-shut-in/1",
        "settings": {"seed": "scratch", "interval_days": INTERVAL, "max_dt_days": cap,
                     "stop_at_shut_in": True, "last_day": 7305.0, "tolerance": 1e-8,
                     "max_attempts": 10},
        "reached_day": days[-1], "stopped": stop, "failed": failed,
        "peak_watercut": {"watercut": 0.1 * len(days), "day": days[-1]},
        "totals": {"accepted_steps": len(days), "failed_attempts": 0, "accepted_newton": 4,
                   "wall_s": 1.0},
        "component_ids": ["C1"], "reports": reports,
    }


class Spe5ShutInRecordTests(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory()
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.input = self.dir / "replay.json"

    def export(self, data):
        self.input.write_text(json.dumps(data))
        spe5_compare.write_shut_in_record(self.input, self.dir)
        return json.loads((self.dir / "spe5_shut_in.comp.json").read_text())

    def test_exports_the_stop_and_both_pressure_averages(self):
        record = self.export(shut_in_replay([INTERVAL, 1.5 * INTERVAL], 1.5 * INTERVAL))
        self.assertEqual(record["case"], "spe5_shut_in")
        self.assertEqual(record["stop"], {"day": 1.5 * INTERVAL, "reason": "watercut"})
        last = record["reports"][-1]
        self.assertEqual(last["t"], 1.5 * INTERVAL)
        self.assertAlmostEqual(last["average_pressure_bar"], 110.0)
        # Layers 20/30/50 ft: (100*6.096 + 110*9.144 + 120*15.24) / 30.48.
        self.assertAlmostEqual(last["pv_average_pressure_bar"],
                               (100 * 6.096 + 110 * 9.144 + 120 * 15.24) / 30.48)
        self.assertAlmostEqual(last["surface"]["water_cut"], 0.2)
        self.assertEqual(record["wall_ms"], 1000.0)
        self.assertEqual([r["scheduled"] for r in record["reports"]], [True, False])

    def test_a_stop_just_before_a_report_keeps_the_replay_flag(self):
        # 1e-5 d before report two is inside the comparator's old time tolerance there; the
        # replay's own flag, not the time, says it is the stopping step.
        day = 2 * INTERVAL - 1e-5
        replay = shut_in_replay([INTERVAL, day], day)
        self.assertFalse(replay["stopped"]["on_report_boundary"])
        record = self.export(replay)
        self.assertEqual([r["scheduled"] for r in record["reports"]], [True, False])
        on_report = self.export(shut_in_replay([INTERVAL, 2 * INTERVAL], 2 * INTERVAL))
        self.assertEqual([r["scheduled"] for r in on_report["reports"]], [True, True])

    def test_refuses_a_capped_or_failed_replay(self):
        with self.assertRaisesRegex(SystemExit, "max_dt_days"):
            self.export(shut_in_replay([INTERVAL], cap=0.5))
        with self.assertRaisesRegex(SystemExit, "failed at 3.0 d"):
            self.export(shut_in_replay([INTERVAL], failed={"day": 3.0}))
        self.assertFalse((self.dir / "spe5_shut_in.comp.json").exists())


class Spe5ShutInConvergenceTests(unittest.TestCase):
    def jutul(self, n, stop_index):
        return {"schema": "ressim-spe5-reference/1", "failed_at": None,
                "stopped": {"day": stop_index * INTERVAL, "reason": "watercut", "watercut": 0.84},
                "reports": [{"day": k * INTERVAL, "mean_p_bar": 110.0, "pv_mean_p_bar": 112.0,
                             "producer_oil_m3_day": 11.0, "producer_gor_m3_m3": 50.0,
                             "producer_watercut": 0.1 * k, "diagnostics": {"ministeps": 1}}
                            for k in range(1, n + 1)]}

    def run_tool(self, runs):
        with tempfile.TemporaryDirectory() as tmp:
            paths = []
            for i, data in enumerate(runs):
                path = os.path.join(tmp, f"r{i}.json")
                with open(path, "w") as f:
                    json.dump(data, f)
                paths.append(path)
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                spe5_compare.shut_in_convergence(paths)
            return out.getvalue()

    def test_pairs_compare_through_the_earlier_stop(self):
        days = [k * INTERVAL for k in (1, 2, 3)]
        out = self.run_tool([
            shut_in_replay(days + [3.5 * INTERVAL], 3.5 * INTERVAL),
            shut_in_replay(days, 3 * INTERVAL, cap=0.5),
            self.jutul(4, 4), self.jutul(3, 3)])
        self.assertIn("| ResSim interval | interval | each accepted step | 17.7552 | 4 "
                      "(15.2188, 20.2917] | watercut | 0.850000 |", out)
        self.assertIn("| Jutul interval | interval | each report | 20.2917 | 4 (15.2188, 20.2917] |", out)
        # ResSim interval vs Jutul interval: oil 10 vs 11 is 1/11, PV pressure 2.3 bar apart. The
        # per-step ResSim stop inside report 4's interval and Jutul's report-4 stop are the same
        # report on the rule both share, not 2.5 d apart.
        row = next(line for line in out.splitlines() if line.startswith("| ResSim interval vs Jutul interval"))
        self.assertIn("9.09%", row)
        self.assertIn("| 15.2188 |", row)
        self.assertTrue(row.endswith("| +0 |"), row)
        row = next(line for line in out.splitlines() if line.startswith("| ResSim 0.5 d vs ResSim interval"))
        self.assertTrue(row.endswith("| -1 |"), row)

    def test_a_gas_only_report_is_an_unbounded_gor_difference(self):
        # One shared report: ResSim stops on it producing gas and no oil (GOR stored as null),
        # JutulDarcy produces oil and no gas (GOR 0). The GOR column scores 100%, not "—".
        ressim = shut_in_replay([INTERVAL], INTERVAL)
        ressim["reports"][0].update(producer_oil_m3_day=0.0, producer_gor_m3_m3=None)
        jutul = self.jutul(3, 3)
        jutul["reports"][0].update(producer_gas_m3_day=0.0, producer_gor_m3_m3=0.0)
        out = self.run_tool([ressim, shut_in_replay([INTERVAL, 2 * INTERVAL], 2 * INTERVAL, cap=0.5),
                             jutul, self.jutul(3, 3)])
        row = next(line for line in out.splitlines()
                   if line.startswith("| ResSim interval vs Jutul interval"))
        self.assertEqual(row.split(" | ")[3], "100.00% (5.1)", row)
        # Two unbounded GORs agree.
        jutul["reports"][0].update(producer_oil_m3_day=0.0, producer_gas_m3_day=5.0,
                                   producer_gor_m3_m3=None)
        out = self.run_tool([ressim, shut_in_replay([INTERVAL, 2 * INTERVAL], 2 * INTERVAL, cap=0.5),
                             jutul, self.jutul(3, 3)])
        row = next(line for line in out.splitlines()
                   if line.startswith("| ResSim interval vs Jutul interval"))
        self.assertEqual(row.split(" | ")[3], "0.00% (5.1)", row)

    def test_clock_roundoff_on_a_shared_report_stop_is_that_report(self):
        for offset in (-3e-9, 3e-9):
            with self.subTest(offset=offset):
                days = [INTERVAL, 2 * INTERVAL, 3 * INTERVAL + offset]
                replay = shut_in_replay(days, days[-1])
                self.assertTrue(replay["stopped"]["on_report_boundary"])
                out = self.run_tool([replay, shut_in_replay(days, days[-1], cap=0.5),
                                     self.jutul(3, 3), self.jutul(3, 3)])
                row = next(line for line in out.splitlines()
                           if line.startswith("| ResSim interval vs Jutul interval"))
                self.assertRegex(row, r"^\| ResSim interval vs Jutul interval \| 15\.218[78] \|")
                self.assertTrue(row.endswith("| +0 |"), row)

    def test_a_first_interval_stop_is_compared_without_a_trajectory(self):
        # ResSim stops halfway to report 1: no shared report, but the stops still compare, and the
        # other pairs still print.
        out = self.run_tool([shut_in_replay([0.5 * INTERVAL], 0.5 * INTERVAL),
                             shut_in_replay([INTERVAL, 2 * INTERVAL], 2 * INTERVAL, cap=0.5),
                             self.jutul(3, 3), self.jutul(3, 3)])
        rows = {line.split(" | ")[0][2:]: line for line in out.splitlines() if " vs " in line}
        self.assertEqual(rows["ResSim interval vs Jutul interval"],
                         "| ResSim interval vs Jutul interval | — | — | — | — | — | — | -2 |")
        self.assertTrue(rows["ResSim 0.5 d vs Jutul 0.5 d"].endswith("| -1 |"))

    def test_a_run_that_never_stopped_is_named(self):
        days = [k * INTERVAL for k in (1, 2)]
        out = self.run_tool([shut_in_replay(days), shut_in_replay(days, 2 * INTERVAL, cap=0.5),
                             self.jutul(2, 2), self.jutul(2, 2)])
        self.assertIn("never", out)
        self.assertIn("a run never stopped", out)


class Spe5ShutInPeakTests(unittest.TestCase):
    def test_a_failed_run_is_skipped_in_the_peak_changes(self):
        with tempfile.TemporaryDirectory() as tmp:
            paths = []
            for i, (days, failed) in enumerate((([INTERVAL, 2 * INTERVAL], None),
                                                ([INTERVAL], {"day": 3.0}),
                                                ([INTERVAL, 2 * INTERVAL, 3 * INTERVAL], None))):
                data = shut_in_replay(days, failed=failed)
                if failed:
                    data["peak_watercut"] = None
                path = os.path.join(tmp, f"p{i}.json")
                with open(path, "w") as f:
                    json.dump(data, f)
                paths.append(path)
            out = io.StringIO()
            with contextlib.redirect_stdout(out):
                spe5_compare.shut_in_peaks(paths)
        self.assertIn("| 3.0000 |", out.getvalue())
        self.assertIn("with a peak: +0.1000;", out.getvalue())


class TimestepConvergenceTests(unittest.TestCase):
    def run_tool(self, runs, last=None):
        original = spe5_compare.reference_reports
        spe5_compare.reference_reports = jutul_reports
        try:
            with tempfile.TemporaryDirectory() as tmp:
                paths = []
                for i, data in enumerate(runs):
                    path = os.path.join(tmp, f"r{i}.json")
                    with open(path, "w") as f:
                        json.dump(data, f)
                    paths.append(path)
                out = io.StringIO()
                with contextlib.redirect_stdout(out):
                    spe5_compare.timestep_convergence(paths + ["j"] * 3, last)
                return out.getvalue()
        finally:
            spe5_compare.reference_reports = original

    def test_stop_formats(self):
        self.assertEqual(spe5_compare.format_stop(None), "no")
        self.assertEqual(spe5_compare.format_stop(WALL_BUDGET), "month 3, day 70.000: wall budget")
        self.assertEqual(spe5_compare.format_stop(FAILED),
                         "month 218, day 6612.703: step failed, 6.39e-8")

    def test_wall_budget_stop_is_reported(self):
        out = self.run_tool([replay([1, 2], WALL_BUDGET), replay([1, 2, 3], None, 5.0),
                             replay([1, 2, 3], None, 0.5)])
        self.assertIn("wall budget", out)
        self.assertIn("Worst difference over months 1–2", out)

    def test_replay_with_no_completed_report_is_inconclusive(self):
        out = self.run_tool([replay([], FAILED), replay([1, 2], None, 5.0),
                             replay([1, 2], None, 0.5)])
        self.assertIn("| none |", out)
        self.assertIn("No comparison", out)
        self.assertNotIn("Worst difference", out)

    def test_seeded_replays_compare_their_shared_months(self):
        out = self.run_tool([replay([218, 219], FAILED), replay([218, 219, 220], None, 5.0),
                             replay([217, 218, 219], None, 0.5)])
        self.assertIn("Worst difference over months 218–219", out)


def julia_available():
    """`julia +1.12`, the channel run-spe5.sh uses; CI has no Julia and skips."""
    if shutil.which("julia") is None:
        return False
    try:
        return subprocess.run(["julia", "+1.12", "--version"], capture_output=True,
                              timeout=60).returncode == 0
    except (OSError, subprocess.TimeoutExpired):
        return False


# Runs the generator's own report construction and stop on a synthetic JutulDarcy result with the
# fields `period_reports` and `corrected_surface_rates` read: report 1 produces oil and gas, report 2
# nothing, report 3 1e-12 m3/s of gas and no oil (volume fractions water, liquid, vapour).
GENERATOR_GOR_SCRIPT = r"""
include(joinpath(ARGS[1], "tools", "jutul", "spe5_reference.jl"))
rho = [1000.0, 800.0, 1.0]
fractions = [[0.0, 0.5, 0.5], [0.0, 0.5, 0.5], [0.0, 0.0, 1.0]]
mass = [-1e-3, 0.0, -1e-12 * rho[3]]
n = length(mass)
wells = (PROD = Dict(:mass_rate => mass, :Water_mass_rate => zeros(n), :wrat => zeros(n),
        :wcut => zeros(n), :control => fill(:orat, n), :bhp => fill(1e7, n)),
    time = [1.0, 2.0, 3.0] .* 86400.0)
result = (wells = wells,
    states = [Dict(:Pressure => fill(2e7, CELLS), :Saturations => repeat([0.2, 0.5, 0.3], 1, CELLS))
        for _ in 1:n],
    result = (states = [Dict(:PROD => Dict(:SurfaceWellConditions =>
            [(density = rho, volume_fractions = f)])) for f in fractions],
        reports = fill(missing, n)))
reports = period_reports(result, 0)
gor(x) = isnothing(x) ? "undefined" : isinf(x) ? "unbounded" : x
# Oil above the old 1e-14 m3/s floor: the ratio the floored rule gave, bit for bit.
floor_free = [(1e-13, 3e-10), (3.3e-4, 0.5), (1.234e-3, 7.89)]
out = Dict(
    "rule" => Dict("gas_only" => gor(producer_gor(0.0, 1e-12)),
        "no_flow" => gor(producer_gor(0.0, 0.0)),
        "oil_and_gas" => gor(producer_gor(2.0, 4.0))),
    "unchanged_above_floor" => all(producer_gor(qo, qg) == abs(qg) / max(abs(qo), 1e-14)
        for (qo, qg) in floor_free),
    "reports" => reports,
    "gor_rule" => GOR_RULE,
    "no_flow_stop" => stop_record(reports[1:2]),
    "gas_only_stop" => stop_record(reports),
)
JSON.print(stdout, out)
"""


@unittest.skipUnless(julia_available(), "requires julia +1.12 and the tools/jutul environment")
class GeneratorGorRuleTests(unittest.TestCase):
    """#161: the JutulDarcy generator reads a gas-only report as the scenario policy does."""

    @classmethod
    def setUpClass(cls):
        with tempfile.NamedTemporaryFile("w", suffix=".jl", delete=False) as f:
            f.write(GENERATOR_GOR_SCRIPT)
        try:
            run = subprocess.run(
                ["julia", "+1.12", f"--project={os.path.join(TOOLS)}", f.name, ROOT],
                cwd=ROOT, capture_output=True, text=True, timeout=600)
        finally:
            os.unlink(f.name)
        if run.returncode != 0:
            raise AssertionError(f"julia failed:\n{run.stderr}")
        cls.out = json.loads(run.stdout.strip().splitlines()[-1])

    def test_gas_only_gor_is_unbounded_and_no_flow_is_undefined(self):
        self.assertEqual(self.out["rule"], {"gas_only": "unbounded", "no_flow": "undefined",
                                            "oil_and_gas": 2.0})

    def test_the_rule_matches_the_old_floor_wherever_oil_flowed_above_it(self):
        self.assertTrue(self.out["unchanged_above_floor"])

    def test_period_reports_store_a_gas_only_gor_as_null_with_its_rates(self):
        oil_and_gas, no_flow, gas_only = self.out["reports"]
        self.assertEqual(oil_and_gas["producer_gor_m3_m3"], 1.0)
        self.assertEqual((no_flow["producer_oil_m3_day"], no_flow["producer_gas_m3_day"],
                          no_flow["producer_gor_m3_m3"]), (0.0, 0.0, None))
        # The old 1e-14 oil floor stored 1e-12 / 1e-14 = 100 m3/m3 here.
        self.assertIsNone(gas_only["producer_gor_m3_m3"])
        self.assertEqual(gas_only["producer_oil_m3_day"], 0.0)
        self.assertAlmostEqual(gas_only["producer_gas_m3_day"], 1e-12 * 86400, delta=1e-20)

    def test_a_report_with_no_flow_does_not_stop(self):
        self.assertIsNone(self.out["no_flow_stop"])

    def test_the_reference_names_its_gor_rule(self):
        # compare_small_direct.py's SPE5_GOR_RULE: it verifies a marked fixture's stop on this rule.
        self.assertEqual(self.out["gor_rule"], "zero-oil-unbounded")

    def test_a_gas_only_report_fires_the_gor_stop(self):
        # Below the limit as the old floor stored it (100 m3/m3), so it did not stop there.
        stop = self.out["gas_only_stop"]
        self.assertIsNotNone(stop, "the gas-only report did not fire a stop")
        self.assertEqual((stop["day"], stop["reason"]), (3.0, "gor"))
        self.assertIsNone(stop["gor_m3_m3"])
        self.assertEqual(stop["report"], self.out["reports"][2])

if __name__ == "__main__":
    unittest.main()
