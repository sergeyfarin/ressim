#!/usr/bin/env python3
"""#217 prerequisite check: ResSim's grid and well inputs against what Flow builds from the deck.

For each `prerequisite_points` entry of `ladder.json` it compares, cell by cell:

* cell-centre depths, against Flow's INIT `DEPTH`;
* x and z face transmissibilities, against INIT `TRANX` / `TRANZ`;
* per-completion connection factors, against the `CTFAC` summary vectors;
* the hydrostatic initial pressure, against the `PRESSURE` Flow's own `EQUIL` initialisation
  writes at report step 0 (the `-equil` deck). This one is independent: the study deck itself
  carries ResSim's initial pressure.

Flow's INIT and summary arrays are single precision, so a relative difference near 6e-8 is
Flow's rounding, not a disagreement. A difference above `--tolerance` (default 1e-6) is a finding.

    python3 tools/layered_kvkh_audit/prereq.py --out /tmp/kvkh [--markdown table.md]
"""
from __future__ import annotations

import argparse
import json
from pathlib import Path

import numpy as np
from opm.io.ecl import EclFile, ERst, ESmry

HERE = Path(__file__).resolve().parent
LADDER = json.loads((HERE / "ladder.json").read_text())


def key(kvkh: float, refine: int) -> str:
    text = repr(float(kvkh))
    return f"kvkh-{text[:-2] if text.endswith('.0') else text}-r{refine}"


def relative(ressim: np.ndarray, flow: np.ndarray) -> tuple[float, float]:
    """Largest relative difference and the median Flow/ResSim ratio."""
    mask = np.abs(ressim) > 0
    rel = np.abs(flow[mask] - ressim[mask]) / np.abs(ressim[mask])
    return float(rel.max()), float(np.median(flow[mask] / ressim[mask]))


def check(out: Path, kvkh: float, refine: int) -> list[dict]:
    name = key(kvkh, refine)
    ours = json.loads((out / "prereq" / f"{name}.prereq.json").read_text())
    nx, nz = ours["nx"], ours["nz"]
    run = out / "flow" / f"{name}.ts0"
    init = EclFile(str(run / "CASE.INIT"))
    grid = lambda array: np.asarray(init[array], dtype=float).reshape(nz, nx)  # noqa: E731
    depth = grid("DEPTH")[:, 0]
    tran_x = grid("TRANX")[:, : nx - 1].reshape(-1)
    tran_z = grid("TRANZ")[: nz - 1, :].reshape(-1)
    smry = ESmry(str(run / "CASE.SMSPEC"))
    keys = set(smry.keys())

    def ctfac(well: str) -> np.ndarray:
        found = sorted((k for k in keys if k.startswith(f"CTFAC:{well}:")),
                       key=lambda k: int(k.rsplit(",", 1)[1]))
        return np.array([float(smry[k][0]) for k in found])

    equil = ERst(str(out / "flow" / f"{name}-equil" / "CASE.UNRST"))
    p_flow = np.asarray(equil["PRESSURE", 0], dtype=float)
    sw_flow = np.asarray(equil["SWAT", 0], dtype=float)
    p_ours = np.array(ours["pressure"])
    rows = []
    for label, a, b in (
        ("cell-centre depth [m]", np.array(ours["depth"]), depth),
        ("x transmissibility", np.array(ours["tran_x"]), tran_x),
        ("z transmissibility", np.array(ours["tran_z"]), tran_z),
        ("injector connection factor", np.array(ours["ctfac_inj"]), ctfac("INJ")),
        ("producer connection factor", np.array(ours["ctfac_prod"]), ctfac("PROD")),
    ):
        if a.shape != b.shape:
            raise SystemExit(f"{name}: {label}: ResSim has {a.shape}, Flow {b.shape}")
        worst, ratio = relative(a, b)
        rows.append({"point": name, "quantity": label, "n": int(a.size),
                     "max_rel": worst, "median_ratio": ratio})
    rows.append({"point": name, "quantity": "initial pressure, Flow EQUIL [bar]",
                 "n": int(p_ours.size), "max_abs": float(np.abs(p_flow - p_ours).max()),
                 "max_rel": float((np.abs(p_flow - p_ours) / p_ours).max())})
    rows.append({"point": name, "quantity": "initial Sw, Flow EQUIL",
                 "n": int(p_ours.size),
                 "max_abs": float(np.abs(sw_flow - np.array(ours["sw"])).max()),
                 "max_rel": float((np.abs(sw_flow - np.array(ours["sw"])) / np.array(ours["sw"])).max())})
    return rows


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--tolerance", type=float, default=1e-6)
    parser.add_argument("--markdown", type=Path)
    args = parser.parse_args()
    rows = [row for kvkh, refine in LADDER["prerequisite_points"]
            for row in check(args.out, kvkh, refine)]
    lines = ["| Point | Quantity | Values | Largest relative difference | Flow / ResSim (median) | Largest absolute difference |",
             "| --- | --- | ---: | ---: | ---: | ---: |"]
    findings = 0
    for row in rows:
        flag = row["max_rel"] > args.tolerance
        findings += flag
        lines.append(
            f"| `{row['point']}` | {row['quantity']} | {row['n']} | {row['max_rel']:.2e}{' **finding**' if flag else ''} "
            f"| {row.get('median_ratio', float('nan')):.8f} | "
            f"{row['max_abs']:.2e} |" if "max_abs" in row else
            f"| `{row['point']}` | {row['quantity']} | {row['n']} | {row['max_rel']:.2e}{' **finding**' if flag else ''} "
            f"| {row['median_ratio']:.8f} | — |")
    text = "\n".join(lines) + "\n"
    print(text)
    print(f"prerequisite check: {findings} difference(s) above {args.tolerance:g}")
    if args.markdown:
        args.markdown.write_text(text)
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
