#!/usr/bin/env python3
"""Judge the #217 study: refinement, sensitivity against Flow and the run checks, per kv/kh x solver.

Reads the ResSim records (`<out>/ressim/`) and the converted Flow records (`<out>/flow-records/`)
and applies #217's bands as the owner approved them on #235 (`ladder.json` -> `bands`, with
their basis in `bands_basis`):

* **Value and its numerical error.** Every observable is taken at the finest grid and timestep
  level (r = 4, ts = 2 on #217's ladder). Its numerical error is the grid error plus the timestep
  error: each is `|fine - Richardson extrapolation|` from `grid_refinement_referee.richardson` on
  the three refinement grid levels at the finest timestep and on the three timestep levels at the
  finest grid (ratio 2 in both). The refinement grid levels are the ladder's
  `refinement_grid_levels` when it has more than three levels (the finest three), otherwise its
  `grid_levels`; the coarser levels still enter the same-grid and base-grid tables. A sequence that
  does not contract (the referee's 0.8 rule) has no error estimate: *not estimable*.
* **Sensitivity.** A change between neighbouring kv/kh values is judged as its own sequence: the
  signed change on each refinement grid level and on each timestep level at the finest grid. Its error is
  the grid plus the timestep Richardson error of those two sequences. If any of the four sequences
  (ResSim's and Flow's, grid and timestep) fails the referee's rule, the change is *not
  estimable* and *inconclusive*, as in #216's judge: only a contracting sequence has an estimate.
  A zero change or one smaller than twice its own error is unresolved. An unresolved Flow
  change is inconclusive. With a resolved Flow change, a gap beyond the larger of 10 % of
  Flow's change and twice the combined error is contradicted. Within that band, an unresolved
  ResSim change is inconclusive and a resolved change must have Flow's sign. A band as wide as
  Flow's change or wider (`max_band_of_flow_change`) would also accept a ResSim that hardly
  responds, so it leaves the change inconclusive.
* **Refinement.** A ResSim observable whose grid or timestep sequence fails the 0.8 rule has no
  error estimate. That is a missing measurement, not a disagreement with Flow, so it is
  *inconclusive*, whether or not Flow's sequence passes. Where Flow's passes and ResSim's full
  spread over the three levels is above the `refinement_noise_floor`, the observable is listed as
  *ResSim not converged where Flow is*; below the floor it is labelled noise.
* **Run checks**, every run of the row (every grid level x 3 timesteps): it reaches the 150 d horizon; the
  completions sum to the well total within 1e-9 relative at every substep; water and oil close
  against cumulative injection and production within the solver's `closure_of_pore_volume` (2e-5 of
  pore volume for FIM, for this study only, #233; 1e-6 for IMPES) at every report; and the
  injector stays on rate (its BHP below the 500 bar limit). Any failure is *contradicted*.

A row is the worst of its run checks, its refinement and the sensitivity changes it takes part in
(to the kv/kh value below it and the one above it).

The same-grid table is a diagnostic, not a verdict: on one grid level the two simulators solve the
same discrete model, so their sensitivity changes are judged there by the same rule with the
timestep sequence alone (the timestep ladder on that grid level). It separates "ResSim solves a
different discrete problem" from "the discrete problem has not converged in space", and counts
which changes resolve: a magnitude gap within band on an unresolved change is not agreement.

    python3 tools/layered_kvkh_audit/judge.py --out /tmp/kvkh [--markdown table.md] [--json judged.json]

Under `KVKH_LADDER=tools/layered_kvkh_audit/ladder-z.json` it judges the layers-only study.
"""
from __future__ import annotations

import argparse
import hashlib
import json
import math
import subprocess
import sys
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE.parent / "opm_flow"))
sys.path.insert(0, str(HERE))
from grid_refinement_referee import CONTRACTION_LIMIT, richardson  # noqa: E402
from observables import BANDED, UNITS, checks, observables  # noqa: E402

from study_ladder import LADDER, LADDER_PATH, key  # noqa: E402

# The grid levels the grid axis refines over (the finest three when the ladder has a fourth);
# every level in `grid_levels` is run and enters the same-grid and base-grid tables.
REFINE_GRIDS = LADDER.get("refinement_grid_levels", LADDER["grid_levels"])
if len(REFINE_GRIDS) != 3 or not set(REFINE_GRIDS) <= set(LADDER["grid_levels"]):
    raise SystemExit(f"{LADDER_PATH}: refinement_grid_levels must be three of grid_levels")
FINE_R, BASE_R = REFINE_GRIDS[-1], LADDER["grid_levels"][0]
BANDS = LADDER["bands"]
SOLVERS = ("fim", "impes")
LABEL = {"fim": "FIM", "impes": "IMPES", "flow": "Flow"}
ORDER = {"supported": 0, "inconclusive": 1, "contradicted": 2}


# Flow records refused by `flow_problem`, by (kvkh, refine, ts): the reason. A refused record
# counts as missing, so its row is inconclusive and names it.
REFUSED: dict[tuple[float, int, int], str] = {}
FLOW_VERSIONS: set[str] = set()


def flow_problem(out: Path, record: dict, kvkh: float, refine: int, ts: int) -> str | None:
    """Why a converted Flow record is not evidence for this point of this ladder, or None.

    It must say which deck, Flow and time-step cap produced it (`flow_record.py`'s provenance),
    the deck must still be the one in `<out>/decks/`, and the cap must be the ladder's for its
    timestep level. Without this a failed or stale run could stand in for the one judged.
    """
    prov = record.get("provenance")
    if not prov:
        return "no provenance stamp (reconvert with flow_record.py)"
    if (record.get("kvkh"), record.get("refine"), record.get("ts_level")) != (kvkh, refine, ts):
        return "record is for a different point"
    deck = out / "decks" / key(kvkh, refine) / "CASE.DATA"
    if not deck.exists():
        return f"its deck {deck} is missing"
    if hashlib.sha256(deck.read_bytes()).hexdigest() != prov["deck_sha256"]:
        return "the deck changed after Flow ran"
    expected = LADDER["flow_max_dt_days"][str(ts)]
    if prov["max_dt_days"] != expected:
        return f"run with max_dt {prov['max_dt_days']} d, the ladder's is {expected}"
    return None


def ressim_problem(out: Path, record: dict, solver: str, kvkh: float, refine: int, ts: int,
                   legacy_revision: str | None) -> str | None:
    """Check that the native record belongs to this point and matches the current Flow deck."""
    point_key = key(kvkh, refine)
    if (record.get("key"), record.get("solver"), record.get("kvkh"),
            record.get("refine"), record.get("ts_level")) != (point_key, solver, kvkh, refine, ts):
        return "record is for a different point or solver"
    if (record.get("rate") != LADDER["injector_rate_rm3_day"] or
            record.get("producer_density") is not None):
        return "record used a different injector target or a fixed producer density"

    prov = record.get("provenance")
    if prov is None:
        return None if legacy_revision else "missing ResSim provenance (regenerate with run_study.py)"
    if not all(prov.get(field) for field in ("revision", "binary_sha256", "deck_sha256")):
        return "incomplete ResSim provenance"
    deck = out / "decks" / point_key / "CASE.DATA"
    if not deck.exists() or hashlib.sha256(deck.read_bytes()).hexdigest() != prov["deck_sha256"]:
        return "the Flow deck is missing or differs from the ResSim build's deck"
    return None


def load(out: Path, solver: str, kvkh: float, refine: int, ts: int,
         legacy_revision: str | None = None) -> dict | None:
    folder = out / ("flow-records" if solver == "flow" else "ressim")
    path = folder / f"{key(kvkh, refine)}.ts{ts}.{solver}.json"
    if not path.exists():
        return None
    record = json.loads(path.read_text())
    if solver == "flow":
        problem = flow_problem(out, record, kvkh, refine, ts)
        if problem:
            REFUSED[(kvkh, refine, ts)] = problem
            return None
        FLOW_VERSIONS.add(record["provenance"]["flow_version"])
    else:
        problem = ressim_problem(out, record, solver, kvkh, refine, ts, legacy_revision)
        if problem:
            raise SystemExit(f"{path.name}: {problem}")
    return record


def records_build(points: dict, legacy_revision: str | None) -> tuple[str | None, str | None]:
    builds = set()
    for (solver, _), point in points.items():
        if solver == "flow":
            continue
        for record in point["runs"].values():
            if record is None:
                continue
            provenance = record.get("provenance")
            builds.add((provenance["revision"], provenance["binary_sha256"]) if provenance
                       else (legacy_revision, None))
    if len(builds) > 1:
        raise SystemExit("ResSim records come from more than one build or mix stamped and legacy records")
    return builds.pop() if builds else (None, None)


def error_of(values: list[float]) -> tuple[float, dict]:
    """`|fine - extrapolated|` of a sequence the referee passes; NaN (not estimable) otherwise."""
    result = richardson(values, 2.0)
    if result["passes"] and result["extrapolated"] is not None:
        return abs(values[-1] - result["extrapolated"]), result
    return math.nan, result


def worst(*verdicts: str) -> str:
    return max(verdicts, key=lambda v: ORDER[v]) if verdicts else "supported"


def point(out: Path, solver: str, kvkh: float, legacy_revision: str | None = None) -> dict:
    """Value, error, refinement and run checks of one solver at one kv/kh."""
    grids, steps = LADDER["grid_levels"], LADDER["ts_levels"]
    fine_r, fine_ts = grids[-1], steps[-1]
    runs = {(r, ts): load(out, solver, kvkh, r, ts, legacy_revision) for r in grids for ts in steps}
    missing = [f"r{r} ts{ts}" + (f" (Flow record refused: {REFUSED[(kvkh, r, ts)]})"
                                 if solver == "flow" and (kvkh, r, ts) in REFUSED else "")
               for (r, ts), rec in runs.items() if rec is None]
    run_checks = {rt: checks(rec, LADDER) for rt, rec in runs.items() if rec is not None}
    incomplete = [f"r{r} ts{ts}: {rec['terminal']} at {rec['achieved_days']:.6g} d"
                  for (r, ts), rec in runs.items()
                  if rec is not None and not run_checks[(r, ts)]["complete"]]
    result = {"solver": solver, "kvkh": kvkh, "missing": missing, "incomplete": incomplete,
              "checks": run_checks, "runs": runs}
    if missing or incomplete:
        return result
    obs = {rt: observables(rec, LADDER) for rt, rec in runs.items()}
    result["obs"] = obs
    values, errors, refinement = {}, {}, {}
    for name in BANDED:
        grid_values = [obs[(r, fine_ts)][name] for r in REFINE_GRIDS]
        step_values = [obs[(fine_r, ts)][name] for ts in steps]
        e_grid, grid_result = error_of(grid_values)
        e_ts, ts_result = error_of(step_values)
        values[name] = obs[(fine_r, fine_ts)][name]
        errors[name] = e_grid + e_ts
        refinement[name] = {"grid": grid_result, "ts": ts_result, "e_grid": e_grid, "e_ts": e_ts,
                            "grid_values": grid_values, "ts_values": step_values}
    result.update(values=values, errors=errors, refinement=refinement)
    return result


def change_sequences(pair: tuple[dict, dict], name: str, axes: dict[str, list]) -> dict:
    """The signed change from pair[0] to pair[1] of `name` along each axis: {axis: [values]}."""
    return {axis: [pair[1]["obs"][rt][name] - pair[0]["obs"][rt][name] for rt in rts]
            for axis, rts in axes.items()}


def judge_sequences(ours: dict, flow: dict) -> dict:
    """Judge ResSim's change against Flow's, each given as {axis: sequence, coarse to fine}.

    The change is the finest value of the first axis (every axis ends on the same finest run).
    Its error is the sum over axes of the Richardson error; a sequence the referee fails leaves
    the change not estimable, so it is inconclusive whatever the gap.
    """
    first = next(iter(ours))
    d_ours, d_flow = ours[first][-1], flow[first][-1]
    errors, failing = {}, []
    for who, seqs in (("ResSim", ours), ("Flow", flow)):
        total = 0.0
        for axis, seq in seqs.items():
            e, _ = error_of(seq)
            if math.isnan(e):
                failing.append(f"{who} {axis}")
            total += e
        errors[who] = total
    e_ours, e_flow = errors["ResSim"], errors["Flow"]
    gap = abs(d_ours - d_flow)
    result = {"d_ours": d_ours, "d_flow": d_flow, "e_ours": e_ours, "e_flow": e_flow,
              "gap": gap, "band": math.nan,
              "sequences": {"ResSim": ours, "Flow": flow}}
    if any(math.isnan(v) for seq in (*ours.values(), *flow.values()) for v in seq):
        return {**result, "verdict": "inconclusive", "reason": "undefined (no breakthrough)"}
    if failing:
        return {**result, "verdict": "inconclusive",
                "reason": f"not estimable ({', '.join(failing)} sequence does not contract)"}
    band = max(BANDS["relative_of_flow_change"] * abs(d_flow),
               BANDS["numerical_error_multiple"] * (e_ours + e_flow))
    result["band"] = band
    multiple = BANDS["unresolved_richardson_multiple"]
    if d_flow == 0.0 or abs(d_flow) < multiple * e_flow:
        verdict, reason = "inconclusive", "Flow change unresolved"
    elif gap > band:
        verdict, reason = "contradicted", f"|dResSim - dFlow| {gap:.3g} > band {band:.3g}"
    elif d_ours == 0.0 or abs(d_ours) < multiple * e_ours:
        verdict, reason = "inconclusive", "ResSim change unresolved"
    elif d_ours * d_flow < 0:
        verdict, reason = "contradicted", "opposite sign"
    elif band >= BANDS["max_band_of_flow_change"] * abs(d_flow):
        verdict = "inconclusive"
        reason = f"band is {100 * band / abs(d_flow):.1f} % of Flow's change"
    else:
        verdict, reason = "supported", ""
    return {**result, "verdict": verdict, "reason": reason}


def judge_change(name: str, ours: tuple[dict, dict], flow: tuple[dict, dict]) -> dict:
    """A change between neighbouring kv/kh values at the finest level, on both refinement axes."""
    grids, steps = LADDER["grid_levels"], LADDER["ts_levels"]
    axes = {"grid": [(r, steps[-1]) for r in REFINE_GRIDS],
            "timestep": [(FINE_R, ts) for ts in steps]}
    return judge_sequences(change_sequences(ours, name, axes), change_sequences(flow, name, axes))


def below_noise_floor(name: str, sequence: list[float]) -> bool:
    """Whether the full spread of a sequence, not just each step, is below the noise floor."""
    if not all(math.isfinite(value) for value in sequence):
        return False  # No breakthrough at some level is a different answer, not noise.
    floor = BANDS["refinement_noise_floor"][UNITS.get(name, "fraction")]
    return max(sequence) - min(sequence) < floor


def refinement_verdict(name: str, ours: dict, flow: dict) -> tuple[str, str]:
    reasons, verdict = [], "supported"
    for axis in ("grid", "ts"):
        if not ours["refinement"][name][axis]["passes"]:
            flow_ok = flow["refinement"][name][axis]["passes"]
            noise = below_noise_floor(name, ours["refinement"][name][f"{axis}_values"])
            verdict = "inconclusive"
            reasons.append(f"{axis} sequence does not contract"
                           + (" (nor does Flow's)" if not flow_ok
                              else "" if noise else " where Flow's does")
                           + (" (spread below the noise floor)" if noise else ""))
    return verdict, "; ".join(reasons)


def run_check_verdict(p: dict) -> tuple[str, list[str]]:
    reasons = []
    if p["missing"]:
        reasons.append(f"missing runs: {', '.join(p['missing'])}")
    if p["incomplete"]:
        reasons.append(f"did not reach the horizon: {'; '.join(p['incomplete'])}")
        return "contradicted", reasons
    if reasons:
        return "inconclusive", reasons
    worst_sum = max(c["allocation_sum"] for c in p["checks"].values())
    worst_closure = max(max(c["closure_water"], c["closure_oil"]) for c in p["checks"].values())
    worst_bhp = max(c["max_injector_bhp"] for c in p["checks"].values())
    if worst_sum > BANDS["allocation_sum_relative"]:
        reasons.append(f"allocation sum off by {worst_sum:.2e}")
    if worst_closure > BANDS["closure_of_pore_volume"][p["solver"]]:
        reasons.append(f"closure {worst_closure:.2e} of pore volume")
    if worst_bhp >= 500.0 - 1e-6:
        reasons.append(f"injector reached its 500 bar limit ({worst_bhp:.4g} bar)")
    return ("contradicted" if reasons else "supported"), reasons


def revision() -> str:
    return subprocess.run(["git", "describe", "--always", "--dirty", "--abbrev=8"],
                          capture_output=True, text=True, cwd=HERE).stdout.strip()


def fmt(value: float, name: str) -> str:
    if math.isnan(value):
        return "—"
    if name in ("t_bt",):
        return f"{value:.3f}"
    if name == "bhp_inj":
        return f"{value:.3f}"
    return f"{value:.5f}"


def percent_of_flow(value: float, flow_change: float) -> str:
    if not math.isfinite(value) or not math.isfinite(flow_change) or flow_change == 0.0:
        return "—"
    return f"{value / abs(flow_change):.3%}"


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__.splitlines()[0])
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--markdown", type=Path)
    parser.add_argument("--json", type=Path)
    parser.add_argument("--legacy-ressim-revision", help="explicit build revision for archived "
                        "ResSim records without per-record provenance; the replay is marked unverified")
    args = parser.parse_args()
    kvs = LADDER["kvkh"]
    points = {(s, kv): point(args.out, s, kv, args.legacy_ressim_revision)
              for s in (*SOLVERS, "flow") for kv in kvs}
    records_rev, records_binary = records_build(points, args.legacy_ressim_revision)
    legacy = records_binary is None and records_rev is not None
    if len(FLOW_VERSIONS) > 1:
        raise SystemExit(f"Flow records come from more than one Flow: {sorted(FLOW_VERSIONS)}")
    complete = {k: p for k, p in points.items() if "values" in p}
    changes = {}
    for s in SOLVERS:
        for a, b in zip(kvs, kvs[1:]):
            pair = ((s, a), (s, b)), (("flow", a), ("flow", b))
            if all(k in complete for k in (*pair[0], *pair[1])):
                changes[(s, a, b)] = {
                    name: judge_change(name, (complete[pair[0][0]], complete[pair[0][1]]),
                                       (complete[pair[1][0]], complete[pair[1][1]]))
                    for name in BANDED}
    rows = []
    for s in SOLVERS:
        for kv in kvs:
            p = points[(s, kv)]
            verdict, reasons = run_check_verdict(p)
            refinement = {}
            if (s, kv) in complete and ("flow", kv) in complete:
                for name in BANDED:
                    v, why = refinement_verdict(name, complete[(s, kv)], complete[("flow", kv)])
                    if v != "supported":
                        refinement[name] = (v, why)
                        verdict = worst(verdict, v)
            elif ("flow", kv) not in complete:
                verdict = worst(verdict, "inconclusive")
                reasons.append("Flow reference incomplete")
            for a, b in zip(kvs, kvs[1:]):
                if kv not in (a, b):
                    continue
                per = changes.get((s, a, b))
                if per is None:
                    verdict = worst(verdict, "inconclusive")
                    reasons.append(f"{a:g}→{b:g} sensitivity unavailable (incomplete runs)")
                else:
                    verdict = worst(verdict, *(change["verdict"] for change in per.values()))
            rows.append({"solver": s, "kvkh": kv, "verdict": verdict, "reasons": reasons,
                         "refinement": refinement})

    lines = []
    rev = revision()
    lines.append(f"Ladder `{LADDER_PATH.name}` (grid levels split "
                 f"{'the layers only' if LADDER.get('grid_mode') == 'z' else 'every cell'}). "
                 f"Judged by `tools/layered_kvkh_audit/judge.py` at `{rev}` on ResSim records "
                 f"built from `{records_rev or 'unknown (no ResSim records)'}`"
                 f"{' (legacy, build reported by caller and unverified)' if legacy else ''}; "
                 f"Flow records from `{next(iter(FLOW_VERSIONS), 'none').splitlines()[0]}`, each "
                 f"checked against its deck and time-step cap; bands **{LADDER['bands_status']}**.\n")
    if REFUSED:
        lines.append("Refused Flow records (counted as missing): "
                     + "; ".join(f"{key(kv, r)}.ts{ts}: {why}"
                                 for (kv, r, ts), why in sorted(REFUSED.items())) + "\n")
    # Point table.
    n_runs = len(LADDER["grid_levels"]) * len(LADDER["ts_levels"])
    fine_ts = LADDER["ts_levels"][-1]
    lines.append(f"| kv/kh | Solver | Verdict | Horizon (all {n_runs} runs) | "
                 f"Substeps r{BASE_R}·ts0 / r{FINE_R}·ts{fine_ts} | "
                 "Worst closure (PV) | Worst allocation sum | Max injector BHP | "
                 "Grid contraction, worst | Timestep contraction, worst | Not supported because |")
    lines.append("| ---: | --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |")
    for row in rows:
        p = points[(row["solver"], row["kvkh"])]
        c = p["checks"]
        days = LADDER["horizon_days"]
        horizon = (f"{days:g} / {days:g} d" if not p["incomplete"] and not p["missing"]
                   else "; ".join(p["incomplete"] + p["missing"]))
        sub = " / ".join(str(c[rt]["substeps"]) if rt in c and c[rt]["substeps"] is not None else "—"
                         for rt in ((BASE_R, 0), (FINE_R, fine_ts)))
        measured = [x for x in c.values() if x["substeps"] is not None]
        closure = max((max(x["closure_water"], x["closure_oil"]) for x in measured), default=math.nan)
        alloc = max((x["allocation_sum"] for x in measured), default=math.nan)
        bhp = max((x["max_injector_bhp"] for x in measured), default=math.nan)
        if "refinement" in p:
            grid_c = max(p["refinement"][n]["grid"]["contraction"] for n in BANDED)
            ts_c = max(p["refinement"][n]["ts"]["contraction"] for n in BANDED)
        else:
            grid_c = ts_c = math.nan
        why = list(row["reasons"])
        why += [f"`{n}`: {w}" for n, (_, w) in row["refinement"].items()]
        for (s, a, b), per in changes.items():
            if s == row["solver"] and row["kvkh"] in (a, b):
                why += [f"{a}→{b} `{n}`: {ch['verdict']} ({ch['reason']})"
                        for n, ch in per.items() if ch["verdict"] != "supported"]
        lines.append(f"| {row['kvkh']} | {LABEL[row['solver']]} | **{row['verdict']}** | {horizon} | "
                     f"{sub} | {closure:.1e} | {alloc:.1e} | {bhp:.2f} bar | {grid_c:.2f} | {ts_c:.2f} | "
                     f"{'<br>'.join(why) if why else '—'} |")
    lines.append("")
    lines.append("ResSim not converged where Flow is (spread above the noise floor; a missing error "
                 "estimate, not a disagreement with Flow):\n")
    for row in rows:
        named = [f"`{n}` {why}" for n, (_, why) in row["refinement"].items()
                 if "where Flow's does" in why]
        if named:
            lines.append(f"- {LABEL[row['solver']]}, kv/kh {row['kvkh']}: {'; '.join(named)}")
    lines.append("")
    # Flow's own refinement.
    lines.append("Flow's own refinement (the reference): worst contraction over the banded observables.\n")
    lines.append("| kv/kh | Grid, worst | Timestep, worst | Sequences failing the 0.8 rule | "
                 f"Time steps r{BASE_R}·L0 / r{FINE_R}·L{fine_ts} |")
    lines.append("| ---: | ---: | ---: | --- | ---: |")
    for kv in kvs:
        p = points[("flow", kv)]
        if "refinement" not in p:
            lines.append(f"| {kv} | — | — | incomplete | — |")
            continue
        failing = [f"`{n}` {axis}" for n in BANDED for axis in ("grid", "ts")
                   if not p["refinement"][n][axis]["passes"]]
        c = p["checks"]
        lines.append(f"| {kv} | {max(p['refinement'][n]['grid']['contraction'] for n in BANDED):.2f} | "
                     f"{max(p['refinement'][n]['ts']['contraction'] for n in BANDED):.2f} | "
                     f"{', '.join(failing) or 'none'} | "
                     f"{c[(BASE_R, 0)]['substeps']} / {c[(FINE_R, fine_ts)]['substeps']} |")
    lines.append("")
    # Values at the finest level.
    lines.append(f"Values at the finest level (r = {FINE_R}, ts = {fine_ts}), ± the numerical error (grid + timestep); "
                 "n/e: not estimable, a sequence that does not contract.\n")
    shown = ("rf", "wct", "t_bt", "bhp_inj", "prod_L0", "prod_L4", "inj_L0", "inj_L4")
    lines.append("| kv/kh | Solver | " + " | ".join(f"`{n}`" for n in shown) + " |")
    lines.append("| ---: | --- |" + " ---: |" * len(shown))
    for kv in kvs:
        for s in ("flow", *SOLVERS):
            p = points[(s, kv)]
            if "values" not in p:
                lines.append(f"| {kv} | {LABEL[s]} |" + " — |" * len(shown))
                continue
            cells = [f"{fmt(p['values'][n], n)} ± "
                     + ("n/e" if math.isnan(p['errors'][n]) else f"{p['errors'][n]:.1e}")
                     for n in shown]
            lines.append(f"| {kv} | {LABEL[s]} | " + " | ".join(cells) + " |")
    lines.append("")
    # Sensitivity table.
    lines.append("Sensitivity: change between neighbouring kv/kh values at the finest level, "
                 "ResSim's against Flow's, each change judged as its own grid and timestep sequence. "
                 "Band = max(10 % of Flow's change, 2 × combined error); — where not estimable. A band of "
                 "100 % of Flow's change or more supports nothing.\n")
    lines.append("| Change | Solver | Observable | ResSim Δ | Flow Δ | Gap | Band | Gap / abs(Flow Δ) "
                 "| Band / abs(Flow Δ) | Verdict |")
    lines.append("| --- | --- | --- | ---: | ---: | ---: | ---: | ---: | ---: | --- |")
    for (s, a, b), per in changes.items():
        for name, ch in per.items():
            lines.append(f"| {a} → {b} | {LABEL[s]} | `{name}` | {ch['d_ours']:.4g} | "
                         f"{ch['d_flow']:.4g} | {ch['gap']:.2g} | "
                         f"{'—' if math.isnan(ch['band']) else format(ch['band'], '.2g')} | "
                         f"{percent_of_flow(ch['gap'], ch['d_flow'])} | "
                         f"{percent_of_flow(ch['band'], ch['d_flow'])} | "
                         f"{ch['verdict']}{' — ' + ch['reason'] if ch['reason'] else ''} |")
    lines.append("")
    for solver in SOLVERS:
        judged = [ch for (s, _, _), per in changes.items() if s == solver for ch in per.values()]
        if judged:
            count = {v: sum(ch["verdict"] == v for ch in judged) for v in ORDER}
            capped = sum(ch["reason"].startswith("band is ") for ch in judged)
            lines.append(f"{LABEL[solver]}: {count['supported']} supported, {count['inconclusive']} "
                         f"inconclusive ({capped} only because the band is as wide as Flow's change), "
                         f"{count['contradicted']} contradicted.\n")
    lines.append("")
    # Same grid level: only the timestep error separates the two discrete solutions.
    lines.append("Same grid level (diagnostic): ResSim's change against Flow's on each grid level, "
                 "judged by the sensitivity rule with the timestep sequence on that level alone. "
                 f"Of the {len(BANDED)} banded observables: supported (resolved, same sign, within "
                 "band) / inconclusive (unresolved or not estimable) / contradicted; then every "
                 "contradicted observable whose magnitude gap exceeds its band.\n")
    lines.append("| Change | Solver | " + " | ".join(f"r = {r}" for r in LADDER["grid_levels"]) + " |")
    lines.append("| --- | --- |" + " --- |" * len(LADDER["grid_levels"]))
    same_grid = {}
    for s in SOLVERS:
        for a, b in zip(kvs, kvs[1:]):
            cells = []
            for r in LADDER["grid_levels"]:
                pairs = [(points[(who, a)], points[(who, b)]) for who in (s, "flow")]
                if any("obs" not in q for pair in pairs for q in pair):
                    cells.append("—")
                    continue
                axes = {"timestep": [(r, ts) for ts in LADDER["ts_levels"]]}
                per = {name: judge_sequences(change_sequences(pairs[0], name, axes),
                                             change_sequences(pairs[1], name, axes))
                       for name in BANDED}
                same_grid[f"{s}:{a}->{b}:r{r}"] = per
                count = {v: sum(c["verdict"] == v for c in per.values()) for v in ORDER}
                outside = [n for n, c in per.items()
                           if c["verdict"] == "contradicted" and c["gap"] > c["band"]]
                resolved = [n for n, c in per.items() if c["verdict"] == "supported"]
                cells.append(f"{count['supported']} / {count['inconclusive']} / "
                             f"{count['contradicted']}"
                             + (f"; outside band: {', '.join(outside)}" if outside else "")
                             + (f"<br>resolved: {', '.join(resolved)}" if resolved else ""))
            lines.append(f"| {a} → {b} | {LABEL[s]} | " + " | ".join(cells) + " |")
    lines.append("")
    # Base grid (what the browser runs).
    lines.append("Base grid, base timestep (r = 1, ts = 0; what the browser runs): values against Flow's "
                 "at the same level.\n")
    lines.append("| kv/kh | Solver | " + " | ".join(f"`{n}`" for n in shown) + " |")
    lines.append("| ---: | --- |" + " ---: |" * len(shown))
    for kv in kvs:
        for s in ("flow", *SOLVERS):
            p = points[(s, kv)]
            if "obs" not in p:
                continue
            o = p["obs"][(BASE_R, 0)]
            lines.append(f"| {kv} | {LABEL[s]} | " + " | ".join(fmt(o[n], n) for n in shown) + " |")
    # Production worker, base grid.
    worker_path = args.out / "worker.json"
    if worker_path.exists():
        worker = json.loads(worker_path.read_text())
        lines.append("")
        lines.append("Production worker (`run_worker.mjs`, shipped wasm through `sim.worker.ts`), "
                     "base grid and timestep, against the native run of the same point.\n")
        lines.append("| kv/kh | Solver | Achieved / requested | Terminal | Substeps (native) | "
                     "Wall | Cumulative oil, water, injection: largest relative gap to native |")
        lines.append("| ---: | --- | --- | --- | ---: | ---: | ---: |")
        for run in worker["runs"]:
            native = points[(run["solver"], run["kvkh"])]["runs"].get((BASE_R, 0))
            if native is None or not native["reports"]:
                gap, nsub = "—", "—"
            else:
                end = native["reports"][-1]
                gap = max(abs(a - b) / abs(b) for a, b in zip(run["cumulative"], end["cum_well"]) if b)
                gap, nsub = f"{gap:.1e}", end["substeps"]
            terminal = ", ".join(t["type"] for t in run["terminal"])
            warnings = f"; warnings: {'; '.join(run['solverWarnings'])}" if run["solverWarnings"] else ""
            lines.append(f"| {run['kvkh']} | {LABEL[run['solver']]} | {run['achievedDays']:.6g} / "
                         f"{run['requestedDays']:g} d | {terminal}{warnings} | {run['substeps']} ({nsub}) | "
                         f"{run['wallMs'] / 1000:.1f} s | {gap} |")
    text = "\n".join(lines) + "\n"
    print(text)
    if args.markdown:
        args.markdown.write_text(text)
    if args.json:
        dump = {"revision": rev, "records_revision": records_rev, "records_binary_sha256": records_binary,
                "legacy_ressim": legacy, "rows": rows,
                "values": {f"{s}:{kv}": {"values": p.get("values"), "errors": p.get("errors")}
                           for (s, kv), p in points.items()},
                "changes": {f"{s}:{a}->{b}": per for (s, a, b), per in changes.items()},
                "same_grid": same_grid,
                # Every run's observables and checks: enough to judge again under other bands.
                "runs": {f"{key(kv, r)}.ts{ts}.{s}": {"observables": o, "checks": p["checks"][(r, ts)]}
                         for (s, kv), p in points.items() for (r, ts), o in p.get("obs", {}).items()}}
        # One line per top-level entry, so a committed copy diffs by section.
        body = ",\n".join(f"{json.dumps(k)}: {json.dumps(v, default=str)}" for k, v in dump.items())
        args.json.write_text("{\n" + body + "\n}\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
