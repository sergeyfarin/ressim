#!/usr/bin/env python3
"""Compare every ResSim solver against OPM Flow, and against each other, on one record shape.

The black-oil decks and the ResSim runs come from one source,
`src/lib/ressim/src/tests/opm_small_direct.rs`, so the inputs cannot silently disagree.
This script runs Flow, reads its binary output through `opm.io` (the system package shipped with
Flow, which is why it runs with `python3` rather than inside the uv project), and reports:

* accuracy: cell pressure, Sw and Sg against Flow at every report step, and cumulative
  production at the end, for every ResSim run present (FIM sparse, FIM dense, IMPES);
* convergence: accepted substeps, Newton iterations and cuts, per simulator;
* agreement between ResSim runs: sparse against dense (an invariant: same scheme, two LUs) and
  FIM against IMPES (the time-discretization gap, informational).

    python3 tools/opm_flow/compare_small_direct.py --ressim-dir /tmp/small-direct \\
        --flow-dir /tmp/small-direct-flow [--case bo-1d-10] [--json out.json] [--markdown]

The same record and scorecard also carry compositional trajectories graded against committed
`flowexp_comp` fixtures. `--comp-reference-dir` replaces `--flow-dir` and `opm.io` is not imported:

    python3 tools/opm_flow/compare_small_direct.py --ressim-dir /tmp/comp-records \\
        --comp-reference-dir opm/compositional [--case 1d_comp] [--json out.json] [--markdown]

For the diagnostic comparison with the committed SPE5 JutulDarcy fixture, select `--case spe5`
with `--comp-reference-dir`. `--case spe5_shut_in` compares Case 1 at the scenario's 5.0729 d
reports against the matched sub-monthly fixture: each simulator's shut-in is detected over its own
record, the two stop times and reasons are compared as their own observable, and the trajectory is
compared through the earlier stop (#154). See docs/SPE5_VALIDATION.md for replay and record export
commands. A diagnostic whose manifest entry is `scored` can be selected alone with `--check` or
`--write-scorecard`: its entry is merged into the shared scorecard, but a complete run does not
require it, because its replay is too slow for CI; an explicit `--check` of it fails when its entry,
or a baseline for any metric it measures, is missing. Its `acceptance` block must band every summary
difference, the stops' report distance and their condition; an incomplete block is refused before
the comparison. The bands are checked whenever the diagnostic runs, and a breach is never written
as a baseline (#183; `bash scripts/validate-compositional.sh spe5`).

A committed scorecard turns both families into one ratchet:

    ... --scorecard opm/reference-decks/small-direct/scorecard.json --check
    ... --scorecard opm/reference-decks/small-direct/scorecard.json --write-scorecard

`--check` fails when an accuracy or work metric regresses past its band (see `BANDS`), when a run
the scorecard covers is missing, or when a run raised a solver warning the scorecard did not
record, or when a pair of cases in `SENSITIVITY_CHECKS` changes by a different amount than Flow's
pair (#217). The metrics in `END_STATE_JUDGED_BY` are printed but banded on another case (#326). It reports improvements past the same band, so a better baseline is written deliberately
rather than left unrecorded. `--write-scorecard` merges the cases measured by this invocation into
the file, so the black-oil and compositional gates can each update their own family; pass
`--prune-scorecard` to replace the file instead. `scripts/validate-cross-solver.sh` and
`scripts/validate-compositional.sh` wrap the two pipelines.

`--ressim-dir` must hold `<case>.<run>.json` from `opm_small_direct_run_ressim`, where `<run>` is
`sparse` / `dense` (FIM, per small-system LU) or `impes`, or `<case>.comp.json` from
`comp_reference_run_records`.
"""
from __future__ import annotations

import argparse
import datetime
import functools
import hashlib
import json
import math
import re
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

import numpy as np

from opm_flow_tool.runlock import run_lock

REPO = Path(__file__).resolve().parents[2]
DECKS = REPO / "opm" / "reference-decks" / "small-direct"
# Every generated cross-solver deck lives either in the historical small-direct tree or in its
# own top-level directory (the wasm preset cases). One runner may use several roots; a case name
# must occur in exactly one of them.
DECK_ROOTS = (DECKS, REPO / "opm" / "reference-decks")
# Report order. Any other `<case>.<run>.json` found is reported after these.
KNOWN_RUNS = ("sparse", "dense", "impes", "comp")
LABELS = {"sparse": "FIM sparse", "dense": "FIM dense", "impes": "IMPES", "comp": "Compositional"}
# Pairs of ResSim runs compared cell by cell. `invariant` pairs must stay at their scorecard
# agreement; the others show a physical gap and are reported, not gated.
PAIRS = (("sparse", "dense", True), ("sparse", "impes", False))
# Sensitivity checks across a pair of cases (#217): each ResSim run's change from `low` to `high`
# in a cumulative at a fixed day, against Flow's change on the same two decks. The scorecard grades
# each case's final cumulatives on its own, so it cannot see a sensitivity that moves while both
# end points hold. Same sign as Flow's change, and within `relative_band` of it: #217's approved
# 10 % (`tools/layered_kvkh_audit/ladder.json`), which the base grid meets with room
# (docs/BLACK_OIL_VALIDATION.md, #217). Both decks start from the same inventory, so the change in
# oil produced is the change in recovery times the oil in place.
SENSITIVITY_CHECKS = (
    {
        "name": "#217 kv/kh 0.1 -> 1: oil produced by 120 d",
        "low": "layered-kvkh-0.1",
        "high": "layered-kvkh-1",
        "vector": "FOPT",
        "day": 120.0,
        "relative_band": 0.10,
    },
)
# The column of each cumulative's rate in a ResSim record's `history` rows.
HISTORY_COLUMN = {"FOPT": 1, "FWPT": 2, "FGPT": 3}
CUM_KEYS = ("FOPT", "FWPT", "FWIT", "FGPT", "FGIT")
# Fields a case's reference can carry, in table order.
FIELD_KEYS = ("p", "sw", "sg", "z")
SPE5_CELL = 33  # zero-based in both simulators' case ordering
SPE5_MONTH_DAYS = 30.4375
SPE5_INTERVAL_DAYS = SPE5_MONTH_DAYS / 6  # the scenario's report interval (#154)

# Regression bands for `--check`: a metric fails when `new > base * (1 + rel) + abs`, and counts
# as an improvement when `new < base * (1 - rel) - abs`. The absolute floor keeps a near-zero
# baseline (sparse-vs-dense at 1e-10 bar, a cumulative at 0.00%) from turning roundoff into a
# failure; the relative part lets a larger baseline move a little without a rewrite. Wall time is
# never gated: single observations on a shared machine are noise.
BANDS = {
    "p": (0.25, 0.05),  # bar
    "sw": (0.25, 0.002),
    "sg": (0.25, 0.002),
    "z": (0.25, 1e-4),  # overall mole fraction, absolute; fixture print precision is ~1e-6
    "cum": (0.25, 0.001),  # relative difference, i.e. 0.1 percentage point
    "substeps": (0.10, 2),
    "newton": (0.25, 5),
    # FIM Newton iterations divided by Flow's, per run. The absolute floor covers a small Flow
    # count; the relative part catches a solver-side change without pinning the ratio to one.
    "newton_ratio": (0.25, 0.05),
    # A scored diagnostic's producer summary (#183), as `summary.<name>`: oil rate and GOR are
    # relative to the larger of the two values, pressure is in bar, water cut is absolute.
    "producer_oil_relative": (0.25, 0.002),
    "producer_gor_relative": (0.25, 0.002),
    "pv_mean_p_bar": (0.25, 0.05),
    "producer_water_cut": (0.25, 0.002),
    # How far apart the two shut-ins are, in reports, and whether their conditions differ (0/1).
    # The stop is discrete, so any change is a regression or an improvement.
    "reports": (0.0, 0.0),
    "reason_differs": (0.0, 0.0),
}
# Runs whose end state another case judges (#326). At 30-day reports SPE1's IMPES pressure swings
# from report to report near the end of the run, a time-step oscillation that is gone at 10 days.
# `final.*` there samples one instant of it: one engine fix (#321) that left the 10-day answer
# alone took `final.p` from 1.124 to 3.386 bar. So these metrics are measured, recorded and
# printed on the 30-day case but not banded; the same metrics are banded on the 10-day case.
# `end_state_judge` keeps the band wherever the scorecard has no such row, so dropping the
# replacement brings the 30-day gate back instead of leaving the end state ungated.
END_STATE_JUDGED_BY = {
    ("spe1-10x10x3", "impes"): "spe1-10x10x3-dt10",
    ("spe1-case2-10x10x3", "impes"): "spe1-case2-10x10x3-dt10",
}
END_STATE_METRICS = ("final.p", "final.sg")
# The producer summary differences a scored diagnostic stores in the scorecard and can band.
SUMMARY_KEYS = ("producer_oil_relative", "producer_gor_relative", "pv_mean_p_bar",
                "producer_water_cut")


def deck_flow_args(deck: Path) -> list[str]:
    """The options the deck says it must run with: its `-- Run with: flow CASE.DATA ...` header,
    written by opm_small_direct.rs (gravity-off cases add --enable-gravity=false)."""
    for line in deck.read_text().splitlines():
        if line.startswith("-- Run with: flow CASE.DATA"):
            return line.removeprefix("-- Run with: flow CASE.DATA").split()
    raise SystemExit(f"{deck}: no '-- Run with: flow CASE.DATA' header")


def find_deck(case: str, deck_roots: list[Path]) -> Path:
    """The one `CASE.DATA` for this case across the configured deck roots."""
    matches = [root / case / "CASE.DATA" for root in deck_roots if (root / case / "CASE.DATA").exists()]
    if not matches:
        raise SystemExit(f"{case}: no CASE.DATA under {', '.join(map(str, deck_roots))}")
    if len(matches) > 1:
        raise SystemExit(f"{case}: duplicate CASE.DATA under {', '.join(map(str, deck_roots))}")
    return matches[0]


def discovered_deck_cases(deck_roots: list[Path]) -> set[str]:
    """All case names across the roots; a duplicate name is an error, never a silent override."""
    found: dict[str, Path] = {}
    for root in deck_roots:
        if not root.exists():
            continue
        for path in root.iterdir():
            deck = path / "CASE.DATA"
            if not deck.exists():
                continue
            if path.name in found:
                raise SystemExit(f"{path.name}: duplicate CASE.DATA under {found[path.name]} and {deck}")
            found[path.name] = deck
    return set(found)


@functools.cache
def flow_version() -> str | None:
    """`flow --version` of the Flow on PATH, or None when there is none.

    A Flow that is on PATH but cannot report its version is an error, not None: its output would
    be recorded, and cached, under no version at all (#166).
    """
    try:
        result = subprocess.run(["flow", "--version"], capture_output=True, text=True)
    except FileNotFoundError:
        return None
    version = result.stdout.strip()
    if result.returncode != 0 or not version:
        detail = (result.stderr or result.stdout).strip() or "no output"
        raise SystemExit(f"`flow --version` failed (exit {result.returncode}): {detail}")
    return version


def flow_stamp(deck: Path) -> str:
    """What a cached Flow run must have been made from: this deck, by this Flow.

    The version is part of it because an OPM upgrade changes Flow's answer without changing the
    deck; a stamp of the deck alone let a 2026.10 check reuse 2026.04 output (#166).
    """
    version = flow_version()
    if version is None:
        raise SystemExit("OPM Flow (`flow`) is not on PATH")
    return f"{hashlib.sha256(deck.read_bytes()).hexdigest()}\n{version}\n"


def run_flow(case: str, out: Path, deck_roots: list[Path] | None = None) -> float | None:
    """Run Flow unless `out` already holds a finished run of this exact deck by this Flow.

    A run is made in a fresh sibling directory, stamped there, and replaces `out` only once Flow
    has succeeded. A failed run leaves `out` as it was, so no stamp can ever describe output that
    a different deck or a half-finished run wrote (#166).
    """
    deck = find_deck(case, deck_roots or list(DECK_ROOTS))
    stamp_path = out / "deck.sha"
    stamp = flow_stamp(deck)
    # Under the lock, so a rerun's swap (old run removed, new one not yet renamed in) is never
    # seen half done.
    with run_lock(out, exclusive=False):
        if (out / "CASE.INFOSTEP").exists() and stamp_path.exists() and stamp_path.read_text() == stamp:
            return None
    out.parent.mkdir(parents=True, exist_ok=True)
    fresh = Path(tempfile.mkdtemp(prefix=f".{out.name}.", dir=out.parent))
    try:
        started = time.perf_counter()
        subprocess.run(
            [
                "flow",
                str(deck),
                f"--output-dir={fresh}",
                *deck_flow_args(deck),
                "--output-extra-convergence-info=steps,iterations",
            ],
            check=True,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
        )
        wall_ms = (time.perf_counter() - started) * 1e3
        (fresh / "deck.sha").write_text(stamp)
        # Not while a reader is between checking the old run's stamp and reading its output.
        with run_lock(out, exclusive=True):
            if out.exists():
                shutil.rmtree(out)
            fresh.rename(out)
    except BaseException:
        shutil.rmtree(fresh, ignore_errors=True)
        raise
    return wall_ms


def read_flow_run(case: str, out: Path, deck_roots: list[Path] | None = None) -> dict:
    """Flow's fields, cumulatives and convergence from `out`, all from one run of the case's deck.

    The stamp is checked and every file read under the run's shared lock, so a concurrent rerun
    (of another deck, or by another Flow) cannot replace the directory between the check and the
    reads. A stamp that no longer matches means such a rerun already landed; that is an error,
    not a run to grade (#166).
    """
    stamp = flow_stamp(find_deck(case, deck_roots or list(DECK_ROOTS)))
    with run_lock(out, exclusive=False):
        stamp_path = out / "deck.sha"
        if not stamp_path.exists() or stamp_path.read_text() != stamp:
            raise SystemExit(
                f"{out}: replaced by a run of another deck or Flow after this one finished; rerun the comparison"
            )
        return {"fields": flow_fields(out), "cum": flow_cumulatives(out), "conv": flow_convergence(out)}


def flow_convergence(out: Path) -> dict:
    rows = [line.split() for line in (out / "CASE.INFOSTEP").read_text().splitlines()[1:] if line.strip()]
    # Columns: Time TStep Assembly LSetup LSolve LocSol Update Output WellIt Lins NewtIt LinIt Conv
    accepted = [r for r in rows if r[-1] == "1"]
    return {
        "substeps": len(accepted),
        "newton": sum(int(r[-3]) for r in accepted),
        "retries": len(rows) - len(accepted),
        "retry_newton": sum(int(r[-3]) for r in rows if r[-1] != "1"),
    }


def flow_fields(out: Path) -> list[dict]:
    from opm.io.ecl import ERst

    rst = ERst(str(out / "CASE.UNRST"))
    fields = []
    for step in rst.report_steps[1:]:
        entry = {"p": np.array(rst["PRESSURE", step]), "sw": np.array(rst["SWAT", step])}
        try:
            entry["sg"] = np.array(rst["SGAS", step])
        except Exception:  # noqa: BLE001 - oil-water decks have no SGAS
            entry["sg"] = np.zeros_like(entry["p"])
        fields.append(entry)
    return fields


def flow_cumulatives(out: Path) -> dict:
    from opm.io.ecl import ESmry

    smry = ESmry(str(out / "CASE.SMSPEC"))
    keys = set(smry.keys())
    return {k: float(smry[k][-1]) for k in CUM_KEYS if k in keys}


def ressim_cumulatives(run: dict) -> dict:
    hist = np.array(run["history"])
    t = np.concatenate([[0.0], hist[:, 0]])
    dt = np.diff(t)
    return {
        "FOPT": float(np.sum(hist[:, 1] * dt)),
        "FWPT": float(np.sum(hist[:, 2] * dt)),
        "FGPT": float(np.sum(hist[:, 3] * dt)),
        # The history's injection column is whatever the case injects, at surface conditions.
        ("FGIT" if run.get("injected") == "gas" else "FWIT"): float(np.sum(hist[:, 4] * dt)),
    }


def flow_cumulative_at(out: Path, vector: str, day: float) -> float | None:
    """Flow's summary cumulative at the report that falls on `day`, or None without one."""
    from opm.io.ecl import ESmry

    smry = ESmry(str(out / "CASE.SMSPEC"))
    times = np.asarray(smry["TIME", True], dtype=float)
    hits = np.flatnonzero(np.abs(times - day) <= 1e-6)
    return float(np.asarray(smry[vector, True], dtype=float)[hits[0]]) if len(hits) else None


def ressim_cumulative_at(run: dict, vector: str, day: float) -> float | None:
    """A ResSim run's cumulative over the substeps ending by `day`; None unless one ends on it."""
    column = HISTORY_COLUMN[vector]
    total, previous = 0.0, 0.0
    for row in run["history"]:
        if row[0] > day + 1e-9:
            break
        total += row[column] * (row[0] - previous)
        previous = row[0]
    return total if abs(previous - day) <= 1e-9 else None


def sensitivity_checks(report: dict) -> tuple[list[str], list[str]]:
    """Judge every `SENSITIVITY_CHECKS` pair both of whose cases this run compared.

    Returns (lines, failures). A run missing from one case, or a cumulative with no report on the
    day, is a failure: a check that cannot be measured does not pass.
    """
    lines, failures = [], []
    for spec in SENSITIVITY_CHECKS:
        low, high = report.get(spec["low"]), report.get(spec["high"])
        if low is None or high is None:
            continue
        where = f"{spec['name']} ({spec['low']} -> {spec['high']})"
        key = f"{spec['vector']}@{spec['day']:g}"
        flow_low, flow_high = low["at_day"]["flow"].get(key), high["at_day"]["flow"].get(key)
        if flow_low is None or flow_high is None:
            failures.append(f"{where}: Flow has no report at {spec['day']:g} d")
            continue
        d_flow = flow_high - flow_low
        band = spec["relative_band"] * abs(d_flow)
        for run_id in sorted(set(low["runs"]) | set(high["runs"])):
            a = low["at_day"]["runs"].get(run_id, {}).get(key)
            b = high["at_day"]["runs"].get(run_id, {}).get(key)
            if a is None or b is None:
                failures.append(f"{where} {run_id}: not measured on both cases at {spec['day']:g} d")
                continue
            d_ours = b - a
            gap = abs(d_ours - d_flow)
            text = (f"{where} {run_id}: change {d_ours:+.6g} against Flow's {d_flow:+.6g}, "
                    f"gap {gap:.4g}, band {band:.4g}")
            lines.append(text)
            if d_ours * d_flow <= 0 or not gap <= band:
                failures.append(text)
    return lines, failures


def ressim_convergence(run: dict) -> dict:
    """Totals over reports. IMPES has no Newton loop: its counters are None, not zero."""
    reports = run["reports"]

    def total(key: str) -> int | None:
        values = [r.get(key) for r in reports]
        return None if any(v is None for v in values) else sum(values)

    return {k: total(k) for k in ("substeps", "newton", "retries", "retry_newton")}


def inventory_relative_error(run: dict, cum: dict) -> dict | None:
    """Independent surface inventory plus production minus injection (#63).

    Normalize oil by production, water by initial inventory and gas by its
    largest inventory/throughput scale. Older records lack inventory capture.
    """
    if "initial_inventory_sc" not in run or "final_inventory_sc" not in run:
        return None
    initial = np.array(run["initial_inventory_sc"])
    final = np.array(run["final_inventory_sc"])
    produced = np.array([cum["FWPT"], cum["FOPT"], cum["FGPT"]])
    injected = np.array([cum.get("FWIT", 0.0), 0.0, cum.get("FGIT", 0.0)])
    scale = np.array([
        max(abs(initial[0]), 1.0),
        max(abs(produced[1]), 1.0),
        max(abs(initial[2]), abs(produced[2]), abs(injected[2]), 1.0),
    ])
    error = np.abs(final + produced - injected - initial) / scale
    return dict(zip(("water", "oil", "gas"), map(float, error)))


def checked_fields(
    fields: list[dict], where: str, ndim: dict[str, int] | None = None
) -> list[dict]:
    """Convert every field to float, reject non-finite entries, and validate its shape.

    `json.loads` turns a serialized NaN/Infinity (or a Rust `null`) into a float nan. Checking
    `np.argwhere` alone misses a whole-field `null`: it becomes a 0-d array and `argwhere` returns
    shape `(1, 0)`, so `bad.size` is zero. Test `np.all(np.isfinite(array))` directly and require
    the field's declared rank; a whole-field `sw: null` is not a per-cell array.
    """
    expected_ndim = ndim or {}
    for index, field in enumerate(fields):
        cells = None
        for key, values in field.items():
            try:
                array = np.asarray(values, dtype=float)
            except (TypeError, ValueError) as exc:
                raise SystemExit(f"{where}: report {index} field {key} is not numeric: {exc}") from exc
            if not np.all(np.isfinite(array)):
                bad = np.argwhere(~np.isfinite(array))
                if bad.size:
                    coord = ", ".join(str(int(x)) for x in bad[0])
                    detail = f"index ({coord})"
                else:
                    detail = "the whole field"
                raise SystemExit(f"{where}: report {index} field {key} is non-finite at {detail}")
            rank = expected_ndim.get(key, 1)
            if array.ndim != rank:
                raise SystemExit(
                    f"{where}: report {index} field {key} must be {rank}-d, got shape {array.shape}"
                )
            if array.size == 0:
                raise SystemExit(f"{where}: report {index} field {key} is empty")
            if array.ndim == 1:
                if cells is None:
                    cells = array.shape[0]
                elif array.shape[0] != cells:
                    raise SystemExit(
                        f"{where}: report {index} field {key} has {array.shape[0]} cells, expected {cells}"
                    )
            field[key] = array
        if cells is not None:
            for key, array in field.items():
                if array.ndim == 2 and array.shape[1] != cells:
                    raise SystemExit(
                        f"{where}: report {index} field {key} has {array.shape[1]} cells, expected {cells}"
                    )
    return fields


def field_error(a: list[dict], b: list[dict], keys: tuple[str, ...] = ("p", "sw", "sg")) -> dict:
    """Worst cell difference over all report steps, and at the final one."""
    worst = {key: 0.0 for key in keys}
    for fa, fb in zip(a, b):
        for key in keys:
            if not (np.all(np.isfinite(fa[key])) and np.all(np.isfinite(fb[key]))):
                raise SystemExit(f"non-finite {key} reached field_error")
            worst[key] = max(worst[key], float(np.max(np.abs(fa[key] - fb[key]))))
    final = {key: float(np.max(np.abs(a[-1][key] - b[-1][key]))) for key in keys}
    return {"worst": worst, "final": final}


def rel(a: float, b: float) -> float:
    return abs(a - b) / max(abs(b), 1e-12)


def discover_runs(ressim_dir: Path, case: str) -> list[str]:
    found = {p.name[len(case) + 1 : -len(".json")] for p in ressim_dir.glob(f"{case}.*.json")}
    return [r for r in KNOWN_RUNS if r in found] + sorted(found - set(KNOWN_RUNS))


def comp_reference_fields(path: Path) -> tuple[list[dict], list[float], dict[str, float]]:
    """Read a `flowexp_comp` trajectory fixture as the same fields a run record carries.

    The fixture stores overall composition component-major as `zmf1 .. zmfN`, which is also the
    run record's `z` layout. Water is absent from every compositional fixture, so there is no
    `sw` key: the record's `sw` is extra and is not compared.

    The returned cumulatives are the fixture's final surface volumes. `FOPT` is separator liquid
    (the deck's oil) and `FGPT` is separator vapour (gas); the comparator maps them to the run
    record's `surface.cumulative_*` fields. Injection-only fixtures have no production summary
    keys, and an absent key is not compared rather than read as zero.
    """
    doc = json.loads(path.read_text())
    schema = doc.get("schema", "")
    if not schema.startswith("ressim-compositional-reference/"):
        raise SystemExit(f"{path}: unexpected schema {schema!r}")
    steps = doc["report_steps"]
    components = sorted(int(m.group(1)) for key in steps[0] if (m := re.fullmatch(r"zmf(\d+)", key)))
    if components != list(range(1, len(components) + 1)):
        raise SystemExit(f"{path}: zmf components are not contiguous: {components}")
    fields = [
        {
            "p": np.array(step["pressure"], dtype=float),
            "sg": np.array(step["sgas"], dtype=float),
            "z": np.array([step[f"zmf{i}"] for i in range(1, len(components) + 1)], dtype=float),
        }
        for step in steps
    ]
    summary = doc["summary"]
    times = [float(t) for t in summary["TIME"]]
    if len(times) != len(fields):
        raise SystemExit(f"{path}: {len(fields)} report steps but {len(times)} summary times")
    cumulatives = {}
    for key in ("FOPT", "FGPT"):
        values = summary.get(key)
        if values is None:
            continue
        curve = np.array(values, dtype=float)
        if len(curve) != len(times):
            raise SystemExit(
                f"{path}: {key} has {len(curve)} entries but there are {len(times)} report times"
            )
        if not np.all(np.isfinite(curve)):
            raise SystemExit(f"{path}: {key} contains a non-finite value")
        cumulatives[key] = float(curve[-1])
    return checked_fields(fields, str(path), {"p": 1, "sg": 1, "z": 2}), times, cumulatives


def comp_manifest(comp_dir: Path) -> tuple[dict[str, Path], dict[str, dict]]:
    """Return the graded fixture paths and the explicitly selected diagnostic entries."""
    manifest = json.loads((comp_dir / "trajectory_cases.json").read_text())
    cases = {}
    for entry in manifest["cases"]:
        reference = Path(entry["reference"])
        cases[entry["case"]] = reference if reference.is_absolute() else REPO / reference
    diagnostics = {entry["case"]: entry for entry in manifest.get("diagnostics", [])}
    for case, entry in diagnostics.items():
        # `scored` exempts a case from complete-run coverage, so only a JSON `true` may grant it:
        # a quoted "false" is truthy in Python and would drop the case silently (#183).
        if "scored" in entry and not isinstance(entry["scored"], bool):
            raise SystemExit(f"{case}: `scored` must be true or false, not {entry['scored']!r}")
    return cases, diagnostics


def comp_record_cumulatives(run: dict) -> dict[str, float]:
    """The run record's final produced surface volumes, under the fixture's summary names.

    The record carries only production, so an injection stream never appears here. Only the final
    report is read: an earlier block is not a substitute for a final one, because that would hide
    reporting lost at the end of the run. A missing field is unreported, not zero.
    """
    reports = run.get("reports", [])
    if not reports:
        return {}
    surface = reports[-1].get("surface")
    if not isinstance(surface, dict):
        return {}
    mapping = {"FOPT": "cumulative_liquid_m3", "FGPT": "cumulative_vapour_m3"}
    cumulatives = {}
    for key, field in mapping.items():
        value = surface.get(field)
        if value is None:
            continue
        value = float(value)
        if not np.isfinite(value):
            raise SystemExit(f"{run.get('case', '?')}/comp: surface.{field} is not finite")
        cumulatives[key] = value
    return cumulatives


def check_comp_report_times(case: str, reports: list[dict], times: list[float]) -> None:
    if len(reports) != len(times):
        raise SystemExit(f"{case}: {len(reports)} ResSim reports vs {len(times)} reference")
    for index, (report, expected) in enumerate(zip(reports, times)):
        actual = report["t"]
        if not isinstance(actual, (int, float)) or not (np.isfinite(actual) and np.isfinite(expected)):
            raise SystemExit(f"{case}: non-finite report time at report {index}")
        if abs(actual - expected) > 1e-6 * max(1.0, abs(expected)):
            raise SystemExit(
                f"{case}: report {index} is at {actual} d, the reference says {expected} d"
            )


def read_comp_record(case: str, ressim_dir: Path) -> dict:
    run_path = ressim_dir / f"{case}.comp.json"
    if not run_path.exists():
        raise SystemExit(f"{case}: no {run_path.name} in {ressim_dir}")
    return json.loads(run_path.read_text())


def compare_comp_case(case: str, reference_path: Path, args: argparse.Namespace) -> dict:
    run = read_comp_record(case, args.ressim_dir)
    reference, times, reference_cumulatives = comp_reference_fields(reference_path)
    reports = run["reports"]
    check_comp_report_times(case, reports, times)
    fields = checked_fields(
        [
            {
                "p": np.array(report["p"], dtype=float),
                "sw": np.array(report["sw"], dtype=float),
                "sg": np.array(report["sg"], dtype=float),
                "z": np.array(report["z"], dtype=float),
            }
            for report in reports
        ],
        f"{case}/comp",
        {"p": 1, "sw": 1, "sg": 1, "z": 2},
    )
    for index, (f, r) in enumerate(zip(fields, reference)):
        for key in ("p", "sg", "z"):
            if f[key].shape != r[key].shape:
                raise SystemExit(
                    f"{case}: report {index} field {key} has shape {f[key].shape}, "
                    f"reference {r[key].shape}"
                )
    conv = ressim_convergence(run)
    run_cumulatives = comp_record_cumulatives(run)
    # A fluid that pins no surface conditions cannot report a surface ledger. The record omits it;
    # this comparator skips those cumulatives rather than reading the absence as zero. The keys
    # that were skipped are named in the entry so a reader can tell what was not graded.
    compared = {
        key: rel(run_cumulatives[key], value)
        for key, value in reference_cumulatives.items()
        if key in run_cumulatives
    }
    return {
        "flow": {
            "source": "fixture",
            "conv": {k: None for k in ("substeps", "newton", "retries", "retry_newton")},
            "wall_ms": None,
            "cum": dict(reference_cumulatives),
            "cum_unreported": sorted(set(reference_cumulatives) - set(run_cumulatives)),
        },
        "runs": {
            "comp": {
                "solver": run.get("solver", "compositional"),
                "conv": conv,
                "wall_ms": run["wall_ms"],
                "warnings": run.get("warnings", []),
                "inventory_relative_error": None,
                "vs_flow": field_error(fields, reference, ("p", "sg", "z")),
                "cum_rel_vs_flow": compared,
            }
        },
        "pairs": {},
    }


def compare_spe5_diagnostic(entry: dict, ressim_dir: Path) -> dict:
    """Compare the SPE5 Case 1 report times through the first declared shut-in."""
    case = entry["case"]
    path = REPO / entry["reference"]
    reference = json.loads(path.read_text())
    reference_reports = reference["reports"]
    if (reference.get("schema") != "ressim-spe5-reference/1"
            or reference.get("completed") is not True or reference.get("failed_at") is not None
            or len(reference_reports) != 240):
        raise SystemExit(f"{path}: expected a completed 240-report SPE5 reference")
    reference_times = [report["day"] for report in reference_reports]
    if reference_times != [month * 30.4375 for month in range(1, len(reference_reports) + 1)]:
        raise SystemExit(f"{path}: reference times do not match the SPE5 monthly schedule")
    stop = reference.get("stopped") or {}
    if stop.get("day") not in reference_times or stop.get("reason") not in ("gor", "watercut"):
        raise SystemExit(f"{path}: expected a recorded SPE5 shut-in at a monthly report")
    reference_count = reference_times.index(stop["day"]) + 1
    limits = {"gor": reference["gor_limit_m3_m3"], "watercut": reference["watercut_limit"]}

    run = read_comp_record(case, ressim_dir)
    if run.get("case") != case or run.get("run") != "comp":
        raise SystemExit(f"{case}: expected a {case} compositional run record")
    ressim_stop = None
    for index, report in enumerate(run["reports"][:reference_count]):
        gor = spe5_ressim_gor(report)
        water_cut = report["surface"]["water_cut"]
        gor_hit = gor is not None and gor >= limits["gor"]
        water_cut_hit = water_cut is not None and water_cut >= limits["watercut"]
        if gor_hit or water_cut_hit:
            ressim_stop = {"report": index + 1, "day": reference_times[index],
                           "reason": "gor" if gor_hit else "watercut"}
            break

    count = ressim_stop["report"] if ressim_stop else reference_count
    reports = run["reports"][:count]
    if len(reports) < count:
        raise SystemExit(f"{case}: ResSim replay ends before the reference shut-in")
    window = reference_reports[:count]
    times = reference_times[:count]
    check_comp_report_times(case, reports, times)
    cells, ref_cells, differences = spe5_window_errors(case, path, reports, window)

    return {
        "comparison_scope": {
            "reports": count, "reference_reports": len(reference_reports),
            "through_day": times[-1], "cell": SPE5_CELL, "stop_limits": limits,
            "reference_stop": {"report": reference_count, "day": stop["day"], "reason": stop["reason"]},
            "ressim_stop": ressim_stop,
            "water_cut_at_cutoff": {"ressim": float(reports[-1]["surface"]["water_cut"]),
                                    "reference": float(window[-1]["producer_watercut"])},
        },
        "flow": {
            "source": "fixture",
            "name": "JutulDarcy",
            "conv": {"substeps": None, "newton": None, "retries": None},
            "wall_ms": None,
        },
        "runs": {
            "comp": {
                "solver": "compositional",
                "conv": ressim_convergence({"reports": reports}),
                "wall_ms": sum(report["wall_ms"] for report in reports),
                "warnings": [],
                "vs_flow": field_error(cells, ref_cells, ("p", "sw", "sg")),
                "cum_rel_vs_flow": {},
                "summary_errors": {
                    "worst": {k: float(np.max(v)) for k, v in differences.items()},
                    "final": {k: float(v[-1]) for k, v in differences.items()},
                },
            }
        },
        "pairs": {},
    }


def spe5_window_errors(case: str, path: Path, reports: list[dict], window: list[dict],
                       pore_volume_pressure: bool = False):
    """Cell-33 fields and producer summary differences over matched ResSim/JutulDarcy reports.

    Oil rate and GOR differences are relative to the larger magnitude of the two. With
    `pore_volume_pressure`, both sides' pore-volume-weighted mean pressure is compared as well.
    """
    samples = {"p": "cell33_p_bar", "sw": "cell33_sw", "sg": "cell33_sg"}
    fields = checked_fields([{k: report[k] for k in samples} for report in reports], f"{case}/comp")
    if any(len(report["p"]) != 147 for report in fields):
        raise SystemExit(f"{case}: expected 147 cells in each report")
    cells = [{k: report[k][SPE5_CELL:SPE5_CELL + 1] for k in samples} for report in fields]
    ref_cells = checked_fields(
        [{k: [report[name]] for k, name in samples.items()} for report in window], str(path)
    )

    summary = {
        "mean_p_bar": [report["average_pressure_bar"] for report in reports],
        "producer_oil_m3_day": [report["surface"]["liquid_rate_m3_per_day"] for report in reports],
        "producer_watercut": [report["surface"]["water_cut"] for report in reports],
    }
    reference_keys = {key: key for key in summary}
    if pore_volume_pressure:
        summary["pv_mean_p_bar"] = [report["pv_average_pressure_bar"] for report in reports]
        reference_keys["pv_mean_p_bar"] = "pv_mean_p_bar"
    actual, expected = checked_fields(
        [summary, {k: [report[name] for report in window] for k, name in reference_keys.items()}],
        f"{case} summary",
    )
    differences = {
        "mean_p_bar": np.abs(actual["mean_p_bar"] - expected["mean_p_bar"]),
        "producer_water_cut": np.abs(actual["producer_watercut"] - expected["producer_watercut"]),
    }
    if pore_volume_pressure:
        differences["pv_mean_p_bar"] = np.abs(actual["pv_mean_p_bar"] - expected["pv_mean_p_bar"])
    a, b = actual["producer_oil_m3_day"], expected["producer_oil_m3_day"]
    scale = np.maximum(np.abs(a), np.abs(b))
    differences["producer_oil_relative"] = np.divide(
        np.abs(a - b), scale, out=np.zeros_like(scale), where=scale > 0)
    differences["producer_gor_relative"] = spe5_relative_gor(
        [spe5_ressim_gor(report) for report in reports],
        [spe5_reference_gor(report) for report in window], case)
    return cells, ref_cells, differences


def spe5_ressim_gor(report: dict) -> float | None:
    """ResSim's producer GOR (m3/m3): the stored ratio, or, where the replay stored `null`, the
    ratio its rates give. The worker reads vapour with no liquid as an unbounded GOR, which JSON
    cannot carry; with no production at all the ratio is undefined (`None`)."""
    surface = report["surface"]
    ratio = surface.get("gas_liquid_ratio")
    if ratio is not None:
        return ratio
    liquid = surface.get("liquid_rate_m3_per_day") or 0.0
    vapour = surface.get("vapour_rate_m3_per_day") or 0.0
    if liquid > 0:
        return vapour / liquid
    return float("inf") if vapour > 0 else None


def spe5_reference_gor(report: dict) -> float | None:
    """JutulDarcy's producer GOR (m3/m3), on the rule the generator and ResSim share (#161).

    With no oil the ratio is unbounded when gas flows and undefined when nothing does; the
    generator stores both as `null` beside the rates, since JSON has no infinity. Otherwise it is
    the stored ratio, computed in SI units (rederiving it from the m3/day rates would move its
    last bits). The rates decide, not the stored value: a fixture written before #161 floored the
    oil rate at 1e-14 m3/s and stored a finite ratio on a gas-only report. For scoring; the
    fixture's recorded stop is verified on `spe5_stop_gor`.
    """
    oil, gas = report.get("producer_oil_m3_day"), report.get("producer_gas_m3_day")
    if oil is not None and gas is not None and oil <= 0:
        return float("inf") if gas > 0 else None
    return report["producer_gor_m3_m3"]


SPE5_GOR_RULE = "zero-oil-unbounded"


def spe5_stop_gor(reference: dict, path: Path):
    """The GOR reading a JutulDarcy fixture's generator decided its stop on, for verifying the
    recorded stop only (scoring uses `spe5_reference_gor`).

    A fixture marked `gor_rule: zero-oil-unbounded` (#161) stores gas with no oil as `null` and
    means unbounded, so it is read on `spe5_reference_gor`. An unmarked fixture comes from the
    generator before #161, which floored the oil rate at 1e-14 m3/s and stored `null` only when
    neither rate exceeded that floor: its stored ratio is what it decided on, and `null` is no GOR.
    The report fields cannot tell the two apart (both store `null` for gas at or below the floor
    with no oil), so the marker decides. Only a missing key means unmarked; any other value,
    `null` included, is refused.
    """
    if "gor_rule" not in reference:
        return lambda report: report["producer_gor_m3_m3"]
    rule = reference["gor_rule"]
    if rule == SPE5_GOR_RULE:
        return spe5_reference_gor
    raise SystemExit(f"{path}: unknown gor_rule {rule!r}")


def spe5_relative_gor(actual: list, expected: list, case: str) -> np.ndarray:
    """|a - b| / max(|a|, |b|) per report, with an unbounded GOR kept out of the arithmetic: two
    unbounded values differ by 0, one unbounded against a finite one by 1 (the limit of the
    ratio). An undefined GOR (no production) counts as 0."""
    values = [[0.0 if v is None else float(v) for v in side] for side in (actual, expected)]
    if any(np.isnan(v) or v == float("-inf") for side in values for v in side):
        raise SystemExit(f"{case}: a GOR is NaN or negative-infinite")
    out = []
    for a, b in zip(*values):
        if np.isinf(a) or np.isinf(b):
            out.append(0.0 if np.isinf(a) and np.isinf(b) else 1.0)
        else:
            scale = max(abs(a), abs(b))
            out.append(abs(a - b) / scale if scale > 0 else 0.0)
    return np.array(out)


def spe5_first_stop(reports: list[dict], limits: dict, day, gor, water_cut) -> dict | None:
    """The first report that meets either declared shut-in condition, GOR first, as the scenario
    declares them; `None` when no report does."""
    for index, report in enumerate(reports):
        g, w = gor(report), water_cut(report)
        gor_hit = g is not None and g >= limits["gor"]
        water_cut_hit = w is not None and w >= limits["watercut"]
        if gor_hit or water_cut_hit:
            unbounded = g is not None and bool(np.isinf(g))
            return {"index": index, "day": day(report), "reason": "gor" if gor_hit else "watercut",
                    "water_cut": w, "gor": None if unbounded else g, "gor_unbounded": unbounded}
    return None


def compare_spe5_shut_in(entry: dict, ressim_dir: Path) -> dict:
    """Compare SPE5 Case 1 at the scenario interval against the matched sub-monthly fixture (#154).

    Each simulator's shut-in is found over its own whole record, not searched for only up to the
    other's: a ResSim stop one report after JutulDarcy's is still seen. The two stops are their own
    observable (time, reason and difference). The trajectory is compared at the shared report
    times through the earlier stop. ResSim checks its policy after every accepted step, so its stop
    can fall between reports. The replay flags that report (`scheduled: false`): it is used for
    the stop and not for the trajectory, however close to a report time it falls. The stops are
    reported even when the earlier one comes before the first shared report.
    """
    case = entry["case"]
    path = REPO / entry["reference"]
    reference = json.loads(path.read_text())
    reference_reports = reference["reports"]
    if (reference.get("schema") != "ressim-spe5-reference/1"
            or reference.get("completed") is not True or reference.get("failed_at") is not None
            or not reference_reports):
        raise SystemExit(f"{path}: expected a completed SPE5 reference")
    reference_times = [report["day"] for report in reference_reports]
    expected_times = [i * SPE5_INTERVAL_DAYS for i in range(1, len(reference_reports) + 1)]
    if any(abs(a - b) > 1e-6 * max(1.0, b) for a, b in zip(reference_times, expected_times)):
        raise SystemExit(f"{path}: reference times are not every 30.4375/6 d from day 0")
    limits = {"gor": reference["gor_limit_m3_m3"], "watercut": reference["watercut_limit"]}

    # JutulDarcy's stop on the rule its generator applied, which must be the stop the fixture
    # records: since #161 the scenario's (a gas-only report is an unbounded GOR, stored as null),
    # before it the oil-floored ratio it stored. The fixture's `gor_rule` says which.
    reference_stop = spe5_first_stop(
        reference_reports, limits, lambda r: r["day"], spe5_stop_gor(reference, path),
        lambda r: r["producer_watercut"])
    if reference_stop is not None:
        reference_stop["report"] = reference_stop.pop("index") + 1
    if reference_stop is None:
        raise SystemExit(f"{path}: the JutulDarcy reference never reaches a declared shut-in")
    recorded = reference.get("stopped") or {}
    if (recorded.get("day") != reference_stop["day"]
            or recorded.get("reason") != reference_stop["reason"]):
        raise SystemExit(f"{path}: recorded stop {recorded.get('day')} d / {recorded.get('reason')} "
                         f"differs from the first firing report {reference_stop['day']} d / "
                         f"{reference_stop['reason']}")

    run = read_comp_record(case, ressim_dir)
    if run.get("case") != case or run.get("run") != "comp":
        raise SystemExit(f"{case}: expected a {case} compositional run record")
    run_reports = run["reports"]
    if any(not isinstance(report.get("scheduled"), bool) for report in run_reports):
        raise SystemExit(f"{case}: every report needs its `scheduled` flag; re-export the replay "
                         "with spe5_compare.py --write-shut-in-record")
    scheduled = [report for report in run_reports if report["scheduled"]]
    if any(not report["scheduled"] for report in run_reports[:-1]):
        raise SystemExit(f"{case}: only the last report may fall between report times")
    check_comp_report_times(case, scheduled,
                            [i * SPE5_INTERVAL_DAYS for i in range(1, len(scheduled) + 1)])
    ressim_stop = spe5_first_stop(
        run_reports, limits, lambda r: r["t"], spe5_ressim_gor, lambda r: r["surface"]["water_cut"])
    if ressim_stop is None:
        raise SystemExit(f"{case}: the ResSim record never reaches a declared shut-in "
                         f"(last report {run_reports[-1]['t'] if run_reports else 'none'} d)")
    replay_stop = run.get("stop")
    if replay_stop is not None and (
            abs(replay_stop.get("day", float("nan")) - ressim_stop["day"]) > 1e-9
            or replay_stop.get("reason") != ressim_stop["reason"]):
        raise SystemExit(f"{case}: the replay stopped at {replay_stop.get('day')} d / "
                         f"{replay_stop.get('reason')}, but its first firing report is "
                         f"{ressim_stop['day']} d / {ressim_stop['reason']}")
    index = ressim_stop.pop("index")
    ressim_stop["on_report_time"] = run_reports[index]["scheduled"]
    if not ressim_stop["on_report_time"]:
        last = len(scheduled) * SPE5_INTERVAL_DAYS
        if not last < ressim_stop["day"] < last + SPE5_INTERVAL_DAYS:
            raise SystemExit(f"{case}: the stop at {ressim_stop['day']:.4f} d is not in the interval "
                             f"after the last report ({last:.4f} d); reports are missing")
    # Every earlier report is scheduled, so this is the report the stop is on or, between
    # reports, the one that ends the interval it falls in.
    ressim_stop["report"] = index + 1

    # The trajectory runs through the earlier stop by report number, never by comparing stop
    # times: the replay's report-boundary tolerance lets a stop on a report sit a few 1e-9 d either
    # side of the reference's time. A stop between reports ends ResSim's trajectory at the report
    # before it; the raw stop days are kept for the stop comparison alone.
    ressim_through = ressim_stop["report"] - (0 if ressim_stop["on_report_time"] else 1)
    count = min(ressim_through, reference_stop["report"])
    if len(scheduled) < count:
        raise SystemExit(f"{case}: ResSim has {len(scheduled)} reports, the earlier stop needs "
                         f"{count} (through day {reference_reports[count - 1]['day']:.4f})")
    window = reference_reports[:count]
    reports = scheduled[:count]
    check_comp_report_times(case, reports, [r["day"] for r in window])

    entry = {
        "comparison_scope": {
            "kind": "shut-in",
            "reports": len(window), "reference_reports": len(reference_reports),
            "interval_days": SPE5_INTERVAL_DAYS,
            "through_day": window[-1]["day"] if window else None,
            "cell": SPE5_CELL, "stop_limits": limits,
            "stops": {
                "ressim": ressim_stop,
                "reference": reference_stop,
                "difference_days": ressim_stop["day"] - reference_stop["day"],
                "difference_reports": ressim_stop["report"] - reference_stop["report"],
                "same_reason": ressim_stop["reason"] == reference_stop["reason"],
            },
            "water_cut_at_cutoff": None if not window else {
                "ressim": float(reports[-1]["surface"]["water_cut"]),
                "reference": float(window[-1]["producer_watercut"])},
        },
        "flow": {
            "source": "fixture",
            "name": "JutulDarcy",
            "conv": {"substeps": None, "newton": None, "retries": None},
            "wall_ms": None,
        },
        "runs": {},
        "pairs": {},
    }
    if not window:
        # The earlier stop comes before the first report: the stops are the whole comparison.
        return entry
    cells, ref_cells, differences = spe5_window_errors(case, path, reports, window, True)
    entry["runs"] = {
            "comp": {
                "solver": "compositional",
                "conv": ressim_convergence({"reports": reports}),
                "wall_ms": sum(report["wall_ms"] for report in reports),
                "warnings": [],
                "vs_flow": field_error(cells, ref_cells, ("p", "sw", "sg")),
                "cum_rel_vs_flow": {},
                "summary_errors": {
                    "worst": {k: float(np.max(v)) for k, v in differences.items()},
                    "final": {k: float(v[-1]) for k, v in differences.items()},
                },
            }
        }
    return entry


DIAGNOSTIC_FORMATS = {
    "spe5-summary-v1": compare_spe5_diagnostic,
    "spe5-shut-in-v1": compare_spe5_shut_in,
}


def compare_case(case: str, args: argparse.Namespace) -> dict:
    out = args.flow_dir / case
    flow_ms = run_flow(case, out, args.deck_dir)
    flow = read_flow_run(case, out, args.deck_dir)
    flow["fields"] = checked_fields(flow["fields"], f"{case}/Flow")
    entry: dict = {
        "flow": {"source": "flow", "conv": flow["conv"], "wall_ms": flow_ms, "cum": flow["cum"]},
        "runs": {},
    }
    fields_by_run = {}
    # Cumulatives at the fixed days a sensitivity check reads this case at.
    days = [(spec["vector"], spec["day"]) for spec in SENSITIVITY_CHECKS
            if case in (spec["low"], spec["high"])]
    entry["at_day"] = {
        "flow": {f"{v}@{d:g}": flow_cumulative_at(out, v, d) for v, d in days},
        "runs": {},
    }
    for run_id in discover_runs(args.ressim_dir, case):
        run = json.loads((args.ressim_dir / f"{case}.{run_id}.json").read_text())
        fields = checked_fields(
            [{k: np.array(r[k]) for k in ("p", "sw", "sg")} for r in run["reports"]],
            f"{case}/{run_id}",
        )
        if len(fields) != len(flow["fields"]):
            raise SystemExit(f"{case}/{run_id}: {len(fields)} ResSim reports vs {len(flow['fields'])} Flow")
        for index, (fa, fb) in enumerate(zip(fields, flow["fields"])):
            for key in ("p", "sw", "sg"):
                if fa[key].shape != fb[key].shape:
                    raise SystemExit(
                        f"{case}/{run_id}: report {index} field {key} has shape {fa[key].shape}, "
                        f"Flow {fb[key].shape}"
                    )
        fields_by_run[run_id] = fields
        entry["at_day"]["runs"][run_id] = {
            f"{v}@{d:g}": ressim_cumulative_at(run, v, d) for v, d in days
        }
        cum = ressim_cumulatives(run)
        largest = max(abs(x) for x in flow["cum"].values())
        entry["runs"][run_id] = {
            "solver": run.get("solver", "fim"),
            "conv": ressim_convergence(run),
            "wall_ms": run["wall_ms"],
            "warnings": run.get("warnings", []),
            "inventory_relative_error": inventory_relative_error(run, cum),
            "vs_flow": field_error(fields, flow["fields"]),
            # A cumulative below 0.1% of the case's largest is a trace volume (immobile
            # connate water, pre-breakthrough water): a percentage of it means nothing. Oil is
            # always graded: surface gas volumes dwarf it (SPE1 injects ~1e10 Sm3), not trace it.
            "cum_rel_vs_flow": {
                k: rel(cum[k], v)
                for k, v in flow["cum"].items()
                if k in cum and (k == "FOPT" or abs(v) > 1e-3 * largest)
            },
        }
    entry["pairs"] = {
        f"{a}_vs_{b}": {"invariant": inv, **field_error(fields_by_run[a], fields_by_run[b])}
        for a, b, inv in PAIRS
        if a in fields_by_run and b in fields_by_run
    }
    return entry


# ---- scorecard ------------------------------------------------------------------------------


def git(*argv: str) -> str:
    return subprocess.run(["git", "-C", str(REPO), *argv], capture_output=True, text=True).stdout.strip()


def provenance(command: str, black_oil: bool) -> dict:
    """Who measured a scorecard write. `flow` is the black-oil Flow, so a write that measured no
    black-oil case records none and never queries it: compositional cases are graded against
    committed `flowexp_comp` fixtures, and a broken system `flow` must not block them (#166)."""
    return {
        "commit": git("rev-parse", "--short", "HEAD"),
        "dirty": bool(git("status", "--porcelain", "--untracked-files=no")),
        "date": datetime.date.today().isoformat(),
        "flow": flow_version() if black_oil else None,
        "command": command,
    }


def scorecard_metrics(entry: dict) -> dict:
    """The gated subset of a case's report: what the scorecard stores and `--check` compares."""
    runs = {}
    flow_newton = entry["flow"]["conv"].get("newton")
    for run_id, r in entry["runs"].items():
        # Worst over reports catches a transient (IMPES's first-substep pressure response is one);
        # final catches a drifted answer that a transient elsewhere would mask.
        fields = [k for k in FIELD_KEYS if k in r["vs_flow"]["worst"]]
        metrics = {k: r["vs_flow"]["worst"][k] for k in fields}
        metrics.update({f"final.{k}": r["vs_flow"]["final"][k] for k in fields})
        metrics.update({f"cum.{k}": v for k, v in r["cum_rel_vs_flow"].items()})
        metrics.update({k: r["conv"][k] for k in ("substeps", "newton") if r["conv"][k] is not None})
        # FIM work against Flow's own Newton count. A compositional run has no Flow Newton count;
        # IMPES has no Newton loop. Both omit the ratio rather than inventing one.
        if flow_newton and r["conv"].get("newton") is not None:
            metrics["newton_ratio"] = r["conv"]["newton"] / flow_newton
        worst_summary = r.get("summary_errors", {}).get("worst", {})
        metrics.update({f"summary.{k}": worst_summary[k] for k in SUMMARY_KEYS if k in worst_summary})
        stops = entry.get("comparison_scope", {}).get("stops")
        if stops is not None:
            metrics["stop.reports"] = abs(stops["difference_reports"])
            metrics["stop.reason_differs"] = 0 if stops["same_reason"] else 1
        runs[run_id] = {"metrics": metrics, "warnings": len(r["warnings"]), "wall_ms": round(r["wall_ms"], 1)}
    pairs = {k: {"invariant": v["invariant"], **v["worst"]} for k, v in entry["pairs"].items()}
    return {"flow": {k: entry["flow"]["conv"][k] for k in ("substeps", "newton")}, "runs": runs, "pairs": pairs}


def merge_scorecard(
    existing: dict | None, measured: dict, prov: dict, prune: bool
) -> tuple[dict, int]:
    """Merge this run's cases into an existing scorecard without losing old provenance.

    A scorecard written before per-case `measured` blocks existed only had the top-level
    provenance, which described every case in the file. Copy that legacy block into each
    preserved case before the top-level block is replaced by this write's provenance, so a
    partial update cannot silently re-attribute an earlier measurement.
    """
    preserved = {}
    if existing is not None and not prune:
        legacy = existing.get("provenance")
        if legacy:
            legacy = {k: v for k, v in legacy.items() if k in ("commit", "dirty", "date", "flow", "command")}
        for case, entry in existing.get("cases", {}).items():
            entry = dict(entry)
            if "measured" not in entry and legacy:
                entry["measured"] = dict(legacy)
            preserved[case] = entry
    card = {
        "$comment": "Written by compare_small_direct.py --write-scorecard; do not edit by hand. "
        "Bands are BANDS in that script. A write merges the cases it measured and keeps the "
        "rest, because the black-oil and compositional gates update different families. See "
        "opm/reference-decks/small-direct/README.md.",
        "provenance": {**prov, "cases": sorted(measured)},
        "cases": {**preserved, **measured},
    }
    return card, len(set(preserved) - set(measured))


def case_family(entry: dict) -> str:
    """Which solver family a scorecard entry belongs to, from the run ids it covers."""
    runs = entry.get("runs", {})
    if any(run in runs for run in ("sparse", "dense", "impes")):
        return "black-oil"
    if "comp" in runs:
        return "compositional"
    return "unknown"


def coverage_error(report: dict, expected: set[str], family: str, partial: bool) -> str | None:
    """Refuse a complete run that silently dropped a case; `--case` opts into a partial run."""
    if partial:
        return None
    if not expected:
        return f"no {family} cases selected"
    missing = sorted(expected - set(report))
    if missing:
        return (
            f"incomplete {family} coverage: missing {', '.join(missing)}. "
            "Run the whole family or pass --case for an intentional partial run."
        )
    return None


def band_for(metric: str) -> tuple[float, float]:
    family, _, name = metric.rpartition(".")
    return BANDS["cum" if family == "cum" else name]


def end_state_judge(case: str, run_id: str, metric: str, scorecard: dict) -> str | None:
    """The case that bands this metric in place of `case`, or None when `case` bands it itself."""
    judge = END_STATE_JUDGED_BY.get((case, run_id)) if metric in END_STATE_METRICS else None
    row = scorecard["cases"].get(judge, {}).get("runs", {}).get(run_id, {})
    return judge if metric in row.get("metrics", {}) else None


ACCEPTANCE_KEYS = {"$comment", "summary", "stop_reports", "same_stop_reason"}


def acceptance_config_error(case: str, acceptance) -> str | None:
    """Why a scored diagnostic's `acceptance` block is incomplete, or None (#183).

    A block that names no band would print `acceptance check: OK` while checking nothing, so a
    scored diagnostic must band every summary difference it stores, the stop's report distance and
    its condition. Unknown keys are refused rather than ignored: a misspelt band is not a band.
    """
    where = f"{case}: the manifest's `acceptance`"
    if not isinstance(acceptance, dict):
        return f"{where} block is missing; a scored diagnostic must declare its bands"
    unknown = sorted(acceptance.keys() - ACCEPTANCE_KEYS)
    if unknown:
        return f"{where} has unknown key(s) {', '.join(unknown)}"
    summary = acceptance.get("summary")
    if not isinstance(summary, dict) or set(summary) != set(SUMMARY_KEYS):
        got = sorted(summary) if isinstance(summary, dict) else summary
        return f"{where} `summary` must band exactly {', '.join(SUMMARY_KEYS)}; it has {got}"
    for key, limit in summary.items():
        if isinstance(limit, bool) or not isinstance(limit, (int, float)) or not (
            np.isfinite(limit) and limit >= 0
        ):
            return f"{where} `summary.{key}` must be a finite non-negative number, not {limit!r}"
    reports = acceptance.get("stop_reports")
    if isinstance(reports, bool) or not isinstance(reports, int) or reports < 0:
        return f"{where} `stop_reports` must be a non-negative whole number of reports, not {reports!r}"
    if acceptance.get("same_stop_reason") is not True:
        return f"{where} `same_stop_reason` must be true"
    return None


def acceptance_failures(case: str, entry: dict, acceptance: dict) -> tuple[list[str], list[str]]:
    """Judge a scored diagnostic against the absolute bands its manifest entry declares (#183).

    Unlike `BANDS`, which bound drift from the last recorded run, these are the claim the
    validation document makes. `summary` limits apply to the worst difference over the compared
    reports; `stop_reports` limits how many reports apart the two shut-ins may be, and
    `same_stop_reason` requires them to fire on the same condition. A stop between reports counts
    as the report that ends its interval, so one report apart is not one interval in days: the
    days are printed beside it, unbanded. Returns (lines, failures).
    """
    lines, failures = [], []

    def judge(name: str, value: float | None, limit: float, unit: str) -> None:
        if value is None:
            failures.append(f"{case} {name}: not measured (band {limit:g}{unit})")
            return
        text = f"{case} {name}: {value:.4g}{unit}, band {limit:g}{unit}"
        lines.append(text)
        if not (value <= limit):
            failures.append(text)

    runs = entry.get("runs", {})
    worst = runs["comp"]["summary_errors"]["worst"] if "comp" in runs else {}
    for key, limit in acceptance.get("summary", {}).items():
        unit = " bar" if key.endswith("_bar") else ""
        judge(key, worst.get(key), float(limit), unit)
    stops = entry.get("comparison_scope", {}).get("stops")
    if "stop_reports" in acceptance:
        judge("stop reports apart", None if stops is None else abs(stops["difference_reports"]),
              float(acceptance["stop_reports"]), "")
        if stops is not None:
            lines.append(f"{case} stop days apart: {stops['difference_days']:+.4f} d (not banded)")
    if acceptance.get("same_stop_reason"):
        same = stops is not None and stops["same_reason"]
        lines.append(f"{case} stop condition: {'same' if same else 'different'}, band same")
        if not same:
            failures.append(f"{case} stop condition: the two shut-ins fire on different conditions")
    return lines, failures


def is_finite_number(value) -> bool:
    """A value the ratchet can compare. Every comparison with NaN is false and nothing exceeds
    infinity, so a non-finite value on either side would pass any band; Python's JSON reader
    accepts `NaN`, `Infinity` and 1e309."""
    return not isinstance(value, bool) and isinstance(value, (int, float)) and math.isfinite(value)


def unwritable_metrics(measured: dict) -> list[str]:
    """The measured values `check` would refuse as a baseline: every run metric, and p/sw/sg of
    each invariant pair. Written as-is, one would fail every later check (or, read back as
    infinity, pass any regression)."""
    bad = []
    for case, entry in measured.items():
        for run_id, run in entry["runs"].items():
            bad += [f"{case}/{run_id} {metric}: {value!r}" for metric, value in run["metrics"].items()
                    if not is_finite_number(value)]
        for pair, values in entry["pairs"].items():
            if values["invariant"]:
                bad += [f"{case}/{pair} {metric}: {values[metric]!r}" for metric in ("p", "sw", "sg")
                        if not is_finite_number(values[metric])]
    return bad


def check(
    report: dict, scorecard: dict, required: frozenset[str] = frozenset()
) -> tuple[list[str], list[str], list[str]]:
    """Ratchet the report against the scorecard. A `required` case (a scored diagnostic selected
    for an explicit check, #183) must have an entry, and every run and metric it measures must
    have a baseline; for any other case a missing baseline is only a note."""
    failures, improvements, notes = [], [], []
    missing = []

    def judge(where: str, metric: str, new: float, base: float, judged_by: str | None = None) -> None:
        for side, value in (("measured", new), ("scorecard", base)):
            if not is_finite_number(value):
                failures.append(f"{where} {metric}: {side} value {value!r} is not a finite number")
                return
        if judged_by is not None:
            # The judging case is not always measured: `--case` can select this one alone.
            judged = (f"{judged_by} judges it (END_STATE_JUDGED_BY)" if judged_by in report
                      else f"NOT JUDGED in this run; add `--case {judged_by}`")
            notes.append(f"{where} {metric}: {fmt(new)} vs scorecard {fmt(base)}, not banded here; {judged}")
            return
        r, a = band_for(metric)
        if new > base * (1 + r) + a:
            failures.append(f"{where} {metric}: {fmt(new)} vs scorecard {fmt(base)}")
        elif new < base * (1 - r) - a:
            improvements.append(f"{where} {metric}: {fmt(new)} vs scorecard {fmt(base)}")

    for case, base_case in scorecard["cases"].items():
        if case not in report:
            missing.append(case)
            continue
        now = scorecard_metrics(report[case])
        # Only black-oil cases run Flow; compositional ones are graded against committed fixtures.
        measured_with = base_case.get("measured", {}).get("flow")
        if case_family(base_case) == "black-oil" and measured_with and measured_with != flow_version():
            notes.append(f"{case}: scorecard measured with {measured_with}, this run used {flow_version()}")
        if now["flow"] != base_case["flow"]:
            baseline = base_case.get("measured") or scorecard["provenance"]
            notes.append(
                f"{case}: Flow itself changed ({now['flow']} vs {base_case['flow']}); "
                f"scorecard was measured with {baseline.get('flow')}"
            )
        for run_id, base_run in base_case["runs"].items():
            run = now["runs"].get(run_id)
            if run is None:
                failures.append(f"{case}/{run_id}: covered by the scorecard but no ResSim output")
                continue
            if run["warnings"] > base_run["warnings"]:
                failures.append(
                    f"{case}/{run_id}: {run['warnings']} solver warning(s), scorecard has {base_run['warnings']}: "
                    + "; ".join(report[case]["runs"][run_id]["warnings"][:3])
                )
            for metric, base in base_run["metrics"].items():
                new = run["metrics"].get(metric)
                if new is None:
                    failures.append(f"{case}/{run_id} {metric}: no longer reported")
                    continue
                judge(f"{case}/{run_id}", metric, new, base,
                      end_state_judge(case, run_id, metric, scorecard))
            if case in required:
                for metric in sorted(run["metrics"].keys() - base_run["metrics"].keys()):
                    failures.append(f"{case}/{run_id} {metric}: measured but has no scorecard baseline")
        for run_id in sorted(now["runs"].keys() - base_case["runs"].keys()):
            text = f"{case}/{run_id}: not in the scorecard (ungated until --write-scorecard)"
            (failures if case in required else notes).append(text)
        for pair, base_pair in base_case.get("pairs", {}).items():
            if not base_pair["invariant"] or pair not in now["pairs"]:
                continue
            for metric in ("p", "sw", "sg"):
                judge(f"{case}/{pair}", metric, now["pairs"][pair][metric], base_pair[metric])
    for case in sorted(report.keys() - scorecard["cases"].keys()):
        text = f"{case}: not in the scorecard (ungated until --write-scorecard)"
        (failures if case in required else notes).append(text)
    if missing:
        notes.append(
            f"{len(missing)} scorecard case(s) not measured in this invocation, kept: {', '.join(missing)}"
        )
    return failures, improvements, notes


def measured_text(scorecard: dict, report: dict) -> str:
    """Where the checked cases' baselines were measured. The top-level provenance describes only
    the last write, which may have covered another family, so each checked case's own block is
    used; a case written before per-case blocks existed falls back to the top level."""
    seen = []
    for case in report:
        base = scorecard["cases"].get(case)
        if base is None:
            continue
        p = base.get("measured") or scorecard["provenance"]
        text = (f"{p['commit']}{' dirty' if p['dirty'] else ''}, {p['date']}, "
                f"{p.get('flow') or 'no black-oil Flow'}")
        if text not in seen:
            seen.append(text)
    return "baselines measured at " + ("; ".join(seen) if seen else "none of the checked cases")


def fmt(v: float) -> str:
    return f"{v:.4g}" if isinstance(v, float) else str(v)


# ---- output ---------------------------------------------------------------------------------

FIELD_LABEL = {"p": "max|dp| bar", "sw": "max|dSw|", "sg": "max|dSg|", "z": "max|dz|"}
FIELD_WIDTH = {"p": 12, "sw": 9, "sg": 9, "z": 9}
FIELD_FORMAT = {"p": ".4f", "sw": ".5f", "sg": ".5f", "z": ".3e"}


def dash(v) -> str:
    return "—" if v is None else str(v)


def case_fields(entry: dict) -> list[str]:
    """The reference fields this case compares, in table order."""
    present = set()
    for run in entry["runs"].values():
        present.update(run["vs_flow"]["worst"])
    return [key for key in FIELD_KEYS if key in present]


def wall_text(entry: dict) -> str:
    wall = entry["flow"]["wall_ms"]
    if entry["flow"].get("source") == "fixture":
        return "fixture"
    return "(cached)" if wall is None else f"{wall:.1f}"


def print_shut_in_scope(case: str, entry: dict) -> None:
    scope = entry["comparison_scope"]
    stops = scope["stops"]
    labels = {"gor": "GOR", "watercut": "water-cut"}

    def stop_text(stop: dict) -> str:
        gor = ("unbounded" if stop.get("gor_unbounded")
               else "—" if stop["gor"] is None else f"{stop['gor']:.1f} m3/m3")
        return (f"{labels[stop['reason']]} shut-in at day {stop['day']:.4f}, report {stop['report']} "
                f"(water cut {stop['water_cut']:.6f}, GOR {gor})")

    if scope["reports"]:
        print(f"{case} diagnostic over {scope['reports']} reports every {scope['interval_days']:.6f} d "
              f"through day {scope['through_day']:.4f}, the earlier stop. Field differences are for "
              f"cell {scope['cell']} (zero-based).")
    else:
        print(f"{case} diagnostic: the earlier stop comes before the first report "
              f"({scope['interval_days']:.6f} d); there is no trajectory to compare.")
    between = "" if stops["ressim"]["on_report_time"] else (
        ", between reports (ResSim checks each accepted step, JutulDarcy each report)")
    print(f"JutulDarcy: {stop_text(stops['reference'])}. ResSim: {stop_text(stops['ressim'])}"
          f"{between}. ResSim - JutulDarcy = {stops['difference_days']:+.4f} d, "
          f"{stops['difference_reports']:+d} reports; "
          f"{'same' if stops['same_reason'] else 'different'} condition.")
    if not entry["runs"]:
        print()
        return
    worst = entry["runs"]["comp"]["summary_errors"]["worst"]
    print(f"Worst differences vs {entry['flow']['name']}: mean pressure {worst['mean_p_bar']:.4g} bar, "
          f"pore-volume-weighted pressure {worst['pv_mean_p_bar']:.4g} bar, "
          f"producer oil rate {worst['producer_oil_relative']:.2%}, GOR {worst['producer_gor_relative']:.2%}, "
          f"water cut {worst['producer_water_cut']:.5f} absolute.\n")


def print_diagnostic_scope(case: str, entry: dict) -> None:
    scope = entry.get("comparison_scope")
    if scope is None:
        return
    if scope.get("kind") == "shut-in":
        print_shut_in_scope(case, entry)
        return
    worst = entry["runs"]["comp"]["summary_errors"]["worst"]
    water_cut = scope["water_cut_at_cutoff"]
    reference_stop = scope["reference_stop"]
    ressim_stop = scope["ressim_stop"]
    labels = {"gor": "GOR", "watercut": "water-cut"}
    ressim_status = (f"reaches {labels[ressim_stop['reason']]} shut-in at month {ressim_stop['report']}"
                     if ressim_stop else "reaches neither shut-in limit by the cutoff")
    print(f"{case} diagnostic over {scope['reports']} of {scope['reference_reports']} reports "
          f"through day {scope['through_day']:.4f}. Field differences are for cell {scope['cell']} "
          "(zero-based).")
    print(f"JutulDarcy reaches {labels[reference_stop['reason']]} shut-in at month {reference_stop['report']}. "
          f"ResSim {ressim_status}. At the cutoff, water cut is ResSim {water_cut['ressim']:.6f} "
          f"and JutulDarcy {water_cut['reference']:.6f} (limit {scope['stop_limits']['watercut']:.6f}).")
    print(f"Worst differences vs {entry['flow']['name']}: mean pressure {worst['mean_p_bar']:.4g} bar, "
          f"producer oil rate {worst['producer_oil_relative']:.2%}, GOR {worst['producer_gor_relative']:.2%}, "
          f"water cut {worst['producer_water_cut']:.5f} absolute.\n")


def print_text(report: dict) -> None:
    for case, e in report.items():
        f = e["flow"]["conv"]
        fields = case_fields(e)
        field_header = " ".join(f"{FIELD_LABEL[k]:>{FIELD_WIDTH[k]}}" for k in fields)
        print(f"\n{case}")
        print_diagnostic_scope(case, e)
        name = e["flow"].get("name", "Flow")
        print(f"  {'':11} {'substeps':>9} {'newton':>8} {'cuts/retries':>13} {'wall ms':>9}"
              f" {field_header}  cumulative rel. diff vs {name}")
        print(f"  {name:11} {dash(f['substeps']):>9} {dash(f['newton']):>8} {dash(f['retries']):>13} "
              f"{wall_text(e):>9}")
        for run_id, b in e["runs"].items():
            w = b["vs_flow"]["worst"]
            c = b["conv"]
            cum = "  ".join(f"{k} {v:.2%}" for k, v in b["cum_rel_vs_flow"].items())
            values = " ".join(f"{w[k]:>{FIELD_WIDTH[k]}{FIELD_FORMAT[k]}}" for k in fields)
            print(f"  {LABELS.get(run_id, run_id):11} {dash(c['substeps']):>9} {dash(c['newton']):>8} "
                  f"{dash(c['retries']):>13} {b['wall_ms']:>9.1f} {values}  {cum}")
            for warning in b["warnings"][:3]:
                print(f"  {'':11} warning: {warning}")
        for pair, p in e["pairs"].items():
            w = p["worst"]
            print(f"  {pair.replace('_', ' ')}, worst over reports: |dp| {w['p']:.2e} bar  "
                  f"|dSw| {w['sw']:.2e}  |dSg| {w['sg']:.2e}")


def markdown_field(key: str) -> str:
    name = {"p": "p", "sw": "Sw", "sg": "Sg", "z": "z"}[key]
    return f"max \\|Δ{name}\\| bar" if key == "p" else f"max \\|Δ{name}\\|"


def print_markdown(report: dict) -> None:
    reference = next(iter(report.values()))["flow"].get("name", "Flow")
    fields = next((case_fields(e) for e in report.values() if e["runs"]), [])
    for case, entry in report.items():
        print_diagnostic_scope(case, entry)
    print("| Case | Simulator | Substeps | Newton | Retries / cuts | Wall ms | "
          + " | ".join(markdown_field(k) for k in fields) + f" | Cumulatives vs {reference} |")
    print("|---|---|---|---|---|---|" + "---|" * len(fields) + "---|")
    for case, e in report.items():
        f = e["flow"]["conv"]
        wall = e["flow"]["wall_ms"]
        empty = " | ".join("" for _ in fields)
        name = e["flow"].get("name", "Flow")
        print(f"| {case} | {name} | {dash(f['substeps'])} | {dash(f['newton'])} | {dash(f['retries'])} | "
              f"{'' if wall is None else f'{wall:.0f}'} | {empty} | |")
        for run_id, b in e["runs"].items():
            w = b["vs_flow"]["worst"]
            c = b["conv"]
            cum = ", ".join(f"{k} {v:.2%}" for k, v in b["cum_rel_vs_flow"].items())
            values = " | ".join(f"{w[k]:.3g}" if k == "p" else f"{w[k]:.2g}" for k in fields)
            print(f"| | ResSim {LABELS.get(run_id, run_id)} | {dash(c['substeps'])} | "
                  f"{dash(c['newton'])} | {dash(c['retries'])} | {b['wall_ms']:.0f} | {values} | {cum} |")
    print()
    print("| Case | Pair | max \\|Δp\\| bar | max \\|ΔSw\\| | max \\|ΔSg\\| |")
    print("|---|---|---|---|---|")
    for case, e in report.items():
        for pair, p in e["pairs"].items():
            w = p["worst"]
            print(f"| {case} | {pair.replace('_', ' ')} | {w['p']:.2g} | {w['sw']:.2g} | {w['sg']:.2g} |")


def main() -> int:
    parser = argparse.ArgumentParser()
    parser.add_argument("--ressim-dir", required=True, type=Path)
    parser.add_argument("--flow-dir", type=Path,
                        help="Flow output root; a case whose deck is unchanged is not re-run")
    parser.add_argument("--comp-reference-dir", type=Path,
                        help="compositional fixture root (holds trajectory_cases.json); replaces --flow-dir")
    parser.add_argument("--case", action="append")
    parser.add_argument("--json", type=Path)
    parser.add_argument("--markdown", action="store_true", help="print tables ready for a README")
    parser.add_argument("--inventory-check", action="store_true",
                        help="require independent IMPES component accounting to close within 1e-8")
    parser.add_argument("--deck-dir", action="append", type=Path,
                        help="deck root(s); repeat to combine trees (default: small-direct plus the "
                             "generated wasm-preset directories)")
    parser.add_argument("--scorecard", type=Path)
    mode = parser.add_mutually_exclusive_group()
    mode.add_argument("--check", action="store_true", help="fail on a regression against --scorecard")
    mode.add_argument("--write-scorecard", action="store_true",
                      help="merge this run's cases into --scorecard")
    parser.add_argument("--prune-scorecard", action="store_true",
                        help="with --write-scorecard, drop cases this run did not measure")
    parser.add_argument("--provenance-command", default="bash scripts/validate-cross-solver.sh --update",
                        help="command recorded as having measured the scorecard")
    args = parser.parse_args()
    if (args.check or args.write_scorecard) and not args.scorecard:
        parser.error("--check and --write-scorecard need --scorecard")
    if args.prune_scorecard and not args.write_scorecard:
        parser.error("--prune-scorecard needs --write-scorecard")
    if args.comp_reference_dir is None and args.flow_dir is None:
        parser.error("--flow-dir or --comp-reference-dir is required")

    scorecard = None
    if args.scorecard and args.scorecard.exists():
        scorecard = json.loads(args.scorecard.read_text())

    if args.comp_reference_dir:
        family = "compositional"
        manifest, diagnostics = comp_manifest(args.comp_reference_dir)
        candidates = set(manifest)
        cases = args.case or list(manifest)
        unknown = sorted(set(cases) - candidates - diagnostics.keys())
        if unknown:
            parser.error(f"not in trajectory_cases.json: {', '.join(unknown)}")
        selected = set(cases) & diagnostics.keys()
        if selected and len(cases) != 1:
            raise SystemExit("a compositional diagnostic must be selected alone")
        # A diagnostic is scored only when its manifest entry opts in (#183); the others stay
        # ungraded comparisons.
        if selected and (args.check or args.write_scorecard) and not diagnostics[cases[0]].get("scored"):
            raise SystemExit("a compositional diagnostic without `scored` cannot be graded on the scorecard")
        if selected and args.prune_scorecard:
            raise SystemExit("--prune-scorecard would drop every other case; a diagnostic merges alone")
        # Check the bands before the comparison, so an incomplete block never reports OK.
        for case in selected:
            entry = diagnostics[case]
            if entry.get("scored") or "acceptance" in entry:
                error = acceptance_config_error(case, entry.get("acceptance"))
                if error:
                    raise SystemExit(error)
    else:
        family = "black-oil"
        diagnostics = {}
        args.deck_dir = args.deck_dir or list(DECK_ROOTS)
        candidates = discovered_deck_cases(args.deck_dir)
        cases = args.case or sorted(candidates)

    # A complete run must cover the whole family. A case can be absent from this invocation's
    # manifest/deck tree and still be in the committed scorecard; silently dropping it would turn
    # the ratchet off for that case. `--case` is the explicit opt-in to a partial run, and
    # `--prune-scorecard` is the explicit opt-in to retiring cases.
    expected = set(cases) if args.case else set(candidates)
    if scorecard is not None and not args.prune_scorecard:
        # A scored diagnostic is graded only when it is selected: its replay is too slow for the
        # complete run CI makes, so its scorecard entry is not part of that run's coverage. Only
        # `scored` ones: listing a graded case as a plain diagnostic must not drop it silently.
        expected |= {
            case for case, entry in scorecard.get("cases", {}).items()
            if case_family(entry) == family and not diagnostics.get(case, {}).get("scored")
        }

    if args.comp_reference_dir:
        if len(cases) == 1 and cases[0] in diagnostics:
            case = cases[0]
            entry = diagnostics[case]
            compare = DIAGNOSTIC_FORMATS.get(entry.get("format"))
            if compare is None:
                raise SystemExit(f"{case}: unsupported diagnostic format {entry.get('format')!r}")
            report = {case: compare(entry, args.ressim_dir)}
        else:
            report = {case: compare_comp_case(case, manifest[case], args) for case in cases}
    else:
        report = {case: compare_case(case, args) for case in cases}

    error = coverage_error(report, expected, family, bool(args.case))
    if error:
        raise SystemExit(error)

    if args.markdown:
        print_markdown(report)
    else:
        print_text(report)
    if args.json:
        args.json.write_text(json.dumps(report, indent=2) + "\n")

    if args.inventory_check:
        failures = []
        checked = 0
        if args.markdown:
            print("\n| Case | IMPES water / initial | IMPES oil / produced | IMPES gas / scale |")
            print("|---|---|---|---|")
        for case, entry in report.items():
            for run_id, run in entry["runs"].items():
                if run["solver"] != "impes":
                    continue
                checked += 1
                error = run["inventory_relative_error"]
                if error is None:
                    failures.append(f"{case}/{run_id}: missing independent inventory capture")
                    continue
                if args.markdown:
                    print(f"| {case} | {error['water']:.3e} | {error['oil']:.3e} | {error['gas']:.3e} |")
                for phase, value in error.items():
                    if not np.isfinite(value) or value > 1e-8:
                        failures.append(f"{case}/{run_id}: {phase} inventory error {value:.3e}")
        if checked == 0:
            failures.append("no IMPES run was checked")
        if failures:
            print("\nInventory check: FAILED\n" + "\n".join(failures))
            return 1
        print("\nInventory check: OK")

    sensitivity_lines, sensitivity_failures = sensitivity_checks(report)
    if sensitivity_lines or sensitivity_failures:
        print("\nsensitivity checks (SENSITIVITY_CHECKS):")
        for line in sensitivity_lines:
            print(f"  {line}")
        for failure in sensitivity_failures:
            print(f"  OUTSIDE BAND: {failure}")
        print(f"sensitivity check: {'FAILED' if sensitivity_failures else 'OK'}")

    diagnostic = cases[0] if len(cases) == 1 and cases[0] in diagnostics else None
    acceptance_failed = bool(sensitivity_failures)
    if diagnostic:
        acceptance = diagnostics[diagnostic].get("acceptance")
        if acceptance:
            lines, failures = acceptance_failures(diagnostic, report[diagnostic], acceptance)
            print(f"\nacceptance bands ({args.comp_reference_dir / 'trajectory_cases.json'}):")
            for line in lines:
                print(f"  {line}")
            for failure in failures:
                print(f"  OUTSIDE BAND: {failure}")
            acceptance_failed = acceptance_failed or bool(failures)
            if failures:
                print(f"acceptance check: FAILED ({len(failures)} outside band)")
            else:
                print("acceptance check: OK")
    # A baseline is never recorded outside the acceptance or sensitivity bands; a check still
    # reports the ratchet.
    if acceptance_failed and not args.check:
        return 1

    if args.write_scorecard:
        if args.case and not diagnostic:
            parser.error("--write-scorecard records every case; drop --case")
        measured = {case: scorecard_metrics(e) for case, e in report.items()}
        bad = unwritable_metrics(measured)
        if bad:
            print(f"\nscorecard not written: {len(bad)} measured value(s) are not finite numbers")
            for line in bad:
                print(f"  {line}")
            return 1
        prov = provenance(
            args.provenance_command,
            black_oil=any(case_family(entry) == "black-oil" for entry in measured.values()),
        )
        for entry in measured.values():
            entry["measured"] = dict(prov)
        card, kept = merge_scorecard(scorecard, measured, prov, args.prune_scorecard)
        if prov["dirty"]:
            print("\nwarning: tracked files are modified; this scorecard is provisional until "
                  "re-written on a committed tree", file=sys.stderr)
        if kept:
            print(f"\nkept {kept} case(s) from the existing scorecard")
        args.scorecard.write_text(json.dumps(card, indent=2, allow_nan=False) + "\n")
        print(f"\nscorecard written: {args.scorecard}")
    elif args.check:
        if scorecard is None:
            parser.error(f"{args.scorecard}: no scorecard to check")
        required = frozenset([diagnostic]) if diagnostic else frozenset()
        failures, improvements, notes = check(report, scorecard, required)
        print(f"\nscorecard: {args.scorecard}, {measured_text(scorecard, report)}")
        for n in notes:
            print(f"  note: {n}")
        for i in improvements:
            print(f"  improved: {i}")
        for f in failures:
            print(f"  REGRESSION: {f}")
        if improvements and not failures:
            print("  Improvements past the band: record them with --write-scorecard on a committed tree.")
        if failures:
            print(f"cross-solver check: FAILED ({len(failures)} regression(s))")
            return 1
        print("cross-solver check: OK")
    return 1 if acceptance_failed else 0


if __name__ == "__main__":
    raise SystemExit(main())
