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


# How far a regenerated oracle value may be from the committed one. Another compiler moves the last
# printed digits; each allowance is at least 100 times below the band the value judges.
ALLOWED = {"pressure_bar": 1e-4, "saturation_bar": 1e-6, "ptflash_verdict_bar": 1e-6,
           "worst_bhp_error_bar": 1e-4, "sgas": 1e-6, "max_dp_bar": 1e-4, "max_dsg": 1e-6,
           "max_dz": 1e-6, **{f"{v}{i}": 1e-6 for v in "xyz" for i in range(3)}}
# Cumulatives, as a fraction of the column's largest value in the fixture.
ALLOWED_FRACTION = 1e-6
CUMULATIVE = ("produced0_mol", "produced1_mol", "produced2_mol", "surface_liquid_m3", "fopt_sm3")
# Not compared: a difference quotient of the cumulatives, which magnifies their rounding.
DERIVED = ("end_rate_mol_per_day",)


def differences(committed, fresh, key: str = "", allowed: dict | None = None) -> list[str]:
    """Where a regenerated fixture departs from the committed one; empty when it reproduces.

    Text, counts, times and structure must match exactly, and so must any number `ALLOWED` does
    not name.
    """
    if allowed is None:
        allowed = dict(ALLOWED)
        columns = committed.get("columns", [])
        for name in (c for c in CUMULATIVE if c in columns):
            at = columns.index(name)
            allowed[name] = ALLOWED_FRACTION * max(
                abs(row[at] or 0) for run in committed["runs"] for row in run["rows"])
        allowed["rows"] = columns
    if isinstance(committed, dict) and isinstance(fresh, dict):
        if committed.keys() != fresh.keys():
            return [f"{key}: other fields"]
        # Where an aborting run's step cuts land is the solver's rounding; that it aborts is not.
        aborted = committed.get("exit_code") and fresh.get("exit_code")
        return [d for k in committed if not (aborted and k == "steps_accepted")
                for d in differences(committed[k], fresh[k], k, allowed)]
    if isinstance(committed, list) and isinstance(fresh, list):
        if len(committed) != len(fresh):
            return [f"{key}: {len(fresh)} entries, committed {len(committed)}"]
        if key == "rows":
            names = allowed["rows"]
            return [d for a, b in zip(committed, fresh) for name, x, y in zip(names, a, b)
                    if name not in DERIVED for d in differences(x, y, name, allowed)]
        return [d for a, b in zip(committed, fresh) for d in differences(a, b, key, allowed)]
    if (isinstance(committed, (int, float)) and isinstance(fresh, (int, float))
            and abs(committed - fresh) <= allowed.get(key, 0.0)):
        return []
    return [] if committed == fresh else [f"{key}: {fresh}, committed {committed}"]


def check(path: Path, text: str) -> None:
    found = differences(load(path), json.loads(text))
    if found:
        raise SystemExit(f"{path.name} does not reproduce, {len(found)} differences:\n"
                         + "\n".join(found[:20]))
    exact = path.read_text() == text
    print(f"{path.name} reproduces{' byte for byte' if exact else ' within the allowances'}")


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
