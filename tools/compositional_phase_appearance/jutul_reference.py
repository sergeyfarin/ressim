#!/usr/bin/env python3
"""#218's fallback trajectory reference: JutulDarcy where `flowexp_comp` cannot referee.

Runs `jutul_reference.jl` on the whole ladder and keeps, in `reference.json`'s row format, the runs
`flowexp_comp` aborts on or does not bracket the onset of. Every other run only calibrates the two
references against each other, and is reduced to its worst differences.

The surface liquid is OPM's PTFlash at STCOND of what Jutul's cell lost, as in `reference.py`.

Usage:  python3 tools/compositional_phase_appearance/jutul_reference.py [--check] [--raw FILE]
Needs `julia` 1.12 with `tools/jutul` instantiated (JULIA overrides the command) and the pinned OPM.
"""

from __future__ import annotations

import argparse
import json
import os
import shlex
import subprocess
import tempfile
from pathlib import Path

from ptflash import FALLBACK, HERE, REFERENCE, ROOT, SATURATION, STUDY, PtFlash, load, matched
from reference import COLUMNS, report_times, surface_liquid

AT = {c: i for i, c in enumerate(COLUMNS)}


def rounded(value: float) -> float:
    """Nine digits: far finer than any band, coarse enough to reproduce on another machine."""
    return float(f"{value:.9g}")


def reduce(run: dict, variant: dict, components: list[dict], oracle: PtFlash) -> dict:
    """One Jutul run as a `reference.json` run. It has no phase compositions."""
    states, times = run["states"], report_times(variant, run["split"])
    if len(states) == len(times) and run["worst_ministeps"] != 1:
        raise SystemExit(f"{run['fluid']} {run['variant']} /{run['split']}: a step was cut")
    surface = surface_liquid(oracle, components,
                             [run["initial_moles"], *(s["moles"] for s in states)])
    rows, held = [], sum(run["initial_moles"])
    for i, (s, (time, shared)) in enumerate(zip(states, times)):
        event = s["sg"] > 0 and (i == 0 or states[i - 1]["sg"] == 0)
        before = s["sg"] == 0 and i + 1 < len(states) and states[i + 1]["sg"] > 0
        left = sum(s["moles"])
        if shared or event or before:
            row = dict.fromkeys(COLUMNS)
            row.update(time_days=round(time, 9), pressure_bar=rounded(s["p"]),
                       sgas=rounded(s["sg"]),
                       end_rate_mol_per_day=float(
                           f"{(held - left) / (time - (times[i - 1][0] if i else 0.0)):.6g}"))
            if i + 1 in surface:
                row["surface_liquid_m3"] = float(f"{surface[i + 1]:.7g}")
            for c in range(3):
                row[f"z{c}"] = rounded(s["z"][c])
                row[f"produced{c}_mol"] = float(
                    f"{run['initial_moles'][c] - s['moles'][c]:.7g}")
            rows.append([row[c] for c in COLUMNS])
        held = left
    return {"fluid": run["fluid"], "variant": run["variant"], "split": run["split"],
            "steps_requested": len(times), "steps_written": len(states),
            "steps_accepted": len(states), "exit_code": 0,  # The `.jl` stops on a cut step.
            "rows": rows}


def onset(run: dict) -> tuple | None:
    rows = run["rows"]
    i = next((i for i, r in enumerate(rows) if r[AT["sgas"]] > 0), None)
    return None if i is None else (rows[i - 1][AT["pressure_bar"]], rows[i][AT["time_days"]])


def cannot_referee(flow: dict, saturation_bar: float) -> str | None:
    if not matched(flow):
        return "flowexp_comp aborts" if flow["exit_code"] else "flowexp_comp cuts a step"
    event = onset(flow)
    if event and event[0] < saturation_bar:
        return "flowexp_comp is single-phase below its own saturation pressure"
    return None


def difference(a: dict, b: dict) -> dict:
    at = {r[0]: r for r in b["rows"]}
    pairs = [(r, at[r[0]]) for r in a["rows"] if r[0] in at]
    worst = lambda names: float(  # noqa: E731
        f"{max(abs(x[AT[n]] - y[AT[n]]) for x, y in pairs for n in names):.2g}")
    ea, eb = onset(a), onset(b)
    return {"max_dp_bar": worst(["pressure_bar"]), "max_dsg": worst(["sgas"]),
            "max_dz": worst(["z0", "z1", "z2"]),
            "same_onset_step": (ea and ea[1]) == (eb and eb[1])}


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--raw", type=Path, help="reuse this output of jutul_reference.jl")
    args = parser.parse_args()
    study, saturation = load(STUDY), load(SATURATION)
    with tempfile.TemporaryDirectory() as tmp:
        raw = args.raw or Path(tmp) / "raw.json"
        if not args.raw:
            julia = shlex.split(os.environ.get("JULIA", "julia +1.12"))
            subprocess.run([*julia, f"--project={ROOT / 'tools' / 'jutul'}",
                            str(HERE / "jutul_reference.jl"), str(raw)], check=True)
        jutul = json.loads(raw.read_text())
        oracle = PtFlash(Path(tmp))
        variants = {v["key"]: v for v in study["variants"]}
        reduced = [reduce(run, variants[run["variant"]], study["fluids"][run["fluid"]], oracle)
                   for run in jutul["runs"]]
    flow = {(r["fluid"], r["variant"], r["split"]): r for r in load(REFERENCE)["runs"]}
    kept, agreement = [], []
    for ours in reduced:
        key = (ours["fluid"], ours["variant"], ours["split"])
        why = cannot_referee(flow[key], saturation["fluids"][key[0]]["saturation_bar"])
        if why:
            kept.append({"why": why, **ours})
        if matched(flow[key]):
            agreement.append({"run": f"{key[0]} {key[1]} /{key[2]}", **difference(ours, flow[key])})
    header = json.dumps({
        "schema": "ressim-phase-appearance-reference/1",
        "command": "python3 tools/compositional_phase_appearance/jutul_reference.py",
        "simulator": f"JutulDarcy {jutul['jutuldarcy']}, Julia {jutul['julia']} (tools/jutul)",
        "columns": COLUMNS}, indent=1)
    body = ",\n".join(
        "  " + json.dumps({k: v for k, v in r.items() if k != "rows"})[:-1] + ', "rows": [\n   '
        + ",\n   ".join(json.dumps(row, separators=(",", ":")) for row in r["rows"]) + "]}"
        for r in kept)
    calibration = ",\n".join("  " + json.dumps(a) for a in agreement)
    text = (f'{header[:-2]},\n "agreement_with_flowexp_comp": [\n{calibration}\n ],\n'
            f' "runs": [\n{body}\n ]\n}}\n')
    json.loads(text)
    print(f"{len(kept)} fallback runs, {len(agreement)} calibration runs; worst difference "
          f"{max(a['max_dp_bar'] for a in agreement)} bar, onset step differs on "
          f"{[a['run'] for a in agreement if not a['same_onset_step']]}")
    if args.check:
        if FALLBACK.read_text() != text:
            raise SystemExit(f"{FALLBACK.name} does not reproduce")
        print(f"{FALLBACK.name} reproduces")
    else:
        FALLBACK.write_text(text)
        print(f"wrote {FALLBACK}")


if __name__ == "__main__":
    main()
