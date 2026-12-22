#!/usr/bin/env python3
"""Convert the #217 Flow runs into the record shape the ResSim driver writes.

Reads `<out>/flow/<key>.ts<level>/` (summary, INFOSTEP) and writes
`<out>/flow-records/<key>.ts<level>.flow.json`, beside the ResSim records in `<out>/ressim/`.
Flow's summary is single precision: a value carries about seven
significant digits, which bounds every check made on Flow's side (its allocation sum, its
inventory closure).

Flow's report-time rates are those of its last time step before the report, the same convention
as the ResSim records' `inst_*` fields. Flow writes no inventory at time zero, so its closure is
measured from its first time step: `FOIP + FOPT` and `FWIP - FWIT + FWPT` there against every
report.

Each record carries the provenance `run_study.py` stamped beside the run (`deck.sha`: the deck's
SHA-256, `flow --version` and the maximum time step), and `judge.py` refuses a record whose
provenance does not match the deck and ladder it is judged against. A run directory without that
stamp is a failed or unfinished run: its record is deleted, never left from an earlier run, and
the script exits 1.

    python3 tools/layered_kvkh_audit/flow_record.py --out /tmp/kvkh
"""
from __future__ import annotations

import argparse
import json
import re
from pathlib import Path

# `r` levels split every cell (#217's ladder), `z` levels only the layers (`study_ladder.py`).
KEY = re.compile(r"^kvkh-(?P<kvkh>[0-9.e-]+)-(?P<grid>[rz])(?P<refine>\d+)\.ts(?P<ts>\d+)$")


def connection_keys(keys: set[str], mnemonic: str, well: str) -> list[str]:
    found = [k for k in keys if k.startswith(f"{mnemonic}:{well}:")]
    # Order by layer (k), the order the ResSim record lists completions in.
    return sorted(found, key=lambda k: int(k.rsplit(",", 1)[1]))


def convergence(run: Path) -> list[tuple[float, int, int]]:
    """(time, accepted?, Newton iterations) per Flow time step from INFOSTEP."""
    rows = [line.split() for line in (run / "CASE.INFOSTEP").read_text().splitlines()[1:]
            if line.strip()]
    # Columns: Time TStep Assembly LSetup LSolve LocSol Update Output WellIt Lins NewtIt LinIt Conv
    return [(float(r[0]) + float(r[1]), int(r[-1]), int(r[-3])) for r in rows]


def convert(run: Path) -> dict:
    import numpy as np
    from opm.io.ecl import ESmry

    match = KEY.match(run.name)
    smry = ESmry(str(run / "CASE.SMSPEC"))
    keys = set(smry.keys())
    at = lambda k: np.asarray(smry[k, True], dtype=float)  # noqa: E731 - report-step values
    every = lambda k: np.asarray(smry[k], dtype=float)  # noqa: E731 - every time step
    t = at("TIME")
    steps = convergence(run)
    accepted_end = [s[0] for s in steps if s[1] == 1]
    cols = {name: [at(k) for k in connection_keys(keys, *name.split("/"))]
            for name in ("CWIR/INJ", "CWIT/INJ", "CWPR/PROD", "CWPT/PROD", "COPR/PROD",
                         "COPT/PROD", "CPR/INJ", "CPR/PROD", "CTFAC/INJ", "CTFAC/PROD")}
    layers_inj = [int(k.rsplit(",", 1)[1]) - 1 for k in connection_keys(keys, "CWIR", "INJ")]
    layers_prod = [int(k.rsplit(",", 1)[1]) - 1 for k in connection_keys(keys, "CWPR", "PROD")]
    refine = int(match["refine"])
    # Closure baseline: the first time step's in-place plus what had left or entered by then.
    oil0 = every("FOIP")[0] + every("FOPT")[0]
    water0 = every("FWIP")[0] - every("FWIT")[0] + every("FWPT")[0]
    reports = []
    for i, time in enumerate(t):
        def column(name):
            return [float(c[i]) for c in cols[name]]
        sums = []
        for well_key, conn in (("WOPR:PROD", "COPR/PROD"), ("WWPR:PROD", "CWPR/PROD"),
                               ("WWIR:INJ", "CWIR/INJ")):
            total = float(at(well_key)[i])
            part = sum(column(conn))
            sums.append(abs(part - total) / max(abs(total), 1e-300) if total else abs(part))
        accepted = [s for s in steps if s[0] <= time + 1e-9]
        reports.append({
            "t": float(time),
            "substeps": sum(1 for s in accepted if s[1] == 1),
            "newton": sum(s[2] for s in accepted if s[1] == 1),
            "retries": sum(1 for s in accepted if s[1] != 1),
            "cum_well": [float(at("FOPT")[i]), float(at("FWPT")[i]), float(at("FWIT")[i])],
            "inst_well": [float(at("FOPR")[i]), float(at("FWPR")[i]), float(at("FWIR")[i])],
            # Flow's own allocation sum, oil / water produced / water injected (single precision).
            "sum_mismatch": sums,
            "cum_inj": column("CWIT/INJ"),
            "cum_prod_water": column("CWPT/PROD"),
            "cum_prod_oil": column("COPT/PROD"),
            "inst_inj": column("CWIR/INJ"),
            "inst_prod_water": column("CWPR/PROD"),
            "inst_prod_oil": column("COPR/PROD"),
            "bhp": [float(at("WBHP:INJ")[i]), float(at("WBHP:PROD")[i])],
            "cp_inj": column("CPR/INJ"),
            "cp_prod": column("CPR/PROD"),
            "inventory_sc": [float(at("FWIP")[i]), float(at("FOIP")[i])],
        })
    wall = run / "wall_s"
    return {
        "key": f"kvkh-{match['kvkh']}-{match['grid']}{refine}",
        "kvkh": float(match["kvkh"]),
        "refine": refine,
        "ts_level": int(match["ts"]),
        "solver": "flow",
        "requested_days": 150.0,
        "achieved_days": float(t[-1]) if len(t) else 0.0,
        "terminal": "complete" if len(t) and abs(t[-1] - 150.0) < 1e-6 else "short",
        "wall_ms": float(wall.read_text()) * 1e3 if wall.exists() else None,
        "warnings": [],
        "accepted_steps": len(accepted_end),
        "injector_layer": [k // refine for k in layers_inj],
        "producer_layer": [k // refine for k in layers_prod],
        "ctfac_inj": [float(c[0]) for c in cols["CTFAC/INJ"]],
        "ctfac_prod": [float(c[0]) for c in cols["CTFAC/PROD"]],
        "provenance": provenance(run),
        # Measured from the first time step, not from time zero (see the module docstring).
        "closure_baseline_sc": [float(water0), float(oil0)],
        "reports": reports,
    }


def provenance(run: Path) -> dict:
    """The stamp `run_study.py` writes after a successful Flow run: deck hash, version, max_dt."""
    deck_sha, version, max_dt = (run / "deck.sha").read_text().split("\n")[:3]
    return {"deck_sha256": deck_sha, "flow_version": version,
            "max_dt_days": None if max_dt == "max_dt=None" else float(max_dt.split("=", 1)[1])}


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, required=True)
    args = parser.parse_args()
    records = args.out / "flow-records"
    records.mkdir(parents=True, exist_ok=True)
    count, failed = 0, []
    for run in sorted((args.out / "flow").iterdir()):
        if not KEY.match(run.name):
            continue
        record = records / f"{run.name}.flow.json"
        if not (run / "deck.sha").exists():
            # Failed or unfinished: an earlier run's record must not stand in for it.
            record.unlink(missing_ok=True)
            failed.append(run.name)
            continue
        record.write_text(json.dumps(convert(run)) + "\n")
        count += 1
    print(f"flow_record: {count} Flow run(s) converted into {records}")
    if failed:
        print(f"flow_record: {len(failed)} run(s) without a successful stamp, records removed: "
              f"{', '.join(failed)}")
        return 1
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
