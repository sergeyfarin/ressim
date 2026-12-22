#!/usr/bin/env python3
"""Run the #217 study: decks, Flow, ResSim (IMPES and FIM) and the prerequisite inputs.

Every point of `ladder.json`'s kv/kh x grid level x timestep level is run on both ResSim
solvers and on Flow. The decks are generated from the same simulator the ResSim runs build
(`src/lib/ressim/src/tests/layered_kvkh_audit.rs`), never written by hand. Flow's records are
converted to the ResSim record shape by `flow_record.py`.

    python3 tools/layered_kvkh_audit/run_study.py --out /tmp/kvkh [--jobs 6]
        [--stage decks flow ressim prereq] [--kvkh 0.1] [--grid 1 2]

`KVKH_LADDER=tools/layered_kvkh_audit/ladder-z.json` runs the layers-only ladder instead
(`study_ladder.py`); its runs are keyed `-z<r>`, so give it its own `--out`.

Flow runs are skipped when their output directory already holds a finished run of the same deck
by the same Flow (the deck hash and `flow --version` are stamped beside it). ResSim records are
always rewritten with the revision, test-binary hash and the deck hash from that same binary.
The Flow converter uses the system Python's `opm.io`.
"""
from __future__ import annotations

import argparse
import concurrent.futures
import hashlib
import json
import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
REPO = HERE.parents[1]
MANIFEST = REPO / "src" / "lib" / "ressim" / "Cargo.toml"
sys.path.insert(0, str(HERE))
from study_ladder import GRID_MODE, LADDER, key  # noqa: E402


_BINARY: list[str] = []
_SCRATCH: list[Path] = []


def test_binary() -> str:
    """Build the engine's release test binary once and return its path.

    The drivers run that binary directly: concurrent `cargo test` calls would queue on cargo's
    build-directory lock instead of running in parallel.
    """
    if not _BINARY:
        result = subprocess.run(
            ["cargo", "test", "--release", "--manifest-path", str(MANIFEST), "--lib", "--no-run",
             "--message-format=json"],
            capture_output=True, text=True, check=True,
        )
        for line in result.stdout.splitlines():
            message = json.loads(line)
            if message.get("reason") == "compiler-artifact" and message.get("executable") \
                    and message["target"]["name"] == "simulator":
                _BINARY.append(message["executable"])
        if not _BINARY:
            raise SystemExit("cargo built no library test binary")
        # A snapshot, so a rebuild during a long study cannot change the binary half way.
        snapshot = _SCRATCH[0] / "ressim-tests"
        shutil.copy2(_BINARY[0], snapshot)
        _BINARY[0] = str(snapshot)
        # The revision the binary was built from, for judge.py's provenance line.
        described = subprocess.run(["git", "describe", "--always", "--dirty", "--abbrev=8"],
                                   capture_output=True, text=True, check=True, cwd=HERE).stdout.strip()
        (snapshot.parent / "REVISION").write_text(described + "\n")
    return _BINARY[0]


def cargo_driver(name: str, env: dict[str, str]) -> str:
    """Run one `#[ignore]`d driver of `tests::layered_kvkh_audit` and return its output."""
    driver_env = {**os.environ, "KVKH_GRID": GRID_MODE, **env}
    driver_env.pop("KVKH_PRODUCER_DENSITY", None)  # The density bracket uses the driver directly.
    result = subprocess.run(
        [test_binary(), "--ignored", "--nocapture", "--exact",
         f"tests::layered_kvkh_audit::{name}"],
        env=driver_env, capture_output=True, text=True,
    )
    if result.returncode != 0:
        raise SystemExit(f"{name} failed ({env}):\n{result.stdout}\n{result.stderr}")
    return result.stdout


def points(args, with_ts: bool) -> list[tuple]:
    kvkh = args.kvkh or LADDER["kvkh"]
    grid = args.grid or LADDER["grid_levels"]
    ts = args.ts if args.ts is not None else LADDER["ts_levels"]
    if with_ts:
        return [(k, r, t) for k in kvkh for r in grid for t in ts]
    return [(k, r) for k in kvkh for r in grid]


def write_decks(deck_dir: Path, deck_points) -> None:
    spec = ";".join(f"{k},{r}" for k, r in deck_points)
    cargo_driver("opm_layered_kvkh_write_decks", {
        "KVKH_DECK_DIR": str(deck_dir), "KVKH_POINTS": spec,
        "KVKH_RATE": str(LADDER["injector_rate_rm3_day"]),
    })
    print(f"decks: {spec}")


def build_stamp(binary: Path) -> dict[str, str]:
    with binary.open("rb") as stream:
        binary_sha256 = hashlib.file_digest(stream, "sha256").hexdigest()
    return {"revision": (binary.parent / "REVISION").read_text().strip(),
            "binary_sha256": binary_sha256}


def publish_record(path: Path, dest: Path, provenance: dict[str, str]) -> None:
    record = json.loads(path.read_text())
    record["provenance"] = provenance
    path.write_text(json.dumps(record) + "\n")
    path.replace(dest / path.name)


def flow_version() -> str:
    result = subprocess.run(["flow", "--version"], capture_output=True, text=True, check=True)
    versions = [line.strip() for line in result.stdout.splitlines() if line.strip().startswith("flow ")]
    if len(versions) != 1:
        raise SystemExit("expected one 'flow <version>' line from flow --version")
    return versions[0]


def run_flow(deck: Path, out: Path, max_dt: float | None, version: str) -> tuple[bool, str]:
    """Run Flow on one deck unless an identical finished run is cached; (succeeded, log line)."""
    stamp = f"{hashlib.sha256(deck.read_bytes()).hexdigest()}\n{version}\nmax_dt={max_dt}\n"
    if (out / "CASE.INFOSTEP").exists() and (out / "deck.sha").exists() \
            and (out / "deck.sha").read_text() == stamp:
        return True, f"{out.name}: cached"
    # The converted record of an earlier run must not outlive the run it came from.
    (out.parent.parent / "flow-records" / f"{out.name}.flow.json").unlink(missing_ok=True)
    if out.exists():
        shutil.rmtree(out)
    out.mkdir(parents=True)
    extra = [] if max_dt is None else [f"--solver-max-time-step-in-days={max_dt}"]
    started = time.perf_counter()
    result = subprocess.run(
        ["flow", str(deck), f"--output-dir={out}", "--threads-per-process=1",
         "--output-extra-convergence-info=steps,iterations", *extra],
        capture_output=True, text=True,
    )
    wall = time.perf_counter() - started
    (out / "flow.log").write_text(result.stdout + result.stderr)
    if result.returncode != 0:
        return False, f"{out.name}: FAILED exit {result.returncode}"
    (out / "deck.sha").write_text(stamp)
    (out / "wall_s").write_text(f"{wall:.3f}\n")
    return True, f"{out.name}: {wall:.1f} s"


def flow_stage(out: Path, args) -> None:
    version = flow_version()
    print(f"flow: {version}")
    jobs = []
    for kvkh, refine, ts in points(args, with_ts=True):
        deck = out / "decks" / key(kvkh, refine) / "CASE.DATA"
        dest = out / "flow" / f"{key(kvkh, refine)}.ts{ts}"
        jobs.append((deck, dest, LADDER["flow_max_dt_days"][str(ts)]))
    for kvkh, refine in LADDER["prerequisite_points"]:
        deck = out / "decks" / f"{key(kvkh, refine)}-equil" / "CASE.DATA"
        if deck.exists():
            jobs.append((deck, out / "flow" / f"{key(kvkh, refine)}-equil", None))
    # Largest first, so the long runs do not start last.
    jobs.sort(key=lambda job: -job[0].stat().st_size)
    failed = []
    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for ok, line in pool.map(lambda job: run_flow(*job, version), jobs):
            print(f"  {line}", flush=True)
            if not ok:
                failed.append(line)
    converted = subprocess.run(
        [sys.executable, str(HERE / "flow_record.py"), "--out", str(out)],
        capture_output=True, text=True,
    )
    print(converted.stdout.rstrip())
    if failed or converted.returncode != 0:
        raise SystemExit(f"flow stage failed: {'; '.join(failed) or converted.stderr.strip()}")


def ressim_stage(out: Path, args) -> None:
    binary = Path(test_binary())
    scratch = binary.parent
    build = build_stamp(binary)
    # Generate the decks from this very binary, even for a standalone ResSim stage.
    # Existing Flow decks may have come from a different revision or configuration.
    deck_points = points(args, with_ts=False)
    write_decks(scratch / "decks", deck_points)
    deck_hashes = {
        key(k, r): hashlib.sha256((scratch / "decks" / key(k, r) / "CASE.DATA").read_bytes()).hexdigest()
        for k, r in deck_points
    }

    dest = out / "ressim"
    dest.mkdir(exist_ok=True)
    records = scratch / "ressim"
    records.mkdir()
    rate = str(LADDER["injector_rate_rm3_day"])
    jobs = [(solver, point) for point in points(args, with_ts=True) for solver in ("fim", "impes")]
    # Finest grids and timesteps first: they take longest.
    jobs.sort(key=lambda job: -(job[1][1] ** 3 * 2 ** job[1][2]))

    def run(job):
        solver, (kvkh, refine, ts) = job
        point_key = key(kvkh, refine)
        filename = f"{point_key}.ts{ts}.{solver}.json"
        (dest / filename).unlink(missing_ok=True)
        output = cargo_driver("opm_layered_kvkh_run_ressim", {
            "KVKH_OUT": str(records), "KVKH_SOLVER": solver,
            "KVKH_POINTS": f"{kvkh},{refine},{ts}", "KVKH_RATE": rate,
        })
        publish_record(records / filename, dest, {**build, "deck_sha256": deck_hashes[point_key]})
        return output

    with concurrent.futures.ThreadPoolExecutor(args.jobs) as pool:
        for text in pool.map(run, jobs):
            for line in text.splitlines():
                if "substeps=" in line:
                    print(f"  {line}", flush=True)


def prereq_stage(out: Path) -> None:
    binary = Path(test_binary())
    build = build_stamp(binary)
    scratch = binary.parent
    decks = scratch / "prereq-decks"
    records = scratch / "prereq"
    dest = out / "prereq"
    dest.mkdir(exist_ok=True)
    prereq_points = LADDER["prerequisite_points"]
    write_decks(decks, prereq_points)
    spec = ";".join(f"{k},{r}" for k, r in prereq_points)
    cargo_driver("opm_layered_kvkh_prerequisites", {
        "KVKH_OUT": str(records), "KVKH_POINTS": spec,
        "KVKH_RATE": str(LADDER["injector_rate_rm3_day"]),
    })
    for k, r in prereq_points:
        name = key(k, r)
        study = (decks / name / "CASE.DATA").read_bytes()
        equil = (decks / f"{name}-equil" / "CASE.DATA").read_bytes()
        publish_record(records / f"{name}.prereq.json", dest, {
            **build,
            "deck_sha256": hashlib.sha256(study).hexdigest(),
            "equil_deck_sha256": hashlib.sha256(equil).hexdigest(),
        })
    print(f"prereq: {spec}")


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--jobs", type=int, default=max(1, (os.cpu_count() or 2) - 2))
    parser.add_argument("--stage", nargs="+", default=["decks", "prereq", "flow", "ressim"],
                        choices=["decks", "prereq", "flow", "ressim"])
    parser.add_argument("--kvkh", type=float, nargs="+")
    parser.add_argument("--grid", type=int, nargs="+")
    parser.add_argument("--ts", type=int, nargs="+")
    args = parser.parse_args()
    args.out.mkdir(parents=True, exist_ok=True)
    args.out = args.out.resolve()
    stages = {
        "decks": lambda: write_decks(args.out / "decks", points(args, with_ts=False)),
        "prereq": lambda: prereq_stage(args.out),
        "flow": lambda: flow_stage(args.out, args),
        "ressim": lambda: ressim_stage(args.out, args),
    }
    with tempfile.TemporaryDirectory(prefix=".kvkh-", dir=args.out) as scratch:
        _SCRATCH.append(Path(scratch))
        for stage, run in stages.items():
            if stage in args.stage:
                started = time.perf_counter()
                run()
                print(f"== {stage}: {time.perf_counter() - started:.0f} s", flush=True)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
