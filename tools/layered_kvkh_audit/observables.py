"""#217 observables, from one ResSim or Flow record (`opm_layered_kvkh_run_ressim` / `flow_record.py`).

Shared by `judge.py` and the `layered-kvkh` ladder of `tools/opm_flow/grid_refinement_referee.py`,
so the referee and the judge cannot measure different things. Defined before any sweep was run
(`ladder.json` fixes the time, the threshold and the horizon):

* `rf`: oil recovery at the fixed time, cumulative oil over the simulator's own initial oil in
  place (Flow's from its first time step: `FOIP + FOPT`).
* `wct`: surface water cut at the fixed time, from the report-time (last step) rates.
* `t_bt`: water breakthrough, the time the report-time water cut first reaches the threshold,
  interpolated linearly between the two reports that bracket it.
* `bhp_inj`: the rate-controlled injector's BHP at its 2 m datum at the fixed time.
* `prod_L<n>` / `inj_L<n>`: completion allocation by base-grid layer `n`, the share of the well's
  cumulative surface liquid (producer) or water (injector) through that layer's completions up to
  the fixed time. Cumulative, so an interval quantity.

Instantaneous allocation at the fixed time (`inst_prod_L<n>`) and the last report interval's
average rates are reported as diagnostics, never banded: they are kept apart from the interval
quantities, as #212 requires.
"""
from __future__ import annotations

from typing import Any

LAYERS = 5
BANDED = ("rf", "wct", "t_bt", "bhp_inj",
          *(f"prod_L{n}" for n in range(LAYERS)), *(f"inj_L{n}" for n in range(LAYERS)))
UNITS = {"rf": "fraction", "wct": "fraction", "t_bt": "d", "bhp_inj": "bar"}


def report_at(record: dict, time: float) -> int:
    for index, report in enumerate(record["reports"]):
        if abs(report["t"] - time) <= 1e-7 * max(1.0, time):
            return index
    raise KeyError(f"{record.get('key')}: no report at {time} d")


def water_cut(report: dict) -> float:
    oil, water = report["inst_well"][0], report["inst_well"][1]
    total = oil + water
    return water / total if total > 0 else 0.0


def initial_oil(record: dict) -> float:
    if record["solver"] == "flow":
        return record["closure_baseline_sc"][1]
    return record["initial_inventory_sc"][1]


def by_layer(values: list[float], layers: list[float]) -> list[float]:
    total = [0.0] * LAYERS
    for value, layer in zip(values, layers):
        total[int(layer)] += value
    return total


def observables(record: dict, ladder: dict[str, Any]) -> dict[str, float]:
    """The banded observables and their diagnostics for one complete record."""
    reports = record["reports"]
    i = report_at(record, ladder["fixed_time_days"])
    at = reports[i]
    out: dict[str, float] = {}
    out["rf"] = at["cum_well"][0] / initial_oil(record)
    out["wct"] = water_cut(at)
    threshold = ladder["breakthrough_water_cut"]
    out["t_bt"] = float("nan")
    previous_t, previous_wct = 0.0, 0.0
    for report in reports:
        wct = water_cut(report)
        if wct >= threshold:
            fraction = (threshold - previous_wct) / (wct - previous_wct)
            out["t_bt"] = previous_t + fraction * (report["t"] - previous_t)
            break
        previous_t, previous_wct = report["t"], wct
    out["bhp_inj"] = at["bhp"][0]
    produced = [w + o for w, o in zip(at["cum_prod_water"], at["cum_prod_oil"])]
    prod = by_layer(produced, record["producer_layer"])
    inj = by_layer(at["cum_inj"], record["injector_layer"])
    for n in range(LAYERS):
        out[f"prod_L{n}"] = prod[n] / sum(prod)
        out[f"inj_L{n}"] = inj[n] / sum(inj)
    inst = by_layer([w + o for w, o in zip(at["inst_prod_water"], at["inst_prod_oil"])],
                    record["producer_layer"])
    for n in range(LAYERS):
        out[f"inst_prod_L{n}"] = inst[n] / sum(inst)
    before = reports[i - 1]
    span = at["t"] - before["t"]
    out["interval_oil_rate"] = (at["cum_well"][0] - before["cum_well"][0]) / span
    out["interval_water_rate"] = (at["cum_well"][1] - before["cum_well"][1]) / span
    out["inst_oil_rate"] = at["inst_well"][0]
    out["inst_water_rate"] = at["inst_well"][1]
    return out


def checks(record: dict, ladder: dict[str, Any]) -> dict:
    """Run-level checks over every report: horizon, closure, allocation sum, injector control."""
    pore_volume = ladder["pore_volume_m3"]
    reports = record["reports"]
    if record["solver"] == "flow":
        water0, oil0 = record["closure_baseline_sc"]
    else:
        water0, oil0 = record["initial_inventory_sc"]
    closure_water = max((abs(r["inventory_sc"][0] - water0 - (r["cum_well"][2] - r["cum_well"][1]))
                         for r in reports), default=float("nan")) / pore_volume
    closure_oil = max((abs(r["inventory_sc"][1] - oil0 + r["cum_well"][0])
                       for r in reports), default=float("nan")) / pore_volume
    end = reports[-1] if reports else {}
    horizon = ladder["horizon_days"]
    return {
        "achieved_days": record["achieved_days"],
        "requested_days": record["requested_days"],
        "complete": (record["terminal"] == "complete"
                     and abs(record["achieved_days"] - horizon) < 1e-7
                     and abs(record["requested_days"] - horizon) < 1e-7
                     and abs(end.get("t", 0.0) - horizon) < 1e-7),
        "closure_water": closure_water,
        "closure_oil": closure_oil,
        "allocation_sum": max((max(r["sum_mismatch"]) for r in reports), default=float("nan")),
        "max_injector_bhp": max((r["bhp"][0] for r in reports), default=float("nan")),
        "substeps": end.get("substeps"),
        "newton": end.get("newton"),
        "retries": end.get("retries"),
        "warnings": len(record.get("warnings") or []),
    }
