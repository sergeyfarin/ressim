#!/usr/bin/env python3
"""#216: native = production worker, on exactly the records being judged.

`run_native.py` writes `records/native.json` even when it finds a difference, so that the
difference can be read. `judge.py` therefore re-checks parity itself, on the two files it is about
to judge, and refuses to write tables when they differ. Both use `record_mismatches` below.

`same` is copied verbatim from crates/ressim-py/parity/compare_native.py, which imports the
compiled `ressim` module; `check_same_copy` fails when the two drift apart.
"""
from __future__ import annotations

from pathlib import Path

HERE = Path(__file__).resolve().parent
COMPARE_NATIVE = HERE.parents[1] / "crates" / "ressim-py" / "parity" / "compare_native.py"
STATE_KEYS = ("stepIndex", "time", "pressure", "satWater", "producerFlowingBhp", "solverWarning",
              "rateHistoryDelta")


def same(a, b) -> bool:
    """Bit-identical, with JSON's spelling of non-finite numbers: wasm's NaN arrives as null."""
    if isinstance(a, float) and a != a:
        return b is None or (isinstance(b, float) and b != b)
    if isinstance(a, float) and isinstance(b, (int, float)) and not isinstance(b, bool):
        return a == float(b)
    if isinstance(a, dict) and isinstance(b, dict):
        return a.keys() == b.keys() and all(same(a[k], b[k]) for k in a)
    if isinstance(a, (list, tuple)) and isinstance(b, (list, tuple)):
        return len(a) == len(b) and all(same(x, y) for x, y in zip(a, b))
    return a == b


def check_same_copy() -> None:
    """Fail when this copy of `same` no longer matches the parity gate's."""
    start = "def same(a, b) -> bool:"

    def body(text: str) -> str:
        i = text.index(start)
        return text[i:text.index("\n\n\n", i)]

    if body(COMPARE_NATIVE.read_text()) != body(Path(__file__).read_text()):
        raise SystemExit("parity_records.py's copy of same() differs from compare_native.py")


def record_mismatches(worker_runs: list[dict], native_runs: list[dict]) -> list[str]:
    """Every difference between the worker's report steps and the native replay's, run by run.

    The worker's first two snapshots are its pre-step states (the `create` and the t=0 emission);
    the rest pair one-to-one with native report steps, in order."""
    native = {r["id"]: r for r in native_runs}
    out = []
    for run in worker_runs:
        n = native.get(run["id"])
        if n is None:
            out.append(f"{run['id']}: no native replay")
            continue
        stepped = [s for s in run["states"] if s["stepIndex"] >= 0]
        if len(stepped) != len(n["states"]):
            out.append(f"{run['id']}: {len(stepped)} worker report steps, {len(n['states'])} native")
        for w, s in zip(stepped, n["states"]):
            for key in STATE_KEYS:
                if not same(s.get(key), w.get(key)):
                    out.append(f"{run['id']} step {w.get('stepIndex')} {key}")
    extra = sorted(set(native) - {r["id"] for r in worker_runs})
    out.extend(f"{i}: native replay with no worker run" for i in extra)
    return out
