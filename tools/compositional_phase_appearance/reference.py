#!/usr/bin/env python3
"""Oracle 2 of #218: `flowexp_comp` on every fluid x BHP x timestep level of the ladder.

Each deck is derived from the committed `depletion/bhp/DEPLETION.DATA` by asserted
substitutions, run by the pinned `flowexp_comp`, and reduced to one compact fixture. The
component inventories, and so the cumulative production, come from OPM's own PTFlash at the
reference's own `(p, z)`: ResSim's EOS never touches this file.

Every run is made at `NEWTON_TOLERANCE`, and only a run that completes there referees; the judge
sends the rest to JutulDarcy. Close to the saturation pressure many abort. Each is also tried at the
simulator's default, which is not converged enough to referee a 1e-4 composition band; that
outcome is recorded and never judges. Nothing between the two completes any of the aborted runs,
and 1e-6 completes most of them but moves the pressure by up to 0.08 bar.

Usage:  python3 tools/compositional_phase_appearance/reference.py [--check] [--keep DIR]
"""

from __future__ import annotations

import argparse
import json
import os
import re
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

from ptflash import REFERENCE, ROOT, STUDY, PtFlash, check, load, matched

sys.path.insert(0, str(ROOT / "tools" / "opm_compositional"))
import extract_reference as ex  # noqa: E402

SOURCE_DECK = ROOT / "opm" / "compositional" / "depletion" / "bhp" / "DEPLETION.DATA"
PORE_VOLUME_M3 = 1.0e4
SURFACE = (1.0, 288.15)  # STCOND 15.0 1.0
# The restart is single precision, so one short late step's production is mostly rounding. The
# surface liquid is accumulated over chunks that each produce at least this share of the cell.
SURFACE_CHUNK = 1e-3
DEFAULT_NEWTON_TOLERANCE = "1e-7"
NEWTON_TOLERANCE = "1e-10"
COLUMNS = ["time_days", "pressure_bar", "sgas", "x0", "x1", "x2", "y0", "y1", "y2",
           "z0", "z1", "z2", "produced0_mol", "produced1_mol", "produced2_mol",
           "surface_liquid_m3", "fopt_sm3", "end_rate_mol_per_day"]


def substitute(text: str, old: str, new: str) -> str:
    if text.count(old) != 1:
        raise SystemExit(f"expected exactly one {old!r} in {SOURCE_DECK}, found {text.count(old)}")
    return text.replace(old, new)


def block(keyword: str, values: list[str]) -> str:
    return f"{keyword}\n" + "\n".join(values) + "\n/"


def deck(study: dict, variant: dict, fluid: str, split: int) -> str:
    text = SOURCE_DECK.read_text()
    text = substitute(text, "PROD OPEN BHP 5* 80 /", f"PROD OPEN BHP 5* {variant['bhp_bar']!r} /")
    tsteps = "\n".join(f"    {b['steps'] * split}*{b['dt_days'] / split!r}"
                       for b in variant["batches"])
    text = substitute(text, "TSTEP\n    20*1.0\n/", f"TSTEP\n{tsteps}\n/")
    for keyword, field, scale in (("ACF", "acentric", 1.0), ("PCRIT", "pc_bar", 1.0),
                                  ("TCRIT", "tc_k", 1.0), ("MW", "molar_mass_g", 1.0),
                                  ("VCRIT", "vc_m3_per_kmol", 1.0)):
        found = re.search(rf"^{keyword}\n(.*?)/", text, re.MULTILINE | re.DOTALL)
        values = [c[field] * scale for c in study["fluids"][fluid]]
        if fluid == "deck":
            # The study's table must be the deck's own, not a transcription that drifted.
            if [float(v) for v in found.group(1).split()] != values:
                raise SystemExit(f"study.json's deck fluid disagrees with the deck's {keyword}")
        else:
            text = substitute(text, found.group(0), block(keyword, [repr(v) for v in values]))
    return text


def report_times(variant: dict, split: int) -> list[tuple[float, bool]]:
    """Every timestep's end, and whether it is a report time all levels share."""
    out, start = [], 0.0
    for b in variant["batches"]:
        for i in range(1, b["steps"] * split + 1):
            out.append((start + i * b["dt_days"] / split, i % split == 0))
        start += b["steps"] * b["dt_days"]
    return out


def run(study: dict, variant: dict, fluid: str, split: int, work: Path, oracle: PtFlash,
        binary: str) -> dict:
    """The run at `NEWTON_TOLERANCE`, with the outcome of both tolerances."""
    tried = {t: attempt(study, variant, fluid, split, t, work, oracle, binary)
             for t in (NEWTON_TOLERANCE, DEFAULT_NEWTON_TOLERANCE)}
    kept = tried[NEWTON_TOLERANCE]
    return {**kept, "newton_tolerance": NEWTON_TOLERANCE,
            "attempts": {t: {"steps_written": r["steps_written"],
                             "steps_accepted": r["steps_accepted"], "exit_code": r["exit_code"],
                             "first_two_phase_days": next(
                                 (row[0] for row in r["rows"] if row[2] > 0), None),
                             **spread(kept, r)} for t, r in tried.items()}}


def spread(kept: dict, other: dict) -> dict:
    """How far another tolerance's trajectory is from the kept one, over their shared times."""
    p, z = COLUMNS.index("pressure_bar"), COLUMNS.index("z0")
    at = {row[0]: row for row in other["rows"]}
    pairs = [(row, at[row[0]]) for row in kept["rows"] if row[0] in at]
    dp = max(abs(a[p] - b[p]) for a, b in pairs)
    dz = max(abs(a[k] - b[k]) for a, b in pairs for k in range(z, z + 3))
    return {"max_dp_bar": float(f"{dp:.3g}"), "max_dz": float(f"{dz:.3g}")}


def surface_liquid(oracle: PtFlash, components: list[dict], moles: list[list[float]]) -> dict:
    """Cumulative stock-tank liquid by index into `moles`, the cell's inventory from the start.

    OPM's own flash at STCOND of what each chunk of steps produced. Only a chunk's end is known.
    """
    chunks, last = [], 0
    for i in range(1, len(moles)):
        gone = [a - b for a, b in zip(moles[last], moles[i])]
        if sum(gone) >= SURFACE_CHUNK * sum(moles[0]) or i == len(moles) - 1:
            chunks.append((i, gone))
            last = i
    usable = [c for c in chunks if min(c[1]) > 0]
    flashed = oracle.flash(components, [(*SURFACE, [g / sum(gone) for g in gone])
                                        for _, gone in usable])
    total, at = 0.0, {}
    for (end, gone), f in zip(usable, flashed):
        if f["status"] != "ok":
            raise SystemExit("PTFlash failed on a produced stream")
        total += sum(gone) * f["L"] * f["vm_liquid"]
        at[end] = total
    return at


def attempt(study: dict, variant: dict, fluid: str, split: int, tolerance: str, work: Path,
            oracle: PtFlash, binary: str) -> dict:
    run_dir = work / f"{fluid}-{variant['key']}-{split}-{tolerance}"
    run_dir.mkdir()
    (run_dir / "RUN.DATA").write_text(deck(study, variant, fluid, split))
    # The output thread shares stdout and can write into the middle of a "Time step N done." line,
    # which the count below then misses. Without it the results are the same, byte for byte.
    done = subprocess.run([binary, "RUN.DATA", f"--newton-tolerance={tolerance}",
                           "--enable-async-ecl-output=false"], cwd=run_dir,
                          capture_output=True, text=True,
                          env={**os.environ, "OMP_NUM_THREADS": "1"})
    (run_dir / "run.log").write_text(done.stdout + done.stderr)
    subprocess.run([ex.opm_tool("OPM_CONVERTECL"), "RUN.UNRST"], cwd=run_dir, check=True,
                   capture_output=True)
    steps = [s for s in ex.parse_formatted_restart(run_dir / "RUN.FUNRST") if "PRESSURE" in s]
    times = report_times(variant, split)
    # Substeps count too, so a cut step shows as more than one per report.
    accepted = len(re.findall(r"Time step \d+ done\.", done.stdout))
    if accepted < len(steps):
        raise SystemExit(f"{run_dir.name}: counted {accepted} timesteps for {len(steps)} reports")
    summary = ex.read_summary(run_dir / "RUN.SMSPEC", ["WBHP:PROD", "FOPT"])

    t_k = study["temperature_c"] + 273.15
    components = study["fluids"][fluid]
    states = [(study["payload"]["initial_pressure_bar"], study["payload"]["initial_composition"])]
    for s in steps:
        z = [s[f"ZMF{i}"][0] for i in (1, 2, 3)]
        total = sum(z)
        states.append((s["PRESSURE"][0], [v / total for v in z]))
    # A vector that comes back zero or unpopulated must stop the study, not be compared.
    for s in steps:
        if not (s["PRESSURE"][0] > 0 and s["SOIL"][0] > 0
                and abs(s["SOIL"][0] + s["SGAS"][0] - 1) < 1e-5
                and all(s[f"{v}{i}"][0] > 0 for v in ("XMF", "YMF", "ZMF") for i in (1, 2, 3))):
            raise SystemExit(f"{run_dir.name}: an unpopulated restart vector in {s}")

    moles = []
    for (_, z), f in zip(states, oracle.flash(components, [(p, t_k, z) for p, z in states])):
        if f["status"] != "ok":
            raise SystemExit(f"{run_dir.name}: PTFlash failed on a reference state")
        volume = f["L"] * f["vm_liquid"] + (1 - f["L"]) * f["vm_vapour"]
        moles.append([PORE_VOLUME_M3 / volume * v for v in z])

    at = surface_liquid(oracle, components, moles)

    rows = []
    for i, (s, (time, shared)) in enumerate(zip(steps, times)):
        previous = times[i - 1][0] if i else 0.0
        appearance = s["SGAS"][0] > 0 and (i == 0 or steps[i - 1]["SGAS"][0] == 0)
        before = s["SGAS"][0] == 0 and i + 1 < len(steps) and steps[i + 1]["SGAS"][0] > 0
        if not (shared or appearance or before):
            continue
        rows.append([round(time, 9), s["PRESSURE"][0], s["SGAS"][0],
                     *(s[f"{v}{k}"][0] for v in ("XMF", "YMF", "ZMF") for k in (1, 2, 3)),
                     *(float(f"{a - b:.7g}") for a, b in zip(moles[0], moles[i + 1])),
                     # Only a chunk's end has a surface volume; elsewhere it is not known.
                     float(f"{at[i + 1]:.7g}") if (i + 1) in at else None,
                     summary["FOPT"][i],
                     # The last step's own rate, which is what a backward-Euler step ends at.
                     float(f"{(sum(moles[i]) - sum(moles[i + 1])) / (time - previous):.6g}")])
    return {
        "fluid": fluid, "variant": variant["key"], "split": split,
        "steps_requested": len(times), "steps_written": len(steps),
        "steps_accepted": accepted,
        "exit_code": done.returncode,
        "worst_bhp_error_bar": max(abs(v - variant["bhp_bar"]) for v in summary["WBHP:PROD"]),
        "rows": rows,
    }


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--check", action="store_true")
    parser.add_argument("--keep", type=Path, help="leave the decks and run directories here")
    args = parser.parse_args()

    study = load(STUDY)
    env = subprocess.run(
        ["bash", "-c", f"source {ROOT}/tools/opm_compositional/opm-env.sh && opm_runtime_loads "
                       "&& env -0 | grep -zE '^(FLOWEXP_COMP|OPM_)'"],
        check=True, capture_output=True, text=True).stdout
    os.environ.update(line.split("=", 1) for line in env.split("\0") if line)

    with tempfile.TemporaryDirectory() as tmp:
        work = args.keep or Path(tmp)
        work.mkdir(parents=True, exist_ok=True)
        oracle = PtFlash(work)
        jobs = [(v, f, n) for f in study["fluids"] for v in study["variants"]
                for n in study["levels"]]
        with ThreadPoolExecutor(max_workers=os.cpu_count()) as pool:
            runs = list(pool.map(lambda j: run(study, *j, work, oracle,
                                               os.environ["FLOWEXP_COMP"]), jobs))
    for r in runs:
        first = next((row for row in r["rows"] if row[2] > 0), None)
        print(f"{r['fluid']:7}{r['variant']} /{r['split']:<3}"
              f"steps of {r['steps_requested']} "
              f"{ {t: a['steps_written'] for t, a in r['attempts'].items()} }; first two-phase "
              f"{first[:3] if first else None}; final {r['rows'][-1][:3]}")
    header = json.dumps({
        "schema": "ressim-phase-appearance-reference/1",
        "command": "python3 tools/compositional_phase_appearance/reference.py",
        "simulator": "flowexp_comp, OPM release/2026.04/final, self-built "
                     "(tools/opm_compositional/build-flowexp-comp.sh)",
        "columns": COLUMNS,
    }, indent=1)
    body = ",\n".join(
        "  " + json.dumps({k: v for k, v in r.items() if k != "rows"})[:-1] + ', "rows": [\n   '
        + ",\n   ".join(json.dumps(row, separators=(",", ":")) for row in r["rows"]) + "]}"
        for r in runs)
    text = f'{header[:-2]},\n "runs": [\n{body}\n ]\n}}\n'
    json.loads(text)
    if args.check:
        check(REFERENCE, text)
    else:
        REFERENCE.write_text(text)
        print(f"wrote {REFERENCE}")


if __name__ == "__main__":
    main()
