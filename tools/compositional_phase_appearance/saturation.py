#!/usr/bin/env python3
"""Oracle 1 of #218: the initial mixture's saturation pressure, from OPM's PTFlash.

Bisects PTFlash's stability verdict to 1e-8 bar for both fluids. It also records where the
vapour trial's Michelsen sum is exactly one: OPM calls a mixture unstable only once the sum
exceeds 1 + 1e-5, which puts its verdict a little below the thermodynamic saturation pressure.

The build is checked against the committed PTFlash fixture first, so a wrong fluid table cannot
pass for a different saturation pressure.

Usage:  python3 tools/compositional_phase_appearance/saturation.py [--check]
"""

from __future__ import annotations

import json
import sys
import tempfile
from pathlib import Path

from ptflash import ROOT, SATURATION, STUDY, PtFlash, load


def check_against_fixture(oracle: PtFlash, pinned: list[dict]) -> float:
    fixture = load(ROOT / "opm" / "compositional" / "ptflash_fixtures.json")
    systems = fixture["systems"]
    systems = systems.values() if isinstance(systems, dict) else systems
    states = [s for system in systems for s in system["states"]
              if s["id"].startswith("ternary_bhpdep_")]
    if len(states) != 4:
        raise SystemExit("expected the four ternary_bhpdep_* fixture states")
    ours = oracle.flash(pinned, [(s["pressure_pa"] / 1e5, s["temperature_k"], s["z"])
                                 for s in states])
    worst = max(abs(a["L"] - b["L_liquid"]) for a, b in zip(ours, states))
    if worst > 1e-8:
        raise SystemExit(f"this build differs from ptflash_fixtures.json by {worst:.2e} in L")
    return worst


def main() -> None:
    study = load(STUDY)
    t_k = study["temperature_c"] + 273.15
    z = study["payload"]["initial_composition"]
    out = {
        "schema": "ressim-phase-appearance-saturation/1",
        "command": "python3 tools/compositional_phase_appearance/saturation.py",
        "opm": "release/2026.04/final, self-built (tools/opm_compositional/build-flowexp-comp.sh)",
        "temperature_k": t_k,
        "z": z,
        "bisection_tolerance_bar": 1e-8,
        "fluids": {},
    }
    with tempfile.TemporaryDirectory() as work:
        oracle = PtFlash(Path(work))
        worst = check_against_fixture(oracle, study["fluids"]["pinned"])
        print(f"L on the committed fixture's four depletion states: within {worst:.1e}")
        for name, components in study["fluids"].items():
            r = oracle.saturation(components, study["saturation_bracket_bar"][0],
                                  study["saturation_bracket_bar"][1], t_k, z)
            # Rounded to the bisection tolerance, so the file does not depend on the last bits.
            out["fluids"][name] = {
                "ptflash_verdict_bar": round(sum(r["stability_verdict_pa"]) / 2e5, 7),
                "saturation_bar": round(sum(r["trial_sum_one_pa"]) / 2e5, 7),
            }
            print(name, out["fluids"][name])
    text = json.dumps(out, indent=1) + "\n"
    if "--check" in sys.argv[1:]:
        if SATURATION.read_text() != text:
            raise SystemExit(f"{SATURATION} does not reproduce:\n{text}")
        print(f"{SATURATION.name} reproduces")
    else:
        SATURATION.write_text(text)
        print(f"wrote {SATURATION}")


if __name__ == "__main__":
    main()
