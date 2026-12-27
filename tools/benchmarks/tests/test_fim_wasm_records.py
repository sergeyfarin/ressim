"""The FIM convergence section's linear share.

Run with `python3 -m unittest discover -s tools/benchmarks/tests`.
"""
from __future__ import annotations

import importlib.util
import json
import tempfile
import unittest
from pathlib import Path

MODULE_PATH = Path(__file__).resolve().parents[1] / "benchmarks.py"
SPEC = importlib.util.spec_from_file_location("ressim_benchmarks", MODULE_PATH)
assert SPEC and SPEC.loader
benchmarks = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(benchmarks)


class LinearShareTests(unittest.TestCase):
    def test_preconditioner_build_is_not_added_to_the_linear_time(self) -> None:
        """`fimLinearSolveMs` already contains `fimLinearPreconditionerMs` (#267)."""
        step = {
            "fimAcceptedSubsteps": 1, "fimAcceptedRungs": [], "fimRetryRungs": [],
            "fimLinearBadRetries": 0, "fimNonlinearBadRetries": 0, "fimMixedRetries": 0,
            "warning": "", "fimSolverMs": 100.0, "fimLinearSolveMs": 50.0,
            "fimLinearPreconditionerMs": 30.0,
        }
        case = benchmarks.FIM_WASM_CASES[0][0]
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "fim_wasm" / f"{benchmarks.slug(case)}.json"
            path.parent.mkdir()
            path.write_text(json.dumps({"stepRecords": [step]}))
            records = benchmarks.fim_wasm_records(Path(tmp))
        share = [r["value"] for r in records if r["metric"] == "linear_share"]
        self.assertEqual(share, [0.5])


if __name__ == "__main__":
    unittest.main()
