"""Build and call `ptflash_states.cpp`, OPM's PTFlash as a state oracle (#218)."""

from __future__ import annotations

import json
import subprocess
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
HERE = Path(__file__).resolve().parent
CASE_DIR = ROOT / "opm" / "compositional" / "depletion" / "appearance"
STUDY = CASE_DIR / "study.json"
SATURATION = CASE_DIR / "saturation_pressure.json"
REFERENCE = CASE_DIR / "reference.json"
FALLBACK = CASE_DIR / "jutul_reference.json"
RECORDS = HERE / "records"


def matched(run: dict) -> bool:
    """Whether a reference run finished with one accepted timestep per requested step.

    `flowexp_comp` writes one report however many substeps it took, so the report count and exit
    code alone would pass a run that cut a step and recovered.
    """
    return (run["exit_code"] == 0
            and run["steps_accepted"] == run["steps_written"] == run["steps_requested"])


def load(path: Path):
    return json.loads(path.read_text())


class PtFlash:
    """One compiled oracle. The OPM headers and libraries are the pinned prefix's (#166)."""

    def __init__(self, work: Path):
        self.binary = work / "ptflash_states"
        self.work = work
        script = f"""
            set -euo pipefail
            source {ROOT}/tools/opm_compositional/opm-env.sh
            opm_require_prefix
            g++ "${{OPM_HARNESS_CXXFLAGS[@]}}" {HERE}/ptflash_states.cpp -o {self.binary} \
                -L"$OPM_PREFIX/lib" -lopmcommon -ldunecommon -lfmt -lcjson -fopenmp
        """
        built = subprocess.run(["bash", "-c", script], capture_output=True, text=True)
        if built.returncode != 0:
            raise SystemExit(f"could not build ptflash_states:\n{built.stderr[-3000:]}")

    def _fluid(self, components: list[dict]) -> Path:
        with tempfile.NamedTemporaryFile("w", dir=self.work, suffix=".txt", delete=False) as out:
            for c in components:
                out.write(f"{c['id']} {c['molar_mass_g']!r} {c['tc_k']!r} {c['pc_bar'] * 1e5!r} "
                          f"{c['vc_m3_per_kmol']!r} {c['acentric']!r}\n")
        return Path(out.name)

    def saturation(self, components, single_bar, two_bar, t_k, z) -> dict:
        args = [str(self.binary), str(self._fluid(components)), "saturation",
                repr(single_bar * 1e5), repr(two_bar * 1e5), repr(t_k), *map(repr, z)]
        return json.loads(subprocess.run(args, check=True, capture_output=True, text=True).stdout)

    def flash(self, components, states) -> list[dict]:
        """`states` are `(p_bar, T_k, [z...])`; one result per state, in order."""
        lines = "\n".join(f"{p * 1e5!r} {t!r} " + " ".join(map(repr, z)) for p, t, z in states)
        done = subprocess.run([str(self.binary), str(self._fluid(components)), "flash"],
                              input=lines, check=True, capture_output=True, text=True)
        out = [json.loads(line) for line in done.stdout.splitlines()]
        if len(out) != len(states):
            raise SystemExit(f"PTFlash returned {len(out)} results for {len(states)} states")
        return out
