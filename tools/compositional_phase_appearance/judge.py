#!/usr/bin/env python3
"""Judge #218's records against its two oracles and the *proposed* bands.

Reads the committed study, saturation pressures and reference, and the run records
`records/native.json` and `records/worker.json`. Compares ResSim with the reference at the same
timestep level only, because neither is converged (docs/COMPOSITIONAL_C12_FORENSICS.md).

Usage:  python3 tools/compositional_phase_appearance/judge.py [--markdown FILE]
"""

from __future__ import annotations

import argparse
import math
import sys
from pathlib import Path

from ptflash import RECORDS, REFERENCE, ROOT, SATURATION, STUDY, load

sys.path.insert(0, str(ROOT / "tools" / "opm_flow"))
from grid_refinement_referee import richardson  # noqa: E402

# #218's proposed bands. The trajectory ones are C12's for this deck
# (`comp_depletion_bhp_*`); surface liquid takes the cumulative band, which is an extension.
BANDS = {
    "appearance_pressure_bar": 0.05,
    "closure": 1e-8,
    "pressure_bar": 0.02,
    "sg": 5e-4,
    "composition": 1e-4,
    "cumulative": 0.01,
    "surface_liquid": 0.01,
    # At the first two-phase state. The second is `flash::EQUILIBRIUM_TOLERANCE`.
    "reconstruction": 1e-12,
    "equilibrium": 1e-11,
}
TIME_TOLERANCE = 1e-7


class Run:
    """One ResSim run, reduced to the observables; `rows` are accepted engine steps."""

    def __init__(self, record: dict, horizon: float):
        self.rows = record["rows"]
        self.initial = record["initial"]["inventory"]
        self.failure = record["failure"]
        self.reached = self.rows[-1]["snapshot"]["time_days"] if self.rows else 0.0
        self.complete = self.failure is None and abs(self.reached - horizon) < TIME_TOLERANCE

    @staticmethod
    def fields(row: dict) -> dict:
        s = row["snapshot"]
        surface = s.get("cumulative_well_surface_volumes")
        return {"t": s["time_days"], "p": s["pressure"][0], "sg": s["vapour_saturation"][0],
                "z": [c[0] for c in s["composition"]],
                "produced": [-v for v in s["cumulative_well_moles"][0]],
                "surface": -surface[0]["liquid_m3"] if surface else None}

    def closure(self) -> float:
        worst = 0.0
        for row in self.rows:
            s = row["snapshot"]
            for n0, made, held in zip(self.initial, s["cumulative_well_moles"][0], s["inventory"]):
                worst = max(worst, abs(n0 + made - held) / n0)
        return worst


def appearance(points: list[dict], p_initial: float) -> dict | None:
    """The first two-phase point, the single-phase one before it, and the crossing's step."""
    for i, q in enumerate(points):
        if q["sg"] > 0:
            before = points[i - 1] if i else {"t": 0.0, "p": p_initial}
            return {"index": i, "t": q["t"], "p": q["p"], "t_before": before["t"],
                    "p_before": before["p"]}
    return None


def crossing_time(points: list[dict], event: dict, bhp: float, p_sat: float) -> float | None:
    """When the single-phase decay reaches `p_sat`, continued from its last two steps.

    The first two-phase report only locates the event to one step, which no refinement study can
    use. In single phase `p - BHP` falls by a constant factor per step, so the last factor
    continues the decay to the saturation pressure.
    """
    i = event["index"]
    if i < 2:
        return None
    a, b = points[i - 2], points[i - 1]
    factor = (b["p"] - bhp) / (a["p"] - bhp)
    return b["t"] + (b["t"] - a["t"]) * math.log((p_sat - bhp) / (b["p"] - bhp)) / math.log(factor)


def reference_points(run: dict, columns: list[str]) -> list[dict]:
    at = {c: i for i, c in enumerate(columns)}
    return [{"t": r[at["time_days"]], "p": r[at["pressure_bar"]], "sg": r[at["sgas"]],
             "z": r[at["z0"]:at["z0"] + 3],
             "produced": r[at["produced0_mol"]:at["produced0_mol"] + 3],
             "surface": r[at["surface_liquid_m3"]], "fopt": r[at["fopt_sm3"]],
             "end_rate": r[at["end_rate_mol_per_day"]]} for r in run["rows"]]


def at_time(points: list[dict], t: float) -> dict | None:
    return next((q for q in points if abs(q["t"] - t) < TIME_TOLERANCE), None)


def compare_level(run: Run, ref: dict, columns: list[str], variant: dict, p_initial: float,
                  sat: dict) -> dict:
    """Every banded error of one level, with the worst value of each."""
    ours = [Run.fields(r) for r in run.rows]
    theirs = reference_points(ref, columns)
    out: dict = {"closure": run.closure(), "failures": [], "missing": []}
    if not run.complete:
        out["failures"].append(f"stopped at {run.reached:g} d: {run.failure}")
    out["reference_complete"] = (ref["exit_code"] == 0
                                 and ref["steps_written"] == ref["steps_requested"])
    if not out["reference_complete"]:
        out["missing"].append(
            f"reference aborted after {ref['steps_written']}/{ref['steps_requested']} steps")

    below = variant["bhp_bar"] < sat["saturation_bar"]
    event = appearance(ours, p_initial)
    ref_event = appearance(theirs, p_initial)
    out["event"], out["ref_event"] = event, ref_event
    if (event is not None) != below:
        out["failures"].append("no second phase appeared" if below else "a second phase appeared")
    if out["reference_complete"] and (ref_event is not None) != below:
        out["missing"].append("the reference disagrees with its own saturation pressure")
    if event and below:
        error = abs(event["p"] - sat["saturation_bar"])
        out["appearance_error"] = error
        out["bracket_holds"] = event["p"] <= sat["saturation_bar"] <= event["p_before"]
        allowed = max(BANDS["appearance_pressure_bar"], event["p_before"] - event["p"])
        if error > allowed:
            out["failures"].append(f"appearance pressure {event['p']:.4f} bar")
        out["crossing"] = crossing_time(ours, event, variant["bhp_bar"], sat["saturation_bar"])
        state = run.rows[event["index"]]
        z = ours[event["index"]]["z"]
        out["reconstruction"] = max(abs(state["beta"] * y + (1 - state["beta"]) * x - v)
                                    for x, y, v in zip(state["x"], state["y"], z))
        out["equilibrium"] = state["equilibrium_residual"]
        for name in ("reconstruction", "equilibrium"):
            if out[name] > BANDS[name]:
                out["failures"].append(f"{name} {out[name]:.1e}")
        if ref_event:
            if not (ref_event["t_before"] + TIME_TOLERANCE < event["t"]
                    <= ref_event["t"] + TIME_TOLERANCE):
                out["failures"].append(f"appearance time {event['t']:g} d, reference "
                                       f"({ref_event['t_before']:g}, {ref_event['t']:g}]")

    worst = dict.fromkeys(("pressure_bar", "sg", "composition", "cumulative"), 0.0)
    worst_surface, compared = 0.0, 0
    for q in theirs:
        mine = at_time(ours, q["t"])
        if mine is None:
            if run.complete:
                out["missing"].append(f"no ResSim state at {q['t']:g} d")
            continue
        compared += 1
        worst["pressure_bar"] = max(worst["pressure_bar"], abs(mine["p"] - q["p"]))
        worst["sg"] = max(worst["sg"], abs(mine["sg"] - q["sg"]))
        worst["composition"] = max(worst["composition"],
                                   *(abs(a - b) for a, b in zip(mine["z"], q["z"])))
        worst["cumulative"] = max(worst["cumulative"], *(abs(a - b) / b for a, b in
                                                         zip(mine["produced"], q["produced"])))
        if mine["surface"] is not None and q["surface"]:
            worst_surface = max(worst_surface, abs(mine["surface"] - q["surface"]) / q["surface"])
    out.update(worst, compared=compared)
    out["surface_liquid"] = worst_surface if ours and ours[-1]["surface"] is not None else None
    for name in (*worst, "closure", "surface_liquid"):
        if out[name] is not None and not out[name] <= BANDS[name]:
            out["failures"].append(f"{name} {out[name]:.2e}")
    out["ours"], out["theirs"] = ours, theirs
    return out


def series(levels: dict[int, dict], side: str, pick) -> dict:
    """`pick` on the three finest levels, with the referee's verdict and Richardson error."""
    values = [pick(levels[n], side) for n in sorted(levels)[-3:]]
    if len(values) < 3 or any(v is None for v in values):
        return {"values": values, "error": None}
    r = richardson(values, 2.0)
    error = abs(values[-1] - r["extrapolated"]) if r["passes"] else None
    return {"values": values, "error": error, "contraction": r["contraction"]}


def value_at(t: float, field: str):
    def pick(level: dict, side: str):
        q = at_time(level["ours" if side == "ours" else "theirs"], t)
        if q is None:
            return None
        return sum(q["produced"]) if field == "produced" else q[field]
    return pick


def crossing(sat: float, bhp: float, p_initial: float):
    """The reference keeps only shared times and the event, so its crossing is not estimated."""
    def pick(level: dict, side: str):
        return level.get("crossing") if side == "ours" else None
    return pick


OBSERVABLES = {
    "pressure at 1 d (bar)": value_at(1.0, "p"),
    "Sg at 1 d": value_at(1.0, "sg"),
    "moles produced by 1 d": value_at(1.0, "produced"),
    "moles produced by 5 d": value_at(5.0, "produced"),
    "moles produced by 20 d": value_at(20.0, "produced"),
    "surface liquid by 20 d (m3)": value_at(20.0, "surface"),
}


def without_nulls(value):
    if isinstance(value, dict):
        return {k: without_nulls(v) for k, v in value.items() if v is not None}
    if isinstance(value, list):
        return [without_nulls(v) for v in value]
    return value


def worker_parity(native: dict, worker: dict | None) -> tuple[str | None, str]:
    """The first difference between the worker's snapshots and the native replay's."""
    if worker is None:
        return "no worker record", "missing"
    terminal = ",".join(f"{t['type']}:{t['reason']}" for t in worker["terminal"])
    if not worker["terminal"] or any(t["type"] != "compositionalStopped"
                                     or t["reason"] != "completed" for t in worker["terminal"]):
        return f"terminal {terminal or 'missing'}", terminal or "missing"
    ours = [native["initial"], *(r["snapshot"] for r in native["rows"] if r["report"])]
    if len(ours) != len(worker["states"]):
        return f"{len(worker['states'])} worker states against {len(ours)}", terminal
    for a, b in zip(ours, worker["states"]):
        if without_nulls(a) != without_nulls(b):
            return f"states differ at {a['time_days']:g} d", terminal
    return None, terminal


def judge(study: dict, saturation: dict, reference: dict, native: dict, worker: dict) -> list[dict]:
    index = lambda runs: {(r["fluid"], r["variant"], r["split"]): r for r in runs}  # noqa: E731
    refs, ours, theirs = index(reference["runs"]), index(native["runs"]), index(worker["runs"])
    p_initial = study["payload"]["initial_pressure_bar"]
    rows = []
    for fluid in study["fluids"]:
        sat = saturation["fluids"][fluid]
        for variant in study["variants"]:
            horizon = sum(b["steps"] * b["dt_days"] for b in variant["batches"])
            row = {"fluid": fluid, "variant": variant, "sat": sat, "levels": {},
                   "failures": {}, "missing": [], "parity": None, "terminal": "not accepted",
                   "wall_ms": None}
            for split in study["levels"]:
                key = (fluid, variant["key"], split)
                if key not in ours or key not in refs:
                    row["missing"].append(f"no record at /{split}")
                    continue
                level = compare_level(Run(ours[key], horizon), refs[key], reference["columns"],
                                      variant, p_initial, sat)
                level["newton"] = sum(r["newton_iterations"] for r in ours[key]["rows"])
                level["steps"] = len(ours[key]["rows"])
                level["retries"] = sum(r["attempts"] - 1 for r in ours[key]["rows"])
                row["levels"][split] = level
                row["missing"] += [f"/{split}: {m}" for m in level["missing"]]
                if fluid == "pinned":
                    difference, row["terminal"] = worker_parity(ours[key], theirs.get(key))
                    if difference:
                        row["parity"] = row["parity"] or f"/{split}: {difference}"
                        level["failures"].append(f"worker: {difference}")
                    elif key in theirs:
                        row["wall_ms"] = theirs[key]["wallMs"]
                if level["failures"]:
                    row["failures"][split] = level["failures"]
            row["verdict"] = ("contradicted" if row["failures"] else
                              "inconclusive" if row["missing"] else "supported")
            only_closure = row["failures"] and all(
                f.startswith("closure") for fs in row["failures"].values() for f in fs)
            row["only_closure"] = bool(only_closure)
            row["series"] = {name: {side: series(row["levels"], side, pick)
                                    for side in ("ours", "theirs")}
                             for name, pick in OBSERVABLES.items()}
            row["series"]["saturation-pressure crossing (d)"] = {
                "ours": series(row["levels"], "ours",
                               crossing(sat["saturation_bar"], variant["bhp_bar"], p_initial)),
                "theirs": {"values": [None] * 3, "error": None}}
            rows.append(row)
    return rows


def sensitivities(rows: list[dict]) -> list[dict]:
    """Changes between neighbouring BHPs at the finest level, with #212's resolution rule."""
    out = []
    for a, b in zip(rows, rows[1:]):
        if a["fluid"] != b["fluid"]:
            continue
        for name in a["series"]:
            sa, sb = a["series"][name], b["series"][name]
            va, vb = sa["ours"]["values"][-1], sb["ours"]["values"][-1]
            if va is None or vb is None:
                continue
            errors = [sa["ours"]["error"], sb["ours"]["error"]]
            change = vb - va
            ta, tb = sa["theirs"]["values"][-1], sb["theirs"]["values"][-1]
            theirs = None if ta is None or tb is None else tb - ta
            if None in errors:
                state = "not estimable"
            else:
                state = "resolved" if abs(change) > 2 * max(errors) else "unresolved"
            out.append({"fluid": a["fluid"], "name": name,
                        "pair": f"{a['variant']['bhp_bar']:g} → {b['variant']['bhp_bar']:g}",
                        "change": change, "theirs": theirs, "state": state,
                        "error": None if None in errors else max(errors)})
    return out


def number(value, form: str) -> str:
    return "—" if value is None else format(value, form)


def markdown(rows: list[dict]) -> str:
    lines = [
        "| Fluid | BHP (bar) | Oracle 1 `p_sat` (bar) | First two-phase step at /16: "
        "pressure before → at (bar) | At (d), ResSim / reference interval | "
        "Worst over all levels: p (bar) | Sg | z | component cumulative | surface liquid | "
        "closure, /1 → /16 | Reached / requested (d), native | Worker | Verdict (proposed bands) |",
        "|" + "---|" * 14]
    for r in rows:
        levels = r["levels"]
        finest = levels[max(levels)]
        event, ref = finest["event"], finest["ref_event"]
        worst = lambda k: max((x[k] for x in levels.values() if x[k] is not None),  # noqa: E731
                              default=None)
        verdict = r["verdict"] + (" on closure only" if r["only_closure"] else "")
        lines.append(" | ".join([
            f"| {r['fluid']}", f"{r['variant']['bhp_bar']:g}", f"{r['sat']['saturation_bar']:.4f}",
            f"{event['p_before']:.4f} → {event['p']:.4f}" if event else "none",
            (f"{event['t']:.7g} / ({ref['t_before']:.7g}, {ref['t']:.7g}]" if event and ref
             else "none / none" if not event and not ref else "disagree"),
            number(worst("pressure_bar"), ".4f"), number(worst("sg"), ".1e"),
            number(worst("composition"), ".1e"), f"{worst('cumulative'):.3%}",
            "—" if worst("surface_liquid") is None else f"{worst('surface_liquid'):.3%}",
            f"{levels[min(levels)]['closure']:.1e} → {finest['closure']:.1e}",
            f"{finest['ours'][-1]['t']:g} / 20",
            ("fluid not accepted" if r["fluid"] != "pinned" else
             "completed, bit-identical" if r["parity"] is None else r["parity"]),
            f"{verdict} |"]))

    lines += ["", "| Fluid | BHP | Observable | /4, /8, /16 | Contraction | Richardson error | "
              "Reference /16 | Reference's contraction |", "|" + "---|" * 8]
    for r in rows:
        for name, s in r["series"].items():
            a, b = s["ours"], s["theirs"]
            if any(v is None for v in a["values"]):
                continue
            lines.append(
                f"| {r['fluid']} | {r['variant']['bhp_bar']:g} | {name} | "
                + ", ".join(f"{v:.8g}" for v in a["values"])
                + f" | {number(a.get('contraction'), '.3f')} | {number(a['error'], '.2g')} | "
                  f"{number(b['values'][-1], '.8g')} | {number(b.get('contraction'), '.3f')} |")

    lines += ["", "| Fluid | BHP step (bar) | Observable | ResSim change /16 | Reference change | "
              "Larger Richardson error | Resolved? |", "|" + "---|" * 7]
    lines += [f"| {s['fluid']} | {s['pair']} | {s['name']} | {s['change']:.6g} | "
              f"{number(s['theirs'], '.6g')} | {number(s['error'], '.2g')} | {s['state']} |"
              for s in sensitivities(rows)]

    lines += ["", "| Fluid | BHP | Level | First day, average rate (mol/d): ResSim / reference | "
              "Rate of the step ending at 1 d: ResSim / reference | Accepted steps | Retries | "
              "Newton iterations |", "|" + "---|" * 8]
    for r in rows:
        for split, x in r["levels"].items():
            q, ref = at_time(x["ours"], 1.0), at_time(x["theirs"], 1.0)
            if not q or not ref:
                continue
            i = x["ours"].index(q)
            step = q["t"] - x["ours"][i - 1]["t"]
            end = (sum(q["produced"]) - sum(x["ours"][i - 1]["produced"])) / step
            lines.append(f"| {r['fluid']} | {r['variant']['bhp_bar']:g} | /{split} | "
                         f"{sum(q['produced']):.6g} / {sum(ref['produced']):.6g} | "
                         f"{end:.5g} / {ref['end_rate']:.5g} | {x['steps']} | {x['retries']} | "
                         f"{x['newton']} |")
    return "\n".join(lines) + "\n"


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--markdown", type=Path)
    args = parser.parse_args()
    rows = judge(load(STUDY), load(SATURATION), load(REFERENCE), load(RECORDS / "native.json"),
                 load(RECORDS / "worker.json"))
    for r in rows:
        print(f"{r['fluid']:7}{r['variant']['bhp_bar']:>6g} bar  {r['verdict']}"
              f"{' (closure only)' if r['only_closure'] else ''}")
        for split, failures in r["failures"].items():
            print(f"    /{split}: {'; '.join(failures)}")
        for missing in r["missing"]:
            print(f"    missing: {missing}")
    if args.markdown:
        args.markdown.write_text(markdown(rows))
        print(f"wrote {args.markdown}")


if __name__ == "__main__":
    main()
