#!/usr/bin/env python3
"""Independent oracle for #216: one closed black-oil cell produced by one rate-controlled well
with a minimum-BHP limit.

Written from the model ResSim documents for a constant-compressibility (no PVT table) payload,
not from its code, so agreement is evidence rather than a tautology:

* pore volume  PV(p) = PV_ref * exp(c_r (p - p_ref))                     (Eclipse ROCK, exp form)
* oil FVF      B_o(p) = B_o,ref * exp(-c_o (p - p_ref))                  (Eclipse PVCDO)
* water FVF    1/B_w(p) = (1 + X + X^2/2) / B_w,ref, X = c_w (p - p_ref) (Eclipse PVTW)
* Corey relative permeability on the normalized saturation, constant viscosities
* Peaceman well index  WI = 2 pi C k h / (ln(r_o / r_w) + s), C = 8.5269888e-3 (m3/day/bar per
  mD m / cP), r_o = 0.28 sqrt(sqrt(ky/kx) dx^2 + sqrt(kx/ky) dy^2) / ((ky/kx)^1/4 + (kx/ky)^1/4)
* rate control: the total reservoir liquid rate equals the target, split by mobility; the BHP
  that delivers it is p - q / (WI lambda_t). When that falls below the limit the well flows at
  the limit: q_phase = WI lambda_phase (p - BHP_min).

Reference pressures are the initial pressure (the engine's default when none is given). The state
is the surface-volume inventory (N_o, N_w); the cell pressure is the root of
N_o B_o(p) + N_w B_w(p) = PV(p), and the saturations follow from it.

Integration is classical RK4 on a fixed step with the switch located by bisection inside the step
that crosses it. `--check` integrates at h and h/2 and reports the largest difference, the
oracle's own error estimate.

Standard library only.

    python3 tools/blackoil_control_switch/oracle.py ladder.json            # print oracle values
    python3 tools/blackoil_control_switch/oracle.py ladder.json --json out # write them
    python3 tools/blackoil_control_switch/oracle.py ladder.json --design   # targets for a switch time
"""
from __future__ import annotations

import argparse
import json
import math
from dataclasses import dataclass
from pathlib import Path

DARCY_METRIC = 8.526_988_8e-3


@dataclass(frozen=True)
class Cell:
    """Every physical input the oracle needs, read from the worker's create-payload state."""

    dx: float
    dy: float
    dz: float
    porosity: float
    kx: float
    ky: float
    p_init: float
    sw_init: float
    c_o: float
    c_w: float
    c_r: float
    b_o_ref: float
    b_w_ref: float
    mu_o: float
    mu_w: float
    s_wc: float
    s_or: float
    n_w: float
    n_o: float
    k_rw_max: float
    k_ro_max: float
    well_radius: float
    skin: float
    bhp_min: float

    @classmethod
    def from_state(cls, s: dict) -> "Cell":
        # The defaults are buildCreatePayloadFromState's, stated here so the oracle does not depend
        # on the app; run_worker.mjs records the payload the app actually built for comparison.
        g = lambda key, default: float(s.get(key, default))  # noqa: E731
        return cls(
            dx=g("cellDx", 10), dy=g("cellDy", 10), dz=g("cellDz", 1), porosity=g("porosity", 0.2),
            kx=g("uniformPermX", 100), ky=g("uniformPermY", 100),
            p_init=g("initialPressure", 300), sw_init=g("initialSaturation", 0.3),
            c_o=g("c_o", 1e-5), c_w=g("c_w", 3e-6), c_r=g("rock_compressibility", 1e-6),
            b_o_ref=g("volume_expansion_o", 1.0), b_w_ref=g("volume_expansion_w", 1.0),
            mu_o=g("mu_o", 1.0), mu_w=g("mu_w", 0.5),
            s_wc=g("s_wc", 0.1), s_or=g("s_or", 0.1), n_w=g("n_w", 2), n_o=g("n_o", 2),
            k_rw_max=g("k_rw_max", 1.0), k_ro_max=g("k_ro_max", 1.0),
            well_radius=g("well_radius", 0.1), skin=g("well_skin", 0.0), bhp_min=g("bhpMin", 0.0),
        )

    # --- property laws -------------------------------------------------------------------------
    def pv(self, p: float) -> float:
        return self.dx * self.dy * self.dz * self.porosity * math.exp(self.c_r * (p - self.p_init))

    def b_o(self, p: float) -> float:
        return self.b_o_ref * math.exp(-self.c_o * (p - self.p_init))

    def b_w(self, p: float) -> float:
        x = self.c_w * (p - self.p_init)
        return self.b_w_ref / (1.0 + x + 0.5 * x * x)

    def mobilities(self, sw: float) -> tuple[float, float]:
        se = min(max((sw - self.s_wc) / (1.0 - self.s_wc - self.s_or), 0.0), 1.0)
        return (
            self.k_ro_max * (1.0 - se) ** self.n_o / self.mu_o,
            self.k_rw_max * se ** self.n_w / self.mu_w,
        )

    def well_index(self) -> float:
        a, b = math.sqrt(self.ky / self.kx), math.sqrt(self.kx / self.ky)
        r_o = 0.28 * math.sqrt(a * self.dx**2 + b * self.dy**2) / (a**0.5 + b**0.5)
        k = math.sqrt(self.kx * self.ky)
        return 2.0 * math.pi * DARCY_METRIC * k * self.dz / (math.log(r_o / self.well_radius) + self.skin)

    # --- state ---------------------------------------------------------------------------------
    def initial_inventory(self) -> tuple[float, float]:
        p = self.p_init
        return ((1.0 - self.sw_init) * self.pv(p) / self.b_o(p), self.sw_init * self.pv(p) / self.b_w(p))

    def pressure(self, n_o: float, n_w: float, guess: float) -> float:
        """Root of N_o B_o(p) + N_w B_w(p) - PV(p): Newton with a numerical slope, then a polish."""
        f = lambda p: n_o * self.b_o(p) + n_w * self.b_w(p) - self.pv(p)  # noqa: E731
        p = guess
        for _ in range(60):
            h = 1e-3
            slope = (f(p + h) - f(p - h)) / (2 * h)
            step = f(p) / slope
            p -= step
            if abs(step) < 1e-13 * max(1.0, abs(p)):
                break
        return p

    def evaluate(self, n_o: float, n_w: float, guess: float, q_target: float):
        """Pressure, Sw, active control, flowing BHP and surface phase rates for one state."""
        p = self.pressure(n_o, n_w, guess)
        sw = n_w * self.b_w(p) / self.pv(p)
        lam_o, lam_w = self.mobilities(sw)
        lam_t = lam_o + lam_w
        wi = self.well_index()
        bhp_needed = p - q_target / (wi * lam_t) if q_target > 0 else p
        if q_target > 0 and bhp_needed >= self.bhp_min:
            control, bhp = "rate", bhp_needed
            q_t = q_target
        else:
            control, bhp = "bhp", self.bhp_min if q_target > 0 else p
            q_t = max(wi * lam_t * (p - self.bhp_min), 0.0) if q_target > 0 else 0.0
        q_o = q_t * lam_o / lam_t
        q_w = q_t * lam_w / lam_t
        return {
            "p": p, "sw": sw, "control": control, "bhp": bhp, "bhp_needed": bhp_needed,
            "q_o_res": q_o, "q_w_res": q_w, "q_o_sc": q_o / self.b_o(p), "q_w_sc": q_w / self.b_w(p),
        }


def surface_rates_at(cell: Cell, p: float, sw: float, q_target: float, bhp_limited: bool) -> tuple[float, float]:
    """Surface oil and water rates at a given (p, Sw) under the given control: the end-of-step
    rate of a state the engine reports, by the same laws as `Cell.evaluate`."""
    lam_o, lam_w = cell.mobilities(sw)
    lam_t = lam_o + lam_w
    if q_target <= 0:
        return 0.0, 0.0
    if bhp_limited:
        q_t = max(cell.well_index() * lam_t * (p - cell.bhp_min), 0.0)
    else:
        q_t = q_target
    return q_t * lam_o / lam_t / cell.b_o(p), q_t * lam_w / lam_t / cell.b_w(p)




def integrate(cell: Cell, q_target: float, times: list[float], h: float):
    """RK4 from t = 0 to each requested time; the control switch is located inside its step."""
    n0 = cell.initial_inventory()
    state = [n0[0], n0[1]]
    guess = cell.p_init
    t = 0.0
    switch = None
    if q_target > 0 and cell.evaluate(state[0], state[1], guess, q_target)["control"] == "bhp":
        switch = 0.0

    wi = cell.well_index()

    def rhs(y, mode, g):
        """d(N_o, N_w)/dt under a fixed control mode, so a step never switches mid-stage."""
        p = cell.pressure(y[0], y[1], g)
        sw = y[1] * cell.b_w(p) / cell.pv(p)
        lam_o, lam_w = cell.mobilities(sw)
        if mode == "rate":
            q_o, q_w = (q_target * lam / (lam_o + lam_w) for lam in (lam_o, lam_w))
        elif mode == "bhp":
            q_o, q_w = (max(wi * lam * (p - cell.bhp_min), 0.0) for lam in (lam_o, lam_w))
        else:
            q_o = q_w = 0.0
        return [-q_o / cell.b_o(p), -q_w / cell.b_w(p)], p

    def rk4(y, dt, mode, g):
        k1, g = rhs(y, mode, g)
        k2, _ = rhs([y[i] + 0.5 * dt * k1[i] for i in range(2)], mode, g)
        k3, _ = rhs([y[i] + 0.5 * dt * k2[i] for i in range(2)], mode, g)
        k4, _ = rhs([y[i] + dt * k3[i] for i in range(2)], mode, g)
        return [y[i] + dt / 6.0 * (k1[i] + 2 * k2[i] + 2 * k3[i] + k4[i]) for i in range(2)], g

    def mode_at(y, g):
        if q_target <= 0:
            return "none"
        return cell.evaluate(y[0], y[1], g, q_target)["control"]

    mode = mode_at(state, guess)
    out = []
    for t_end in times:
        while t < t_end - 1e-15:
            dt = min(h, t_end - t)
            trial, guess = rk4(state, dt, mode, guess)
            new_mode = mode_at(trial, guess) if mode == "rate" else mode
            if mode == "rate" and new_mode == "bhp":
                lo, hi = 0.0, dt
                for _ in range(80):
                    mid = 0.5 * (lo + hi)
                    y_mid, _ = rk4(state, mid, "rate", guess)
                    if mode_at(y_mid, guess) == "rate":
                        lo = mid
                    else:
                        hi = mid
                state, guess = rk4(state, lo, "rate", guess)
                t += lo
                switch = t
                mode = "bhp"
                continue
            state, t = trial, t + dt
        ev = cell.evaluate(state[0], state[1], guess, q_target)
        out.append({
            "t": t_end, **ev,
            "cum_o_sc": n0[0] - state[0], "cum_w_sc": n0[1] - state[1],
            "n_o": state[0], "n_w": state[1],
        })
    return {"switch_time": switch, "points": out, "inventory0": {"n_o": n0[0], "n_w": n0[1]}}


def target_for_switch(cell: Cell, t_switch: float, h: float) -> float:
    """The target whose switch time is `t_switch`, by bisection on log q."""
    lo, hi = 1e-6, cell.well_index() * sum(cell.mobilities(cell.sw_init)) * (cell.p_init - cell.bhp_min)
    for _ in range(60):
        mid = math.sqrt(lo * hi)
        ts = integrate(cell, mid, [t_switch * 1.5], h)["switch_time"]
        if ts is None or ts > t_switch:
            lo = mid
        else:
            hi = mid
    return math.sqrt(lo * hi)


def main() -> int:
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("ladder", type=Path)
    ap.add_argument("--json", type=Path, help="write the oracle values here")
    ap.add_argument("--h", type=float, default=1e-4, help="RK4 step, days")
    ap.add_argument("--design", action="store_true", help="print the targets for the ladder's design switch times")
    args = ap.parse_args()
    ladder = json.loads(args.ladder.read_text())
    cell = Cell.from_state(ladder["base"])
    wi = cell.well_index()
    lam_t0 = sum(cell.mobilities(cell.sw_init))
    print(f"WI = {wi:.12g} m3/day/bar/cP, PI(t=0) = WI*lambda_t = {wi * lam_t0:.12g} m3/day/bar")
    print(f"deliverability at t=0 = {wi * lam_t0 * (cell.p_init - cell.bhp_min):.12g} m3/day")

    if args.design:
        for t_s in ladder.get("design_switch_times", []):
            print(f"switch at {t_s} d  <-  target {target_for_switch(cell, t_s, args.h):.12g} m3/day")
        return 0

    times = sorted({float(t) for t in ladder["compare_times"]})
    results = {}
    for target in ladder["targets"]:
        key, q = target["key"], float(target["q"])
        fine = integrate(cell, q, times, args.h)
        half = integrate(cell, q, times, args.h / 2)
        err = 0.0
        for a, b in zip(fine["points"], half["points"]):
            for name in ("p", "cum_o_sc", "cum_w_sc", "q_o_sc", "q_w_sc", "bhp"):
                err = max(err, abs(a[name] - b[name]))
        if fine["switch_time"] is not None and half["switch_time"] is not None:
            err = max(err, abs(fine["switch_time"] - half["switch_time"]))
        results[key] = {"q": q, **half, "oracle_error_estimate": err}
        ts = half["switch_time"]
        print(f"{key:>10} q={q:<14.8g} switch={('%.12g' % ts) if ts is not None else 'none':<16} "
              f"oracle err {err:.2e}")
        for pt in half["points"]:
            print(f"{'':>12} t={pt['t']:<5g} p={pt['p']:.10f} sw={pt['sw']:.10f} {pt['control']:<4} "
                  f"bhp={pt['bhp']:.10f} qo={pt['q_o_sc']:.6e} cumo={pt['cum_o_sc']:.10e} cumw={pt['cum_w_sc']:.10e}")
    if args.json:
        args.json.write_text(json.dumps({"well_index": wi, "targets": results}, indent=1) + "\n")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
