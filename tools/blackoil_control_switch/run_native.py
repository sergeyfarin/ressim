#!/usr/bin/env python3
"""#216: replay the worker's runs natively through ressim-py, and check native = wasm bit for bit.

`run_worker.mjs` records, for each run, the exact setter calls the production worker made. This
replays those calls through the native binding, steps the same report schedule, and writes a
record of the same shape plus native-only solver work (FIM accepted substeps, Newton iterations
and retries per report step), which the worker does not expose.

Any difference from the worker record is a native/wasm parity failure (#156 is the
compositional twin of that gate), so this exits non-zero on one rather than averaging it away.

    cargo build --manifest-path Cargo.toml -p ressim-py --release
    python3 tools/blackoil_control_switch/run_native.py [records/worker.json] [records/native.json]
"""
from __future__ import annotations

import json
import os
import shutil
import sys
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
ROOT = HERE.parents[1]
PARITY = ROOT / "crates" / "ressim-py" / "parity"


def load_ressim():
    """Import the freshly built cdylib as `ressim`, honouring CARGO_TARGET_DIR."""
    target = Path(os.environ.get("CARGO_TARGET_DIR", ROOT / "target"))
    built = target / "release" / "libressim.so"
    if not built.exists():
        sys.exit(f"{built} is missing: cargo build --manifest-path Cargo.toml -p ressim-py --release")
    # Beside the build rather than in /tmp: the module is 5 MB and /tmp is a small tmpfs here.
    module_dir = target / "ressim-216-module"
    module_dir.mkdir(exist_ok=True)
    shutil.copy(built, module_dir / "ressim.so")
    sys.path.insert(0, str(module_dir))
    sys.path.insert(1, str(PARITY))


load_ressim()
from compare_native import decode_arg, same, snake_case  # noqa: E402  the parity gate's codecs
import ressim  # noqa: E402


def fim_work(stats) -> dict | None:
    if not stats:
        return None
    accepted = stats.get("accepted_rungs") or []
    retries = stats.get("retry_rungs") or []
    return {
        "accepted_substeps": stats.get("accepted_substeps"),
        "newton_iterations": sum(r.get("newton_iterations", 0) for r in accepted)
        + sum(r.get("newton_iterations", 0) for r in retries),
        "retries": len(retries),
        "advanced_dt_days": stats.get("advanced_dt_days"),
    }


def replay(run: dict) -> dict:
    sim = ressim.Simulator(run["nx"], run["ny"], run["nz"], run["porosity"])
    for method, args in run["calls"]:
        getattr(sim, snake_case(method))(*(decode_arg(a) for a in args))
    states, seen = [], 0
    started = time.perf_counter()
    for index in range(run["steps"]):
        sim.step(run["deltaTDays"])
        history = sim.rate_history()
        producer = next((w for w in sim.wells() if not w["injector"]), None)
        fim = sim.last_fim_step_stats()
        states.append({
            "stepIndex": index,
            "time": sim.time_days(),
            "pressure": sim.pressures()[0],
            "satWater": sim.sat_water()[0],
            "producerFlowingBhp": producer.get("flowing_bhp") if producer else None,
            "solverWarning": sim.last_solver_warning(),
            "rateHistoryDelta": history[seen:],
            "fimWork": fim_work(fim),
        })
        seen = len(history)
    return {"id": run["id"], "wallMs": 1e3 * (time.perf_counter() - started), "states": states}


def main() -> int:
    src = Path(sys.argv[1]) if len(sys.argv) > 1 else HERE / "records" / "worker.json"
    dst = Path(sys.argv[2]) if len(sys.argv) > 2 else HERE / "records" / "native.json"
    worker = json.loads(src.read_text())
    out, mismatches = {"runs": []}, []
    for run in worker["runs"]:
        native = replay(run)
        out["runs"].append(native)
        # The worker's first two snapshots are its pre-step states (the `create` and the t=0
        # emission); the rest pair one-to-one with native report steps.
        stepped = [s for s in run["states"] if s["stepIndex"] >= 0]
        for w, n in zip(stepped, native["states"]):
            for key in ("time", "pressure", "satWater", "producerFlowingBhp", "solverWarning", "rateHistoryDelta"):
                if not same(n[key], w[key]):
                    mismatches.append(f"{run['id']} step {w['stepIndex']} {key}")
        if len(stepped) != len(native["states"]):
            mismatches.append(f"{run['id']}: {len(stepped)} worker steps, {len(native['states'])} native")
    dst.write_text(json.dumps(out) + "\n")
    print(f"wrote {dst}: {len(out['runs'])} runs")
    if mismatches:
        print(f"native differs from the production worker in {len(mismatches)} place(s):")
        for m in mismatches[:40]:
            print("  " + m)
        return 1
    print("native = production worker, bit for bit, on every report step of every run")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
