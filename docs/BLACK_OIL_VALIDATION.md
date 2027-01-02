# Black-Oil Validation

Authoritative record for how the black-oil path is graded: the SPE1 comparative-solution
acceptance criteria, the depletion grid-convergence checks, and the solver safeguards a user
should know about when reading black-oil results.

Companion documents: `docs/UNIT_SYSTEM.md` (units, equations, PVT notes),
`docs/THREE_PHASE_IMPLEMENTATION_NOTES.md` (three-phase implementation state),
`docs/P4_TWO_PHASE_BENCHMARKS.md` (two-phase Buckley-Leverett policy).

## 1. SPE1 acceptance criteria

**Case.** SPE Comparative Solution Project #1 (Odeh 1981, SPE 9723), Case 1: 10×10×3 grid,
1000 ft × 1000 ft cells, layer thicknesses 20/30/50 ft, layer permeabilities 500/50/200 mD,
gas injection at (1,1) in the top layer, producer at (10,10) in the bottom layer, producer
20,000 STB/day oil with a 1000 psia BHP floor, injector 100 MMscf/day with a 9014 psia ceiling.

**Reference.** `flow 2026.04` on `OPM/opm-common/tests/SPE1CASE1.DATA` — the same series the
frontend overlays on the `spe1_gas_injection` scenario
(`src/lib/catalog/opm-flow-results/spe1_gas_injection.json`). The Rust test embeds the yearly field-pressure and producing-GOR samples plus
the producer oil-rate report schedule so the engine can be graded without the frontend.

**Where.** `src/lib/ressim/src/tests/spe1_acceptance.rs`.

| Criterion | Tolerance | Worst measured error |
|---|---|---|
| Field average reservoir pressure, yearly to 3650 d | 3 % | 1.60 % (at 1095 d) |
| Producer surface oil rate, yearly to 3650 d | 8 % | 3.15 % (at 3285 d) |
| Producing GOR, yearly to 3650 d | 12 % | 4.30 % (at 3285 d) |
| Producer holds the 3179.74 Sm³/d surface target while the reference is on plateau (≤ 730 d) | 0.5 % | met |
| Oil material-balance drift vs STOIIP | 1 % | within band at every checkpoint |
| Gas material-balance drift vs gas handled (initial free + dissolved in place, plus cumulative injection) | 1 % | within band at every checkpoint |
| Solver warnings during the run | none | none |

Tolerances are acceptance criteria with deliberate headroom (roughly 1.9×–2.8× the measured
error), not tuned-to-the-build benchmark tolerances. They are not to be widened to make a change
pass; a regression that breaks one is a physics or solver finding.

The gas material-balance denominator is total surface gas handled by the case, not cumulative
injection alone. Early in the run, injection is small compared with the gas already dissolved in
the oil, so an injection-only denominator makes an unchanged absolute drift look like a
time-dependent error (2.9 % at 365 d against injection, 0.27 % against gas handled).

### Replay

Fast gate (first reference year, ~12 s debug) — runs by default and in
`bash scripts/validate-solver-coverage.sh fim`:

```bash
cargo test --manifest-path src/lib/ressim/Cargo.toml spe1_first_year_matches_published_reference -- --nocapture
```

Full 10-year acceptance replay (~3 s release, ~90 s debug) — `#[ignore]`d, so it must be asked
for explicitly:

```bash
cargo test --release --manifest-path src/lib/ressim/Cargo.toml spe1_full_horizon_matches_published_reference -- --ignored --nocapture
```

### Recorded baseline

Committed revision `5c29e0e`, clean tree, measured 2026-09-25 (release). Solver FIM (the catalog
default for `spe1_gas_injection`), 30-day report steps. Verbatim summary from the full replay:

```
t=  365.0 pressure_err= 0.297% oil_rate_err= 0.001% gor_err= 1.023%
t=  730.0 pressure_err= 0.952% oil_rate_err= 0.001% gor_err= 2.252%
t= 1095.0 pressure_err= 1.597% oil_rate_err= 0.477% gor_err= 1.095%
t= 1460.0 pressure_err= 1.263% oil_rate_err= 0.410% gor_err= 0.348%
t= 1825.0 pressure_err= 0.982% oil_rate_err= 1.541% gor_err= 1.081%
t= 2190.0 pressure_err= 1.031% oil_rate_err= 3.139% gor_err= 3.470%
t= 2555.0 pressure_err= 0.968% oil_rate_err= 3.088% gor_err= 3.550%
t= 2920.0 pressure_err= 0.801% oil_rate_err= 3.028% gor_err= 3.819%
t= 3285.0 pressure_err= 0.842% oil_rate_err= 3.149% gor_err= 4.295%
t= 3650.0 pressure_err= 0.918% oil_rate_err= 3.129% gor_err= 3.586%
SPE1 worst-case errors: pressure=1.597% oil_rate=3.149% gor=4.295%
```

Superseded: the provisional baseline on `0cfead9` with the then-uncommitted tests (2026-07-24)
read worst 1.728 % / 3.325 % / 4.390 %. Every figure moved by less than 0.2 percentage points.

### SPE1 under areal refinement (characterization, not a criterion)

The catalog's `grid` sensitivity offers 20×20×3 over the same domain. Refining does **not**
uniformly improve reference agreement, so it is recorded rather than asserted. Measured at
`5c29e0e` (2026-09-25), 90-day report steps:

```
nx= 10 t=  730.0 pressure_err=  0.941% oil_rate_err=  0.001% gor_err=  2.733%
nx= 10 t= 1095.0 pressure_err=  1.598% oil_rate_err=  0.410% gor_err=  1.210%
nx= 10 t= 3650.0 pressure_err=  0.920% oil_rate_err=  3.148% gor_err=  3.612%
nx= 20 t=  730.0 pressure_err=  1.856% oil_rate_err=  0.001% gor_err= 31.093%
nx= 20 t= 1095.0 pressure_err=  2.712% oil_rate_err=  6.333% gor_err=  2.206%
nx= 20 t= 3650.0 pressure_err=  0.118% oil_rate_err=  0.988% gor_err=  1.055%
```

Read together: the refined grid is *better* late (pressure 0.12 % vs 0.92 %, GOR 1.1 % vs 3.6 %
at 3650 d) and *worse* through breakthrough (GOR 31.1 % at 730 d, oil rate 6.3 % at 1095 d). The
refined case breaks gas through earlier and more sharply than the reference; once the field is
well past breakthrough it tracks the reference more closely than the coarse grid does. The
divergence is a breakthrough-timing/front-sharpness effect, not a whole-run degradation.

Material balance holds on both grids at every checkpoint, so this is a transport/well-model
question rather than a conservation defect.

**Classified 2026-09-24 (#12): accepted characterization, oracle OPM Flow at matched resolution.**
The published reference is itself a 10×10×3 result, so the refined grid's departure from it says
nothing about which one is right. `tools/opm_flow/spe1_refinement_oracle.py` derives a 20×20×3 deck
from the committed SPE1 case (same domain, half-size cells, producer in the far corner) and runs
Flow on both grids. Flow shows the same refinement effect: an earlier, sharper GOR rise.

| producing GOR [m³/m³] | 630 d | 720 d | 810 d | 1080 d | 1800 d | 3600 d |
|---|---|---|---|---|---|---|
| Flow 10×10 | 220.5 | 360.3 | 659.3 | 1306.6 | 1850.6 | 3750.5 |
| ResSim 10×10 | 221.4 | 368.3 | 695.9 | 1321.9 | 1871.2 | 3894.8 |
| Flow 20×20 | 238.9 | 450.0 | 745.7 | 1325.7 | 1848.7 | 3606.6 |
| ResSim 20×20 | 241.7 | 475.5 | 781.9 | 1340.0 | 1881.5 | 3729.0 |

ResSim tracks Flow equally well on both grids, and refinement does not open a gap to an
independent simulator. The worst differences at 90-day checkpoints are generated in
`BENCHMARKS.md` §2. The Flow rows above were re-measured on 2026-09-25, after #55 gave the deck
the `ROCK`, full saturation tables and 621.54 bar PVDG row of `SPE1CASE1.DATA`. With those, it
matches the published series to 0.45 % in pressure and 1.9 % in GOR, down from 3.0 % and 10.5 %. The 31 %
GOR "error" at 730 d is the sharper front measured against a coarser grid, and stays a
characterization, not a criterion.

**Update 2026-09-25 (#55): that 3 % / 7 % gap to Flow was the hand-written deck's** (since fixed,
see above). Written from
`make_spe1_acceptance_sim` itself (`opm/reference-decks/small-direct/spe1-10x10x3`), the same
10×10×3 case agrees with Flow to pressure −0.15 %, oil rate −0.53 %, GOR −0.80 % and cumulative
oil +0.04 %. The hand deck omits `ROCK` (Flow ran incompressible rock), which alone accounts for
pressure +3.6 % and GOR −15 %. Its SPE1-published PVTO and coarser saturation tables partly offset
that. Attribution by piecewise swap is in the small-direct README ("Generated decks for the #55
gaps"). The published-series criteria above are unaffected: they grade against Flow on
`SPE1CASE1.DATA`, which has `ROCK`. Against the fixed deck, what remains (generated in
`BENCHMARKS.md` §2) is ResSim's SPE1 *inputs*, not its solver. #57 fixed two of them together. Gas
viscosity above the 345.73 bar table top used to be held flat, and now continues the last segment:
0.042 cP at 621 bar against SPE1's 0.047. The engine setup lacked SPE1's undersaturated oil branches,
which the app scenario had all along. Either fix alone skews the gas/oil mobility ratio: gas alone
put GOR 25.8 % off Flow. #57 then gave SPE1 its rock reference pressure (porosity quoted at
14.7 psia, not the initial 331 bar), a hydrostatic initial state from the 8400 ft datum (`EQUIL`), and
the right top depth (8325 ft; the setup had used the 8400 ft datum as the top). A last bisection
attributed what remained (about 1.4 % in pressure and oil rate) to PVDG alone. SPE1CASE1 has a gas
row at 9014.7 psia (621.54 bar: Bg 0.002167, 0.047 cP), and ResSim extrapolated from 345.73 bar
instead (Bg 6.5 % low). The table's top-branch row at that pressure now carries that gas, which the
engine's gas curve reads as a node. Against Flow on the faithful deck the worst gaps went from
pressure 1.59 %, oil rate 3.30 %, GOR 5.54 % before #57 to 0.08, 0.21 and 0.69 %. Against the
published series they went from 1.60 / 3.15 / 4.30 % to 0.09 / 0.32 / 1.25 % (bands 3 / 8 / 12 %).
The GOR residual sits on the breakthrough ramp, where timing is steep.

```bash
python3 tools/opm_flow/spe1_refinement_oracle.py --out /tmp/spe1-refinement
cargo test --release --manifest-path src/lib/ressim/Cargo.toml spe1_areal_refinement_reference_error_replay -- --ignored --nocapture
```

### Three-phase IMPES saturation limits (#225)

IMPES pairs the explicit-transport limit with a check of the actual water, oil and gas saturation
changes after the trial flash. In the one-cell depletion regression, oil saturation falls as
connate water swells and gas comes out of solution in the same step.

On the original 30-day report grid, SPE1 Case 1 (`spe1-10x10x3`) exceeded the old scorecard
band for maximum final-cell pressure error. The error rose from 0.7721 bar on `b930d904`
to 1.673 bar on `9842d70c`, above the 1.015 bar threshold. Refining the Flow reference to
3- and 1.5-day reports gave final pressure errors of 1.60 and 1.59 bar on `9842d70c`, with
a reference pressure of about 220 bar in the cell with the largest error. The Flow
references differ by at most 0.0162 bar at day 3600, so Flow's report spacing accounts for
little of the increase. Against Flow at 3 days, the final gas-saturation error fell from
about 0.020 to 0.008.

The PR review swept the IMPES saturation cap while keeping its reports at 30 days, its
pressure limit at 20 bar, and its rate-change limit at 0.2. The mean is the average, across
120 reports, of each report's maximum absolute cell pressure error against 3-day Flow.

| IMPES saturation cap | Old final / mean pressure error (bar) | New final / mean pressure error (bar) |
|---|---:|---:|
| 0.05 (scorecard) | 0.70 / 2.73 | 1.60 / 2.26 |
| 0.01 (catalog SPE1 cap) | 0.31 / 0.67 | 0.23 / 0.62 |

Final-day pressure error varies non-monotonically with the cap in both versions. The
lower mean error at the scorecard cap and the close results with the tighter cap support
accepting the new baseline as a change in IMPES time-discretization error. The record
uses the original report grid and the existing scorecard bands. The sweep also encountered
the #209 control-transition stall at different caps in the two versions.
[PR #245 cap sweep](https://github.com/sergeyfarin/ressim/pull/245#pullrequestreview-6522302918) · [Cross-solver scorecard](../opm/reference-decks/small-direct/scorecard.json)

To reproduce the refined Flow comparison, run from `9842d70c` with Flow 2026.10. Generate
the two Flow decks at finer report spacings and sample their cell fields at the IMPES
report times. The final pressure errors printed for the revised run are 1.60165 and
1.59473 bar, respectively.

```bash
out=$(mktemp -d)
OPM_SMALL_CASE=spe1-10x10x3 OPM_SMALL_SOLVER=impes OPM_SMALL_OUT="$out/impes" \
  cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib -- \
  --ignored --exact tests::opm_small_direct::opm_small_direct_run_ressim
for dt in 3 1.5; do
  OPM_SMALL_REPORT_DT="$dt" OPM_SMALL_DECK_DIR="$out/decks-$dt" \
    cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib -- \
    --ignored --exact tests::opm_small_direct::opm_small_direct_write_decks
  mkdir -p "$out/flow-$dt"
  flow "$out/decks-$dt/spe1-10x10x3/CASE.DATA" --output-dir="$out/flow-$dt"
done
uv run --no-project --python /usr/bin/python3 python - "$out" <<'PY'
import json, sys
from pathlib import Path
import numpy as np
sys.path.insert(0, "tools/opm_flow")
from compare_small_direct import flow_fields

out = Path(sys.argv[1])
run = json.loads((out / "impes/spe1-10x10x3.impes.json").read_text())
reports = run["reports"]
assert not run["warnings"] and len(reports) == 120 and reports[-1]["t"] == 3600
for dt, stride in [("3", 10), ("1.5", 20)]:
    reference = flow_fields(out / f"flow-{dt}")[stride - 1::stride]
    assert len(reference) == len(reports)
    errors = [np.max(np.abs(report["p"] - ref["p"]))
              for report, ref in zip(reports, reference)]
    final_sg = np.max(np.abs(reports[-1]["sg"] - reference[-1]["sg"]))
    print(f"Flow {dt} d: final p {errors[-1]:.5f} bar, mean p {np.mean(errors):.5f} bar, final Sg {final_sg:.6f}")
PY
```

For the cap refinement, use disposable worktrees at `b930d904` and `9842d70c`. In
`opm_small_direct_run_ressim` in `src/lib/ressim/src/tests/opm_small_direct.rs`, add
`sim.set_stability_params(cap, 20.0, 0.2)` just after `sim.set_fim_enabled(fim)`, substituting
`0.05` and `0.01` for `cap`. Repeat the IMPES command for each run and use the same 3-day
Flow output for all four comparisons.

## 2. Grid convergence for black-oil depletion

**Case.** 1D column, 1000 m × 200 m × 20 m, φ = 0.2, k = 100 mD, initial pressure 175 bar
(undersaturated, Rs = 15 Sm³/Sm³, bubble point 150 bar), producer at the far end on a 120 bar
BHP, no gas redissolution, 20 × 5-day steps. The same physical domain is discretized at 5, 10,
20 and 40 cells; pore-volume-weighted field averages of pressure, Rs, Bo and free-gas saturation
must form a converging sequence. The PVT table is three rows: (100 bar, Rs 5, Bo **1.08**,
Bg 0.01), (150, 15, 1.12, 0.006) and an undersaturated row (200, 15, 1.119). Both solvers run at
the default step controls (IMPES: 0.05 saturation, 75 bar).

**Where.** `src/lib/ressim/src/tests/physics/depletion_grid_convergence.rs`. The OPM Flow twin
of the column is [`small-direct`](../opm/reference-decks/small-direct/README.md) `bo-1d-10`,
`bo-1d-20` and `bo-1d-40`, generated from the same fixture.

Criteria per quantity: each successive refinement difference must be at most 0.8× the previous
one (first-order upstream transport gives ~0.5–0.6 here). The two finest grids must agree to
within 1 %, or 1.5 % for Sg (the reason is in the test). The case also asserts it is genuinely
below the bubble point with liberated free gas, so a degenerate state cannot pass silently. A
guard asserts the table is thermodynamically stable (`dBo/dp < Bg·dRs/dp` below the bubble
point).

### Baselines at `5fa21a2` (both default gates; IMPES dissolved-gas limit, #44)

| nx | IMPES p / Rs / Bo / Sg | FIM p / Rs / Bo / Sg | OPM Flow p / Rs / Sg |
|---|---|---|---|
| 5 | 129.0697 / 10.81394 / 1.102907 / 0.024349 | 129.1342 / 10.82685 / 1.102959 / 0.024281 | |
| 10 | 129.7699 / 10.95397 / 1.103470 / 0.023405 | 129.8390 / 10.96780 / 1.103526 / 0.023330 | 129.8389 / 10.96777 / 0.023330 |
| 20 | 130.1497 / 11.02994 / 1.103776 / 0.022896 | 130.2210 / 11.04420 / 1.103834 / 0.022816 | |
| 40 | 130.3533 / 11.07067 / 1.103940 / 0.022623 | 130.4234 / 11.08469 / 1.103997 / 0.022545 | 130.4151 / 11.08302 / 0.022556 |

- Both solvers contract monotonically in every quantity.
- FIM matches Flow to 1e-4 bar at nx = 10 and 0.008 bar / 1.1e-5 Sg at nx = 40. IMPES sits
  0.062 bar and 0.3 % Sg from Flow at nx = 40, and its oil, gas and water balance errors are at
  roundoff (~1e-12 relative).
- **Agreement with Flow at 5-day steps is not accuracy here.** FIM and Flow share an implicit
  scheme and its time error. Flow re-run at 0.1-day reports (`validate-cross-solver.sh --refine 0.1`)
  reads 129.6121 / 130.2013 bar and Sg 0.023628 / 0.022836 at nx = 10 / 40. Against that, at nx = 40,
  FIM is +0.222 bar / −1.3 % Sg and IMPES +0.152 bar / −0.9 % Sg. Before #44, IMPES was
  +0.205 bar / −1.3 %, so the dissolved-gas limit moved IMPES away from Flow at the same step and
  closer to the time-converged answer. Details: the small-direct README's #44 section.
- Flow is re-run on regenerated `small-direct` `bo-1d-*` decks. Their undersaturated PVTO rows are
  written by ResSim's own `interpolate_oil`, so before #38 they had encoded its `c_o` extrapolation
  above the bubble point. This column's 200-bar row (Bo 1.119) does not follow `c_o`, which is why
  this case moved while SPE1 and the three-phase acceptance cases did not.
- Superseded: the IMPES columns at `1b7853e` (before #44, which cut IMPES substeps where Rs
  changes fast) read 129.1222 / 129.8236 / 130.2046 / 130.4062 bar and Sg 0.024266 / 0.023319 /
  0.022807 / 0.022537. The FIM columns and the Flow values did not change.
- Superseded: the table at `30bde0d` (conservative IMPES, #37, before #38) read FIM 129.0867 /
  129.7853 / 130.1644 / 130.3631 bar, IMPES 129.0519 / 129.7480 / 130.1254 / 130.3250 bar, and
  Flow 129.7852 / 130.3652 bar at nx = 10 / 40. It is superseded because the table itself changed.
  The solver-to-Flow agreement is the same order on both. The IMPES columns at `c225102` (2 bar
  cap, before #37) read 128.8256 / 129.5157 / 129.8887 / 130.0862 bar and Sg 0.024714 / 0.023777 /
  0.023273 / 0.023008, with a +3.6 % oil balance error at nx = 10.
- Flow values are pore-volume-weighted averages of `PRESSURE`, `RS` and `SGAS` at report
  step 20, from the same decks. The FIM/Flow cell and convergence comparison is in the
  small-direct README.

```bash
cargo test --release --manifest-path src/lib/ressim/Cargo.toml physics_depletion_ -- --nocapture --test-threads=1
```

### #11: the old IMPES/FIM/Flow gap was an unstable PVT table (resolved 2026-09-23)

Until `c225102` the 100 bar row had Bo = 1.05. That gives `dBo/dp = 1.4e-3 > Bg·dRs/dp ≈ 1.2e-3`
below the bubble point: the two-phase volume factor `Bt = Bo + (Rs_i − Rs)·Bg` **grew** with
pressure, so the total compressibility of a saturated cell was negative until Sg reached about
1–2 %. FIM and Flow solve mass equations directly, and they still agreed with each other on that
table (the superseded tables below). IMPES cannot represent that table:

- IMPES did not transport oil (fixed by #37, next subsection). `So = 1 − Sw − Sg` was whatever
  was left over, so any mismatch
  between its pressure equation and the transport closure becomes oil that was produced but
  never left the reservoir. The step report's `material_balance_error_oil_m3` measures this
  directly. It was **+144 %** of produced oil (1980 Sm³ of 3359) at nx = 40, with no dependence
  on grid or dt. FIM was at 0.004 %.
- Its storage term cannot go negative. `saturated_c_o_eff` replaced the negative saturated value
  with the scalar `c_o` (section 3), and no clamp can fix it, because a negative `c_t` leaves the
  explicit pressure equation ill-posed. Per-cell attribution closed to 0.1 Sm³. 95 % of the
  error arose in saturated cells holding little free gas, at about −17 Sm³ per bar of pressure
  drop, and it vanished by Sg ≈ 2 %.
- That is why shrinking IMPES's steps moved it *away* from Flow (the 0.84 bar / 4.4 % Sg limit
  recorded on #11).
- FIM breaks on the same table as well, just below the bubble point. At BHP 145 it took 10,853
  substeps, ended with average pressure 128 bar (below the BHP) and 300 % balance errors. With
  Bo = 1.08 the same run takes 22 substeps and conserves exactly. **Explained in #39**
  (re-measured at `884035b`: 3,729 substeps, every cell at 129.4 bar):
  - *Below the BHP.* The whole drop happens after the producer shuts in, with zero oil-balance
    change (step 1: 151 → 129 bar, no production). The unstable table makes the fluid volume
    non-monotone in pressure, so the closed column has a second pressure for the same masses and
    relaxes to it.
  - *The balance "errors".* All of them arise in the first 5-day step (3,708 substeps through the
    132–150 bar window, where the storage term's pressure slope changes sign). Each substep is
    inside FIM's material-balance tolerance (about 5e-8 of oil in place against a 1e-5 bound), and
    together they reach 2e-4 of oil in place. That is large only next to the small production.

  The input is ill-posed, so this is acceptable for it. The remedy is detection:
  `PvtTable::thermodynamically_unstable_ranges` in the engine, and a `pvt-thermodynamically-unstable`
  pre-run warning (`validateInputs.ts`) that names the range. No shipped scenario or variant
  triggers it. The one system fixture that depleted through such a table
  (`make_below_bubble_point_flash_sim`) moved to Bo = 1.08. Four unit fixtures keep it on
  purpose, and each is commented.

### #37: conservative three-phase IMPES (2026-09-23, `30bde0d`)

With a stable table, the residual-oil IMPES still lost oil to time discretization. A substep that
crossed the bubble point took its storage term from the undersaturated state and booked the
liberation as oil. At `c225102`, sweeping IMPES's pressure cap on nx = 10/40 gave this:

| cap (bar) | 75 | 20 | 10 | 5 | 2 | 1 (sat 0.01) |
|---|---|---|---|---|---|---|
| oil MB error before #37, nx=10 / 40 | +36 / +39 % | +20 / +18 % | +8.5 / +12 % | +7.7 / +8.8 % | +3.6 / +3.8 % | +2.3 / +2.5 % |
| p nx=40 before #37 (FIM 130.36) | 129.01 | 129.73 | 129.78 | 129.89 | 130.09 | 130.12 |
| p nx=40 after #37 | 130.33 | 130.31 | | | 130.29 | |

Three-phase IMPES now transports all four black-oil masses (water, stock-tank oil, free gas,
dissolved gas) as surface volumes. It recovers the cell state by flashing them at the new
pressure on `Vp(p)`, using FIM's rock law (`impes/closure.rs`). After the linear pressure solve, a
Newton loop drives `V(p, N(p)) = Vp(p)`. Its matrix is the assembled pressure operator with the
storage diagonal replaced by the closure's own slope, and its right-hand side is the volume
residual over dt. It converges when every cell's residual is worth less than 1e-4 bar. The linear
solve's `c_t` (section 3) only supplies the first guess, so a poor storage estimate costs
iterations rather than mass. After #37:

- Oil, gas and water balance errors are at roundoff at every cap (1e-12 relative), with
  `|ΣS − 1| ≤ 2e-8`. The regression bounds the oil error at 1e-8 relative, the pressure gap to
  FIM at 0.1 bar and the Sg gap at 0.5 %.
- Rock and water compressibility close too. With `c_r = 1e-4`, `c_w = 4.5e-5` on nx = 10, the
  old IMPES reported 3183 Sm³ of oil error against 9536 Sm³ produced. The error is now at
  roundoff (`physics_depletion_impes_closes_balances_with_rock_and_water_compressibility`, in
  the `impes` bucket).
- Well withdrawals use the conversions the step report applies, so reported production is the
  mass removed. In three-phase mode the IMPES report balances water in surface volume, like FIM.
- A volume-only tolerance was tried first and rejected. On the single-cell liberation contract,
  where the 80 bar BHP sits below the table's first row and oil and gas are clamped
  incompressible, storage is only `c_w·Sw` ≈ 3e-7 /bar. A 1e-6·Vp volume leftover is then 3 bar
  of pressure, which the next substep drove below the BHP.
- Two-phase IMPES is unchanged: it still moves water by volume and keeps oil as `1 − Sw`. The
  Buckley–Leverett benchmarks and the native/wasm binding matrix are identical.

Smaller IMPES effects, measured and real but not the cause of #11:

- `PvtTable::interpolate_oil` is discontinuous above the highest bubble point. Rs equal to the
  saturated value takes the `c_o` extrapolation, while an Rs just below it takes the
  undersaturated branch rows, a relative jump of up to 2e-4 in Bo ([#38](https://github.com/sergeyfarin/ressim/issues/38)).
- IMPES counted water and rock expansion in its pressure `c_t` but transported water by volume
  on a fixed pore volume. Fixed in three-phase mode by #37.
- The true-IMPES flux weighting (`Bo_i − Bg_i(Rs_i − Rs_up)` over `Bo_up`, and `Bg_i/Bg_up`) was
  tested and ruled out: it changes pressure by 5e-4 bar.

The probe behind these numbers is a diagnostic patch. It was not merged, and its commands and
the per-cell attribution are on the issue.

### Superseded baselines (unstable Bo = 1.05 table, before `c225102`)

Kept for the #11 record. These numbers are not comparable with the table above.

| nx | IMPES (75 bar cap) p / Rs / Bo / Sg | FIM after FIM-BUBBLE-001 p / Rs / Bo / Sg | OPM Flow p / Rs / Sg |
|---|---|---|---|
| 5 | 122.5011 / 9.50022 / 1.080389 / 0.033903 | 122.0752 / 9.41504 / 1.079797 / 0.034681 | |
| 10 | 122.7612 / 9.55224 / 1.080751 / 0.033496 | 122.2670 / 9.45340 / 1.080063 / 0.034384 | 122.2669 / 9.45338 / 0.034385 |
| 20 | 122.8931 / 9.57862 / 1.080934 / 0.033293 | 122.3742 / 9.47484 / 1.080212 / 0.034214 | |
| 40 | 122.9711 / 9.59422 / 1.081042 / 0.033171 | 122.4318 / 9.48635 / 1.080292 / 0.034124 | 122.4301 / 9.48602 / 0.034127 |

Before FIM-BUBBLE-001 the FIM replay took ~20,000 substeps to cross the bubble point and its Sg
was non-monotone (0.029940 / 0.030042 / 0.030277 / 0.030044). That is why the FIM test used to be
`#[ignore]`d with a 5 % Sg spread bound instead of a contraction check. Both were removed in
`c225102`.

## 3. Black-oil solver safeguards (read this before interpreting results)

These are deliberate, documented deviations from a textbook black-oil formulation. They keep the
pressure solve well-posed; they also mean a few reported quantities are approximations.

**Effective oil compressibility below the bubble point.** In three-phase mode the IMPES pressure
accumulation term uses `get_c_o_effective(p, Rs_cell)` (`src/lib/ressim/src/pvt.rs`,
`src/lib/ressim/src/impes/pressure.rs`) rather than a raw `-1/Bo · dBo/dp`. Since #37 this only
seeds the first linear pressure solve. The volume-balance iteration that follows takes its
storage from the mass closure itself, so none of the approximations below reach the conserved
masses (section 2):

- Saturated cells use `c_eff = -(dBo/dp)/Bo + (Bg/Bo)·dRs/dp`, i.e. rock-fluid storage plus the
  dissolved-gas contribution, evaluated by central difference on the PVT table.
- If that combination is non-finite or non-positive — which a saturated `Bo(p)` slope alone can
  produce, since Bo *increases* with pressure below the bubble point — the code falls back to
  the scenario's positive scalar `c_o`. A negative accumulation coefficient would make the
  pressure matrix indefinite and destabilize the IMPES solve.
  **A non-positive `c_eff` means the table is thermodynamically unstable** (`Bt` grows with
  pressure). A physical table never takes this fallback, and when an unstable table does, IMPES
  misstates storage and books the error as oil (#11, section 2).
- Undersaturated cells use the scalar `c_o` directly, blended quadratically into the saturated
  value over the last 5 bar above the cell's bubble point so the coefficient does not jump at
  the phase boundary.
- In two-phase mode `get_c_o` always returns the scalar `c_o`: reading `dBo/dp` off the
  saturated curve there would conflate oil compressibility with changing Rs along the
  bubble-point locus and overestimate the undersaturated value.

Practical consequence: near and below the bubble point, oil storage is a stabilized
approximation. It is accurate where the PVT table is well-behaved and conservative where it is
not; it is not a substitute for a fully implicit compositional treatment.

**The scalar undersaturated `c_o` default is asserted in two places.** The Rust core defaults to
`c_o = 1e-5 /bar` (`src/lib/ressim/src/lib.rs`); the frontend asserts the same number as
`DEFAULT_UNDERSATURATED_OIL_COMPRESSIBILITY_PER_BAR` in `src/lib/physics/pvt.ts`, which
`src/lib/analytical/materialBalance.ts` imports rather than redeclaring. A cross-language
regression guard (`materialBalance.test.ts`) asserts that the two stay equal, so an analytical
overlay cannot silently disagree with the engine if one default moves. Scenarios that set
their own value (SPE1 uses 2.06e-4 /bar) override it on both sides.

**Material-balance diagnostics compare surface component inventories.** Both IMPES modes
transport water and stock-tank oil explicitly and recover saturation from their volumes at the
new pressure; three-phase also transports free and dissolved gas. FIM solves component equations.
The water diagnostic uses surface injection minus production and actual surface inventory change.
Independent cell inventories and accepted-substep cumulatives gate the IMPES paths (§4b), so the
diagnostic cannot validate its own accounting convention. SPE1 grades oil and gas drift separately
against their own inventories; see `THREE_PHASE_VALIDATION.md` section 4.

**Gas redissolution is off in SPE1.** `gasRedissolutionEnabled: false` matches the reference
deck's behavior for this case: liberated free gas does not re-enter solution when pressure
recovers. Scenarios that need redissolution must opt in.

**SCAL is tabular where the deck is tabular.** SPE1 supplies exact SWOF/SGOF tables; the Corey
endpoints in the scenario remain only as fallback metadata for the two-phase path. Scenarios
without tables use the Corey model, which is an approximation of, not a substitute for, deck
tables.

## 4. Known gaps

- Three-phase status is no longer `experimental` (2026-07-25): exit criteria, the gas-drive OPM
  Flow comparative solution, and the breakthrough / Sg-evolution acceptance tests are recorded in
  `docs/THREE_PHASE_VALIDATION.md`.
- No SPE-style black-oil case beyond SPE1 (SPE9, volatile-oil style cases) is covered.
- Current measured values for every criterion in this document are collected in
  [`BENCHMARKS.md`](BENCHMARKS.md).
- Two-phase IMPES conservation is repaired by [#63](https://github.com/sergeyfarin/ressim/issues/63); measured impact and remaining discretization limits are in §4b.
- Saturated PVT tables with `dBo/dp > Bg·dRs/dp` are accepted, with a pre-run warning naming the
  unstable range since #39. They break IMPES and fragment FIM through that range (section 2).
- Tables built from the black-oil correlations (custom black-oil mode) cross that condition
  just below a high bubble point when Bo comes from Standing (#61). Standing's Bo(Rs) steepens
  with Rs as F^0.2 while the z-factor Bg falls as about 1/p. Most flagged fluids are past
  Standing's fitted range: in an ad hoc sweep of 1,920 fluids (API 15–50, γg 0.6–1.0, 40–150 °C,
  Pb 50–400 bar, the store's p_max = max(1.5·Pb, 500)), 240 of the 279 flagged fluids had
  Rs_b > 1,425 scf/STB. The flagged share was 0 % up to Pb = 150 bar, then 2 / 8 / 20 / 35 / 50 %
  at 200 / 250 / 300 / 350 / 400 bar. The custom fluid can now use the Vasquez–Beggs Bo, which is
  linear in Rs. It flagged none of the 1,920, but moves Bo_b by −30 % to +9 % against Standing, and
  it was fitted only to Rs ≤ ~2,200 scf/STB. Standing stays the default, so no shipped table
  changes. The flagged corner is pinned in `pvt.test.ts`, and fitted ranges are listed in
  `src/lib/physics/README.md`. The sweep was run on the working tree over `b8659087` and is not a
  baseline.
- SPE1 scenario wiring is covered (#12). Reference-panel placement is pinned in
  `referenceComparisonModel.test.ts`. The layer thicknesses (20/30/50 ft) and each well's
  completion layer, physical-well id, surface-rate target and BHP limit are checked in
  `src/lib/workers/configureSimulator.test.ts`, through the worker's own setup function rather
  than a test replica of it.

## 4a. Depletion probe contracts — classified and gated (#58)

Historical failure replay, before the #58 contract repair, on 2026-10-05 at clean committed
`d4bbdd72cd50be279e2d4bfb87c3bb0dd893b84a`:

```bash
cargo test --offline --release --manifest-path src/lib/ressim/Cargo.toml --lib -- --include-ignored --exact tests::physics::depletion_liberation::physics_depletion_liberation_timestep_refinement_keeps_transition_accounting_stable tests::physics::depletion_oil::physics_depletion_oil_dep_pss_late_time_matches_dietz_reference_smoke --nocapture
```

Result: **0 passed, 2 failed, 866 filtered out**. The liberation probe reports
`coarse=89.239559, fine=80.020419, rel_diff=0.1152`; the late-time Dietz probe reports
`max_rel_diff=2.0087`. Both are ignored diagnostics outside normal solver gates. This refreshes
the older `2ccf4d1` reproduction in [#58](https://github.com/sergeyfarin/ressim/issues/58);
the Dietz value changed slightly, and classification was still open at that historical replay.

The historical command above targets the retired probes and requires that revision; it is
not a current gate. Their old assertions did not establish a shipped-scenario physics defect.

**Classification.** The liberation probe demanded 3% pressure agreement between 1-day and
half-day steps through a rapid phase transition, without first establishing a resolved pair.
Successive refinement contracts strongly while each run closes its component accounting.
The replacement measures contraction and retains the original pressure/Sg endpoint bands on
the 0.25/0.125-day pair. Water/oil/gas balances use the existing transition contract's
1e-6 / 5e-3 / 1e-3 relative bands against initial inventory, rather than merely comparing two
potentially compensating balance errors.

The Dietz probe used a fixed-BHP distributed-reservoir run, a lumped exponential tank history,
surface rather than reservoir rate, and `exp(2*EulerGamma)` instead of Dietz's
`exp(EulerGamma)`. Its interpolated corner shape-factor helper also had no admitted source.
These are obsolete reference assumptions: the shipped `dep_pss` now teaches constant-rate
pseudo-steady productivity, not that exponential-history contract. The replacement fixes the
oracle to a centred-square constant-rate run, computes `J = q_reservoir / (p_average - p_flowing)`
after the transient and before BHP limitation, and inverts the Dietz relation for C_A.
The source/assumptions are those documented by `depletionAnalytical.ts::dietzProductivityIndex`
and the shipped `dep_pss.test.ts` (Dake's semi-steady inflow equation, tabulated C_A = 30.8828).

**Tolerance justification.** No benchmark band is widened. The invalid 200% oil-rate and 12%
pressure bands are retired with the tank-history oracle. The new independent
shape-factor contract uses the same 3% band as the shipped scenario's geometry tests. The
liberation 3% endpoint bands remain, now accompanied by refinement contraction and independent
phase balances.

**Committed replay.** Clean `e798685f25d2c88a9277150c31496c8fcf4a9a5b`, 2026-10-05:

```bash
cargo test --offline --release --manifest-path src/lib/ressim/Cargo.toml --lib -- --exact tests::physics::depletion_liberation::physics_depletion_liberation_timestep_refinement_converges_and_conserves_components tests::physics::depletion_oil::physics_depletion_oil_dep_pss_constant_rate_recovers_dietz_shape_factor --nocapture
```

Both tests pass and are no longer ignored. The liberation endpoints at 5 days are:

| Report step (days) | Pressure (bar) | Sg |
|---|---|---|
| 1 | 89.239558664083 | 0.075125408945 |
| 0.5 | 80.020418960224 | 0.075511510289 |
| 0.25 | 80.000000536314 | 0.075716996135 |
| 0.125 | 80.000000000000 | 0.075799294564 |

The adjacent pressure gaps shrink from about 9.22 bar to 0.0204 bar to 5.36e-7 bar; Sg gaps
also contract. Maximum oil/gas relative accounting errors are 3.011e-8 / 2.458e-6. The
constant-rate Dietz control has six admitted PSS samples over days 5–6, with maximum C_A
relative error 0.005841 (0.5841%), within its existing scenario band.

Both contracts are included automatically by `validate-solver-coverage.sh shared`'s
`tests::physics::` filter, hence by `all` and PR CI. A focused debug replay ran the pair in
about 8 seconds before admission, so they are bounded everyday gates rather than unignored
long-horizon acceptance runs.

Repair validation passed: `validate-solver-coverage.sh all` (47 gates), the Buckley–Leverett
filter (4 tests), and `pnpm run validate:product` (999 tests passed, 15 existing skips, plus
typecheck/lint/cycle checks, IMPES coverage and build). Benchmark signals and generated-page
consistency also passed. The clean release replay above records the committed numerical evidence.

**Verdict and limits.** Probe/reference-contract repair; no production solver, timestep,
physics or frontend behavior changes. This proves the stated self-convergence, conservation
and constant-rate productivity contracts, not full Flow trajectory parity or a general error
bound for coarse steps. #63's separate two-phase IMPES conservation repair is recorded in §4b.


## 4b. Compressible two-phase IMPES conservation (#63)

The defect was reproduced on clean committed `81dbf8a` (2026-10-05), using
`cargo test --offline --release --manifest-path src/lib/ressim/Cargo.toml physics_depletion_two_phase_inventory_audit -- --ignored --nocapture`.
The independent oracle sums `Vp(p)·Sw/Bw(p)` and `Vp(p)·So/Bo(p)` over cells and integrates
production over every accepted substep. It does not read the engine's MB diagnostic.

At a 0.125 d report interval in the 5 d single-cell depletion probe, with
`co=1e-5 /bar`, `cr=1e-6 /bar`, `cw=3e-6 /bar`, IMPES reported 505.399558 Sm³ oil
but removed only 422.137502 Sm³ from inventory: 16.47% of production was unaccounted for.
Water drift was −0.078645% of initial water. With `cr=1e-4 /bar`, `cw=4.5e-5 /bar`,
the corresponding oil imbalance was 44.13% of production and water drift −0.790703%.
Refining the report interval from 0.5 to 0.125 d did not remove these errors. FIM closed the
same inventories near roundoff. These are closure errors, not evidence against FIM convergence
or the #58 test contracts.

Clean baseline native captures on the shipped waterflood twins used
`OPM_SMALL_OUT=/tmp/ressim-63-inventory-before OPM_SMALL_SOLVER=impes cargo test --offline --release --manifest-path src/lib/ressim/Cargo.toml opm_small_direct_run_ressim -- --ignored --nocapture`.
Across the seven shipped waterflood twins (1D, areal, vertical, crossflow, combined, capillary,
gravity stability), absolute oil imbalance ranged from 0.0118% to 0.2283% of production;
water drift ranged from 0.1270% to 2.6523% of initial inventory. Those inventory errors could
coexist with an acceptable trajectory against Flow.

The repair transports surface oil and water explicitly and applies the component volume
constraint against pressure-dependent pore volume and FVF. Saturation is recovered from those
volumes instead of declaring oil to be the residual. Two-phase table inventories use the
standalone `Bo(p)` branch, not a black-oil dissolved-gas branch. Well withdrawals match the
accepted-substep reporting conversion. Both IMPES water diagnostics now use surface units.

Nonignored regressions in `tests/physics/depletion_oil.rs` cover rock-only, water-only, combined
and stress compressibility, two starting saturations, two report intervals, a closed two-cell
redistribution and tabular oil FVF. The numerical teaching-case harness integrates all accepted
substeps and independently checks IMPES oil inventory even with its limiter relaxed. Its grid
ladder retains the original convergence and accuracy limits; an additional 800-cell validation
point establishes the endpoint after the closure changes the leading error coefficient.
Native/browser parity retains the 1e-9 tolerance. Its displacement-front guard now excludes
background compression smaller than one saturation percentage point.

### Deliberate trajectory and benchmark record replacement

The pre-repair scorecard (`90bde50`, 2026-09-26) is replaced deliberately, with **BANDS unchanged**.
Three cumulative metrics exceed that old ratchet after the conservative repair: adverse 1D
water injection, vertical-sweep oil and crossflow-sweep oil. We infer partial cancellation
between closure and discretization error from the smaller old coarse differences and their post-repair reduction under refinement. That inference does not
justify retaining the nonconservative answer.
The matched-deck referee command was
`CROSS_SOLVER_OUT=/tmp/ressim-63-referee bash scripts/validate-cross-solver.sh --refine 0.1 --case ow-1d-50-adverse --case sweep-vertical --case sweep-crossflow`.
The refined comparisons reduce those cumulative differences and close independent inventories;
the generated tables below record the referee, rather than claiming coarse-step agreement alone
establishes accuracy. The full native matrix gates every IMPES inventory at 1e-8 of the stated
scale and retains the existing Flow trajectory and sparse/dense agreement contracts.

At the #63 repair, the combined layered case required thousands of conservative IMPES transport
substeps and exceeded the browser test's existing 300 s timeout. It ships with FIM, whose matched Flow
trajectory is already covered; its browser twin passes the unchanged bands and timeout.
The mandatory native matrix continues to run IMPES on the same deck. [#71](https://github.com/sergeyfarin/ressim/issues/71)
profiles and reduces the component-volume correction cost while retaining the same work and
trajectory contracts. [Controlled replay evidence](IMPES_VOLUME_CLOSURE_PROFILE.md) records the
baseline, eliminated LU fallback, and validation. The FIM product default remains unchanged.


The Buckley–Leverett records from `ca747c1` are also deliberately replaced. The Case B
report-interval spread grows past the old record's ratchet after the component closure changes
its time discretization error, while remaining inside the unchanged accuracy criterion. All five
Buckley–Leverett acceptance tests pass. The full benchmark producer suite reproduced every other
section; only this recorded ratchet required replacement. Values and original bands are generated
in [`BENCHMARKS.md`](BENCHMARKS.md), not copied into this document. The changed Buckley and
cross-solver sections were regenerated from clean `8ddab61` with
`BENCH_OUT=/tmp/ressim-63-bench-update bash scripts/benchmarks.sh update --only buckley --only cross_solver`.
The completed full run (`BENCH_OUT=/tmp/ressim-63-bench-final bash scripts/benchmarks.sh check`)
is checked again against those replacement records with
`uv run --no-project --python /usr/bin/python3 python tools/benchmarks/benchmarks.py check --run /tmp/ressim-63-bench-final`.
This rechecks all nine captured sections, including Flow, 20 JutulDarcy runs, native/browser
parity, FIM WASM controls and the reproduced compositional fixtures; no engine changes intervene.

### Committed repair measurements

The identical depletion audit command above was reproduced on clean `c6f3c0e`.
At the default compressibilities and 0.125 d interval, oil production was 505.154239573426 Sm³
and inventory removal 505.154239573574 Sm³; oil drift / initial oil was −5.89e-16 and water
drift / initial water −1.24e-15. The high-compressibility probe closed at the same scale.

All 57 native captures (19 decks × three solver paths) were reproduced on that commit with
`CROSS_SOLVER_OUT=/tmp/ressim-63-after bash scripts/validate-cross-solver.sh --update --markdown`.
The wrapper was interrupted during Flow execution by a tool-session reset; the completed clean
native captures were compared using the previously completed, hash-matched Flow cache:
`uv run --no-project --python /usr/bin/python3 python tools/opm_flow/compare_small_direct.py --ressim-dir /tmp/ressim-63-after/ressim --flow-dir /tmp/ressim-63-before/flow --json /tmp/ressim-63-after/report.json --inventory-check --markdown --scorecard opm/reference-decks/small-direct/scorecard.json --write-scorecard`.
No solver warnings were raised. Generated independent inventory errors:

| Case | IMPES water / initial | IMPES oil / produced | IMPES gas / scale |
|---|---|---|---|
| bo-1d-10 | 5.184e-14 | 4.983e-12 | 1.390e-14 |
| bo-1d-40 | 1.273e-15 | 8.228e-12 | 3.707e-14 |
| dep-pvt-al-marhoun | 1.930e-14 | 0.000e+00 | 1.774e-14 |
| dep-pvt-correlation | 3.032e-14 | 0.000e+00 | 7.837e-14 |
| dep-pvt-lab-report | 4.358e-14 | 0.000e+00 | 7.250e-13 |
| dep-pvt-petrosky-farshad | 2.499e-14 | 0.000e+00 | 3.789e-13 |
| gas-drive-20 | 1.855e-13 | 1.595e-12 | 9.758e-13 |
| go-1d-50 | 1.633e-13 | 1.696e-12 | 8.160e-13 |
| ow-1d-50-adverse | 1.856e-11 | 7.905e-11 | 0.000e+00 |
| ow-1d-96 | 1.611e-10 | 2.445e-11 | 0.000e+00 |
| ow-2d-12x12 | 3.218e-11 | 8.725e-12 | 0.000e+00 |
| spe1-10x10x3 | 2.879e-14 | 4.743e-13 | 6.497e-13 |
| spe1-case2-10x10x3 | 3.178e-15 | 2.984e-13 | 9.291e-13 |
| sweep-areal | 4.583e-12 | 5.416e-13 | 0.000e+00 |
| sweep-combined | 5.280e-14 | 1.248e-13 | 0.000e+00 |
| sweep-crossflow | 7.482e-12 | 6.559e-13 | 0.000e+00 |
| sweep-vertical | 3.773e-11 | 7.696e-12 | 0.000e+00 |
| wf-capillary | 2.896e-11 | 5.740e-12 | 0.000e+00 |
| wf-gravity-stability | 8.405e-12 | 1.952e-12 | 0.000e+00 |


### Committed timestep-refined referee

Reproduced on clean `0284bde` with
`CROSS_SOLVER_OUT=/tmp/ressim-63-referee bash scripts/validate-cross-solver.sh --refine 0.1 --case ow-1d-50-adverse --case sweep-vertical --case sweep-crossflow --markdown`.
All nine runs completed without warnings and passed the independent IMPES inventory gate.
The cumulative differences shrink relative to the coarse comparisons; the cellwise differences
in the table remain part of the measured envelope. These results support the deliberate coarse
scorecard replacement, without claiming exact field agreement or extrapolating to other cases.
Generated output:

| Case | Simulator | Substeps | Newton | Retries / cuts | Wall ms | max \|Δp\| bar | max \|ΔSw\| | max \|ΔSg\| | Cumulatives vs Flow |
|---|---|---|---|---|---|---|---|---|---|
| ow-1d-50-adverse | Flow | 31 | 64 | 0 |  | | | | |
| | ResSim FIM sparse | 30 | 92 | 0 | 42 | 1.16 | 0.0012 | 0 | FOPT 0.00%, FWIT 0.00% |
| | ResSim FIM dense | 30 | 92 | 0 | 55 | 1.16 | 0.0012 | 0 | FOPT 0.00%, FWIT 0.00% |
| | ResSim IMPES | 41 | — | — | 16 | 5.85 | 0.018 | 0 | FOPT 0.11%, FWIT 0.12% |
| sweep-vertical | Flow | 1501 | 3004 | 0 |  | | | | |
| | ResSim FIM sparse | 1500 | 4502 | 0 | 48858 | 1.19 | 0.0016 | 0 | FOPT 0.00%, FWPT 0.00%, FWIT 0.00% |
| | ResSim FIM dense | 1500 | 4502 | 0 | 38231 | 1.19 | 0.0016 | 0 | FOPT 0.00%, FWPT 0.00%, FWIT 0.00% |
| | ResSim IMPES | 2298 | — | — | 3765 | 13.4 | 0.036 | 0 | FOPT 0.09%, FWPT 0.49%, FWIT 0.32% |
| sweep-crossflow | Flow | 3101 | 6204 | 0 |  | | | | |
| | ResSim FIM sparse | 3100 | 9303 | 0 | 82910 | 1.21 | 0.0011 | 0 | FOPT 0.00%, FWPT 0.01%, FWIT 0.00% |
| | ResSim FIM dense | 3100 | 9303 | 0 | 78450 | 1.21 | 0.0011 | 0 | FOPT 0.00%, FWPT 0.01%, FWIT 0.00% |
| | ResSim IMPES | 3118 | — | — | 5423 | 13.5 | 0.025 | 0 | FOPT 0.05%, FWPT 0.27%, FWIT 0.15% |

| Case | Pair | max \|Δp\| bar | max \|ΔSw\| | max \|ΔSg\| |
|---|---|---|---|---|
| ow-1d-50-adverse | sparse vs dense | 1e-10 | 0 | 0 |
| ow-1d-50-adverse | sparse vs impes | 5.8 | 0.018 | 0 |
| sweep-vertical | sparse vs dense | 0 | 0 | 0 |
| sweep-vertical | sparse vs impes | 13 | 0.036 | 0 |
| sweep-crossflow | sparse vs dense | 0 | 0 | 0 |
| sweep-crossflow | sparse vs impes | 13 | 0.025 | 0 |

| Case | IMPES water / initial | IMPES oil / produced | IMPES gas / scale |
|---|---|---|---|
| ow-1d-50-adverse | 4.429e-11 | 2.055e-10 | 0.000e+00 |
| sweep-vertical | 7.291e-12 | 2.018e-12 | 0.000e+00 |
| sweep-crossflow | 2.811e-11 | 3.153e-12 | 0.000e+00 |

### Grid-refined referee

`bash scripts/validate-cross-solver.sh --grid-refine` runs the same physical problem at 10, 20 and
40 cells through FIM sparse and IMPES and computes the successive difference, contraction ratio,
observed order and Richardson extrapolation for pressure, free-gas saturation, dissolved gas and
cumulative oil. It needs no Flow or OPM bindings: this is self-convergence, not an accuracy claim.

The ladder is the uniform `bo-1d` column, so the arithmetic field mean is the pore-volume mean. The
gate fails when a finer difference exceeds 0.8 of the preceding one, matching
`physics_depletion_grid_convergence_*`; it rejects a truncated schedule or a non-constant level
ratio before judging, and an exactly converged finest pair passes with zero contraction.
Measured on 2026-10-31 at `c37c7f2b`: both solvers contract by ~0.53 per halving with observed
order 0.91–0.92 on all four observables. The new `bo-1d-20` deck and scorecard row are the middle
rung of that ladder, not a separate physical scenario.

## 5. FIM repair F6 applicability table (2026-09-15)

Evidence base for the **FIM-REPAIR-READY** decision in
[`FIM_REPAIR_EXECUTION_PLAN_2026-09-14.md`](FIM_REPAIR_EXECUTION_PLAN_2026-09-14.md). Every row
was reproduced on commit `5ebdc78` with a clean tree; the replay command is next to each result.
"Blocker" means the failure affects a path F7's extraction reuses and must be resolved before it;
"independent" means real but outside that foundation.

| Case | Issue | Reproduced at `5ebdc78`? | Measured result | Reused FIM path | External oracle | Verdict |
|---|---|---|---|---|---|---|
| Closed depletion | — | yes | water/oil inventory drift `+8.9e-10` / `-1.2e-9` relative over 8 steps | accumulation, accepted-source integration | self-consistency (no sources) | **pass** |
| Gas reporting / `dep_gas_pz` | [#25](https://github.com/sergeyfarin/ressim/issues/25) | **no** | closure `+0.0109` (issue claimed `+0.0885`); recovery `0.9280` vs documented `0.928` | `record_fim_step_report` gas conversion | scenario's own volumetric GIIP | **not reproduced — close.** Superseded 2026-09-25 (#57): #25 was real. The harness billed each step at its last substep's rate, which hid it; integrating every substep, the closure was `+0.0885` exactly as claimed, with recovery above 1. The cause was the engine taking this dry gas as ideal above the table's 20 bar bubble point. With the table's own gas rows the closure is `+0.00015` and cumulative gas matches Flow's |
| Black-oil depletion FIM vs IMPES | [#11](https://github.com/sergeyfarin/ressim/issues/11) | yes | `Sg(nx=40)` FIM `0.030179` vs IMPES `0.033171` → **9.0 %** | shared PVT/flash, FIM timestep ladder | neither backend is truth; both self-consistent under refinement | **independent** |
| Multi-completion gravity | [#10](https://github.com/sergeyfarin/ressim/issues/10) | **no** (reconstruction) | no warning on either solver; IMPES/FIM agree to 1 % on pressure, 5e-3 on peak `Sw` | shared well geometry, Peaceman PI, `refresh_well_head_offsets` | no independent geometry oracle | **not reproduced; cause/applicability inconclusive.** Superseded 2026-09-24: the exact replay reproduced it; four IMPES multi-completion defects, fixed ([#10](https://github.com/sergeyfarin/ressim/issues/10), `docs/CASE_LIBRARY_ROADMAP.md`) |
| SPE1 / gas injection & appearance | [#12](https://github.com/sergeyfarin/ressim/issues/12) | n/a | `spe1_full_horizon_matches_published_reference` and `spe1_areal_refinement_reference_error_replay` both pass (release) | FIM Newton/assembly | published SPE1 reference | **scenario/frontend scope — independent** |
| Waterflood report-step sensitivity + Flow oil bias | [#21](https://github.com/sergeyfarin/ressim/issues/21) | yes (2026-09-23, below) | the 8–10% gap does **not** reproduce: matched-step FOPT within 0.05–0.36% on all three controls, **0.002%** once the decks' SWOF and Bo reference match ResSim | temporal discretization + two deck-mapping differences | source-pinned Flow on the tracked decks | **resolved — no solver defect** |

### Reproduction commands

```bash
# closed depletion, multi-completion gravity, lifecycle contracts
cargo test --manifest-path src/lib/ressim/Cargo.toml fim_repair_ -- --nocapture
# gas reporting (#25) — the scenario's own harness, including its inventory-closure check
npx vitest run src/lib/catalog/scenarios/dep_gas_pz.test.ts
# FIM vs IMPES depletion (#11)
cargo test --release --manifest-path src/lib/ressim/Cargo.toml physics_depletion_grid_convergence_fim -- --ignored --nocapture
cargo test --manifest-path src/lib/ressim/Cargo.toml physics_depletion_grid_convergence_impes -- --nocapture
```

The #11 replay above is historical. Since `c225102` the FIM test is no longer `#[ignore]`d, and it
runs on the stable table from section 2.

### Section 2 FIM baseline re-confirmed at `5ebdc78` (superseded)

Historical: this confirmed the section 2 table **as it stood on 2026-09-15**, which used the
unstable Bo = 1.05 PVT table. Section 2 has since moved to a stable table (#11, #38), so these
numbers are not comparable with its current baseline. At the time, the section 2 FIM table still reproduced; differences are at the 1e-3..1e-4 level, inside the
substep-ladder spread that section already records as an artefact rather than a trend.

| nx | pressure [bar] | Rs [Sm³/Sm³] | Bo [m³/Sm³] | Sg |
|---|---|---|---|---|
| 5 | 121.7150 | 9.34301 | 1.079297 | 0.029994 |
| 10 | 121.9720 | 9.39439 | 1.079653 | 0.030056 |
| 20 | 122.1341 | 9.42682 | 1.079879 | 0.030314 |
| 40 | 122.2055 | 9.44110 | 1.079978 | 0.030179 |

This supersedes nothing: it confirms the existing section 2 FIM baseline rather than replacing it.

### Verdict

**Scoped FIM regression repair is ready.** No reproduced failure blocks the layout extraction F7
actually delivered. #11 is real and reproduces at 9 %; preserving behavior preserves this
unexplained accuracy limitation rather than validating it. #10 did not reproduce in the
reconstruction, but its cause and applicability remain inconclusive. #25 did not reproduce.
#12 is scenario/frontend scope. #21 was executed on 2026-09-23 and resolved (section below).

### What this record does **not** establish

- #10 was tested through a **reconstruction** of the `wf_gravity` geometry, not a replay of its
  shipped deck. A negative result here does not prove the shipped scenario is clean. Agreement
  between two solvers that reuse the same geometry cannot exclude an error in that shared code. *(The
  exact replay, run 2026-09-24, did reproduce it. The cause was IMPES-only, not shared geometry.)*
- #21 was not attempted by F6; it was executed separately on 2026-09-23 (section below).
- #11's 9 % gap is measured, not explained. Nothing here identifies a mechanism. *(Explained
  2026-09-23: an unstable PVT table in the test fixture. See section 2.)*

## #21 — waterflood report-step sensitivity and the Flow oil bias (2026-09-23)

Master `654618f`, flow 2026.04. Both halves reproduced; neither is a solver defect.

**Oil bias.** The historical "8–10%" compared ResSim's end-of-step rate × report step against
Flow's cumulative `FOPT`. Integrating ResSim's rate history instead, on the three tracked
quarter-day controls (`opm/reference-decks/water-pressure-*`), gives this:

| Cumulative oil at t = 0.25 d | Flow | ResSim | ResSim vs Flow |
|---|---|---|---|
| 23×23×1, 1 × 0.25 | 336.24 (1 substep) | 344.08 (3) | +2.33% |
| 23×23×1, 25 × 0.01 | 356.46 | 356.20 | −0.07% |
| 22×22×1, 1 × 0.25 | 340.14 (1) | 348.31 (4) | +2.40% |
| 22×22×1, 25 × 0.01 | 361.01 | 360.71 | −0.08% |
| 20×20×3, 1 × 0.25 | 762.52 (1) | 760.61 (1) | −0.25% |
| 20×20×3, 25 × 0.01 | 806.14 | 803.43 | −0.34% |

At 2 days with matched 0.05-day steps the differences are −0.28%, −0.28% and −0.17%.

- **The single-step gap is temporal.** ResSim substeps through the injection transient and Flow
  does not, so ResSim is the closer of the two to the converged value there: −3.4% against
  Flow's −5.6% on 23×23×1. This confirms and refines WATER-028.
- **The matched-step remainder is deck mapping**, in two parts.
  - The decks carry a 9-knot SWOF while the preset uses analytic Corey. With
    `--corey-table-points 9`, injection agrees to ≤ 0.004%.
  - The decks' `PVCDO 300 1.0 1e-5` sets Bo = 1 **at 300 bar**, while ResSim's no-table oil FVF is
    `b_o·exp(−c_o·p)`, i.e. Bo = 1 **at 0 bar**, which is 0.30% more surface oil at 300 bar.
    Setting the deck's reference Bo to `exp(−0.003)` makes the 23×23×1, 5 × 0.05 rung agree to
    **+0.002%** (348.791 against 348.783). **Fixed engine-side by #36** (next section): with
    the unmodified decks, every matched rung now agrees to ≤ 0.005%.

**Report-step sensitivity** (`wf_bl1d` geometry, `small-direct/ow-1d-96`, 30 days):

| report dt | Flow FOPT | ResSim vs Flow FOPT | Flow / ResSim substeps |
|---|---|---|---|
| 2.0 | 1235.77 | +0.98% | 23 / 17 |
| 1.0 | 1243.68 | +0.09% | 32 / 33 |
| 0.5 | 1255.98 | +0.10% | 61 / 62 |
| 0.25 | 1263.69 | +0.05% | 121 / 120 |
| 0.1 | 1268.84 | +0.07% | 301 / 300 |
| 0.05 | 1270.71 | +0.07% | 601 / 600 |

Both engines move by the same 2.8% across the ladder, so the sensitivity is temporal
discretization shared with Flow. ResSim no longer fragments here (one substep per report step,
after FIM-DIRECT-001). At 2-day steps Flow's own controller substeps more (23 vs 17), hence the
+1% rung.

Replay:

```bash
python3 tools/opm_flow/water_control_ladder.py '[["23x23x1",0.25,[0.25,0.05,0.01]],["22x22x1",0.25,[0.25,0.05,0.01]],["20x20x3",0.25,[0.25,0.05,0.01]]]'
RS_EXTRA="--corey-table-points 9" python3 tools/opm_flow/water_control_ladder.py '[["23x23x1",0.25,[0.05,0.01]]]'
# wf_bl1d ladder: per dt, write decks and run ResSim with OPM_SMALL_REPORT_DT=<dt>, then
python3 tools/opm_flow/compare_small_direct.py --deck-dir <decks> --ressim-dir <out> --flow-dir <flow> --case ow-1d-96
```

The oil-FVF reference-pressure convention (0 bar for oil, 300 bar for water and rock) is a
separate modelling decision and is tracked in [#36](https://github.com/sergeyfarin/ressim/issues/36). It moves reported surface oil by
0.3% at 300 bar in every dead-oil scenario.

## #36 — oil FVF is referenced to the initial pressure, like water and rock (2026-09-23)

Without a PVT table, oil FVF was `b_o·exp(−c_o·p)`, so `b_o` held at 0 bar, while water's `b_w`
and the rock reference held at the initial pressure (`set_initial_pressure`). It is now
`b_o·exp(−c_o·(p − p_ref))` with `p_ref` set together with the other two. That is the Eclipse
`PVCDO` convention, and it matches the UI's label for `volume_expansion_o`, "Oil formation
volume factor". Every dead-oil scenario, FIM and IMPES, reports about `c_o·p_init` less surface
oil than before: 0.30% at 300 bar. Nothing with a PVT table changes.

Against Flow, the tracked water-pressure decks, unmodified, with `--corey-table-points 9`:

| rung | ResSim vs Flow FOPT | injection |
|---|---|---|
| 23×23×1, 5 × 0.05 to 0.25 d | +0.002% (was +0.30%) | +0.003% |
| 23×23×1, 25 × 0.01 to 0.25 d | +0.002% | +0.004% |
| 22×22×1, 5 × 0.05 to 0.25 d | +0.002% | +0.003% |
| 20×20×3, 5 × 0.05 to 0.25 d | −0.005% | −0.003% |
| 23×23×1, 40 × 0.05 to 2 d | +0.002% | +0.002% |
| 20×20×3, 40 × 0.05 to 2 d | −0.004% | −0.004% |

Three scenario tests moved. Each change is justified in the test itself.

- **`dep_arps`: late-time error against the layer-superposition decline fell about 3×.** It went
  from 1.9/1.5/2.0% to 0.5/0.7/0.8%, and the final-rate ratio from 1.019/1.008/1.007 to
  1.004/0.993/0.992. The minimum early-transient error it demands was lowered from 0.08 to
  0.07, because the smallest early error fell to 0.079 once the offset was gone. Its real
  claim, early error at least 4× the late error, is unchanged and holds.
- **`dep_pss` now infers the Dietz shape factor from the reservoir-volume rate.** The surface rate
  had assumed Bo = 1, and C_A amplifies a productivity error about 16×. With reservoir volumes,
  master and this change infer identical C_A to 1e-12, all within 0.02–2.4% of Dietz. The 3%
  tolerance is unchanged.
- **`wf_numerics`: recovery is surface oil over oil in place at `b_o`.** It is now unbiased, where
  before it read 0.3% high. The steep and fine runs sit 0.0053 and 0.0057 from their Buckley–
  Leverett values. The bound was 0.005, which passed only on the bias, and is now 0.0075, a
  factor of three inside the ≥ 0.02 separation the test exists to show.


## #216 — one-cell producer through its rate-to-BHP switch (2026-12-13)

Slice A of the #212 sensitivity audit. **Question:** does a one-cell black-oil producer on rate
control, with a fixed minimum-BHP limit, get the switch time, active control, flowing BHP,
achieved rate and cumulative production right on IMPES and on FIM, through the production
worker as well as natively? It is checked across targets that bracket the switch, under
timestep refinement, against an independent oracle.

**Revision and environment.** Engine at canonical master `a23c013a` (#214 merged). Harness and
tests at `fd685ec2` on the #216 branch; every run below was regenerated on that committed tree.
The judge was revised after review at `1ad17b2b`, which changes the verdict rules and tables
but not the runs. Node v24.22.1 driving the shipped wasm bundle through `src/lib/workers/sim.worker.ts`;
`ressim-py` release build for the native replay; Linux 7.0, rustc 1.100.1.

```bash
bash scripts/build-wasm.sh
cargo build --manifest-path Cargo.toml -p ressim-py --release
python3 tools/blackoil_control_switch/oracle.py tools/blackoil_control_switch/ladder.json
node tools/blackoil_control_switch/run_worker.mjs     # 60 runs through the production worker
python3 tools/blackoil_control_switch/run_native.py   # same calls through ressim-py; must be bit-identical
python3 tools/blackoil_control_switch/judge.py --markdown tools/blackoil_control_switch/records/table.md
python3 tools/blackoil_control_switch/check_judge.py   # the judge refuses tampered evidence
# IMPES trial trace: tools/blackoil_control_switch/README.md (impes_trace.patch, scratch worktree only)
```

### The case

The #209 worker payload, built by the app's own `buildCreatePayloadFromState` and configured by
the worker's own `configureReservoirSimulator`:

| Input | Value |
|---|---|
| Grid | one cell, 10 × 10 × 1 m, φ 0.2 (pore volume 20 m³), 100 mD, no gravity |
| Initial state | 300 bar, S_w 0.3 (oil in place 14 Sm³, water 6 Sm³) |
| Fluids | constant-compressibility PVT: B_o = B_w = 1 at 300 bar, c_o 1e-4 /bar, c_w 1e-5 /bar, c_r 1e-6 /bar; μ_o 1 cP, μ_w 0.5 cP |
| Relative permeability | Corey, S_wc = S_or = 0.1, exponents 2, end points 1 |
| Well | one producer, r_w 0.1 m, skin 0; total reservoir-liquid rate target; 290 bar minimum BHP; no injector |
| Horizon | 2 d. Termination: the requested horizon, or the engine's own stop, recorded as reached time |

The cell is small and stiff. Its storage is about 1.5e-3 m³/bar and its productivity index 1.234
m³/day/bar, so once on the limit it relaxes to 290 bar with a time constant of about 1.2e-3 d.
The deliverability at 300 bar is 12.34 m³/day.

### Oracle

`tools/blackoil_control_switch/oracle.py` is an independent ODE for the closed cell. It uses the
standard library only and is written from the documented laws (Eclipse PVCDO/PVTW/ROCK-exp,
Corey, Peaceman), not from engine code. Its state is the surface inventory. Rate control splits
the target by mobility, the switch is located by bisection inside the RK4 step that crosses it,
and the BHP period uses the connection law at the limit. Two independent checks:

- Its productivity index at t = 0, WI·λ_t = 1.23370732598, matches the engine's reported
  `productivity_index`, 1.2337073259832427, to 12 digits.
- Its own error, h against h/2, is measured by `judge.py` on every run at that run's accepted
  times. A row whose oracle error exceeds 0.1 of a band it judges is inconclusive. Generated at
  `1473caa4`:

  > Oracle self-error, RK4 h = 0.0001 d against h/2, at every run's accepted times: pressure 1.4e-06 bar (overdeliver-impes-L3); cumulative 3.8e-07 rel (overdeliver-impes-L3); end-of-step oil rate 7.0e-08 of target (overdeliver-impes-L3); interval-average rate 6.2e-11 rel (mid-fim-L4); switch time 1.6e-12 d (mid-fim-L1). Judged against 0.1 x each band.

  The largest errors are in `overdeliver`'s IMPES runs, where the cell is on BHP from t = 0 and
  the transient's 1.2e-3 d time constant is only 12 RK4 steps of 1e-4 d. Pressure and the
  end-of-step rate carry no band. Each banded error is at least 600 times below its band: 2,600
  for cumulatives, and 640 for the switch time against the 1e-9 d control-window allowance. An earlier version quoted 1.1e-10 on any observable. That was
  measured at the scheduled report times only; the review found 3.8e-8 bar at an accepted IMPES
  time near 0.0052 d. The step remainders, and so the error, depend on which times the oracle
  is asked for.

The oracle is integrated at every time the engine accepted, so comparisons are made at the
engine's own substeps.

### Ladder and refinement

Six targets, fixed from `oracle.py --design` before any ResSim run of the ladder:

| Key | Target (m³/day) | Role | Oracle switch (d) |
|---|---|---|---|
| `stay` | 0.0037 | stays on rate for the whole run | ≈ 4 (beyond the horizon) |
| `mid` | 0.025 | switches near mid-horizon | 0.590834 |
| `early` | 0.3 | switches a few substeps in | 0.0481365 |
| `q209` | 1 | the #209 payload | 0.0136012 |
| `overdeliver` | 20 | above deliverability: on BHP from the first step | 0 |
| `zero` | 0 | control | — |

Five timestep levels, L0 to L4. The report step goes 1, 0.5, 0.25, 0.125, 0.0625 d.
`max_sat_change_per_step`, `max_pressure_change_per_step` and `max_well_rate_change_fraction`
are halved with it; the payload builder clamps the first at 0.01, so L4 keeps 0.01. L0–L2 were
declared before any run. L3 and L4 were added after the first judgement, because FIM's first
step was 0.25 d at all of L0–L2, so those levels could not show whether its first-report error
refines.

### Bands and rules

These are #216's proposed bands, **approved by the owner on 2026-12-13**:
- closure within 1e-6 of initial oil in place, for oil and for water;
- switch time inside the accepted step that holds the oracle's, and the reported control equal
  to the oracle's on every accepted step that does not hold the switch;
- flowing BHP within 1e-6 bar of the limit after the switch;
- achieved rate and cumulative oil within 0.1 % of the oracle at the finest level.

Refinement and sensitivity follow #216's text:
- **Refinement** is `grid_refinement_referee.py`'s rule on the three finest levels (L2–L4, ratio
  2). It passes a monotone sequence whose finer successive difference is at most 0.8 of the
  coarser.
- **Sensitivity**: a change between neighbouring targets is resolved when it exceeds twice the
  larger Richardson error estimate, |fine − extrapolated|, from the finest pair. Only a sequence
  the referee passes (monotone and contracting) has an estimate; any other is *not estimable*.
- **Evidence and terminal status**: a run that does not reach 2 d, or that ends with a worker
  `error` or `stopped` message, is contradicted. Any of the following makes the row
  inconclusive: a missing terminal message; a report missing from the requested schedule (one
  per step, at k × dt); a report without its rate history; a report without a flowing BHP; an
  oracle whose own error is above 0.1 of a band it judges.
- **Native parity of the judged records.** `judge.py` checks that the native replay equals the
  production worker's record, bit for bit, on the two files it reads, and refuses to write any
  table otherwise. `run_native.py` writes `native.json` even when it finds a difference, and the
  FIM work counters come from that file.
- **A zero target must produce nothing**: every substep's surface oil, surface water and
  reservoir liquid rate within 1e-12 m³/day, the bound of the Rust regression. The relative
  bands cannot see production when the oracle's is zero.

`judge.py` settles these points, which the issue left open:

- **Achieved rate is judged as the interval-average rate.** It is the cumulative difference over
  each report interval. The instantaneous end-of-step rate is published separately, as a
  fraction of the target, but is not banded. After a switch, a backward-Euler step longer than
  the 1.2e-3 d time constant reports the rate at its end, which differs from the exact
  instantaneous rate by order one. That is the method's first-order error, the one the C12
  forensics retracted a "1.29× connection-rate defect" for. First draft: also banded
  instantaneous rates, and required post-switch rates to fall below 1e-6 of the target.
- **The instantaneous rate is the end-of-step rate on both solvers.** FIM reports it. IMPES
  reports the rate it transported, split by phase with the mobilities at the *start* of the
  substep. That is right for cumulative accounting but is not an end-of-step rate. For IMPES the
  judge reconstructs it from the reported pressure, saturation and control by the oracle's
  laws. Applied to FIM's records, the same reconstruction agrees with FIM's reported rate within
  1.3e-6 of the rate on rate control. A first version compared IMPES's transported rate: 9.6e-6
  of the target for `stay` and 6.5e-5 for `mid` at L4, where the end-of-step error is 1.7e-9 and
  2.2e-8. For `stay` at day 1 the transported rate is 0.0030272727 Sm³/day and the end-of-step
  rate 0.0030267022, against the oracle's 0.0030267022.
- **On rate control, the reservoir liquid rate must equal the target within 1e-6.** First
  draft: 1e-9. That is below the tolerance FIM's Newton meets the well equation to (5e-9 and
  3e-8 were observed), so it judged the nonlinear tolerance rather than the control.
- **Cumulative water is held to the cumulative-oil band.** #216 lists it as an observable but
  proposes a band for oil only. This is an extension.
- **A refinement series within 1e-9 of the oracle at all three levels is "at roundoff" and
  passes.** Errors are taken relative to 300 bar or to the initial inventory. The referee cannot
  pass a converged sequence that is not exactly constant, and this applies only to the zero
  target.
- **An interval-average rate is unscored where the oracle's is below 1e-6 of the target.** That
  happens after a switch, when the exact rate has decayed to zero, and for the zero target. A
  relative error is meaningless there. The tables print *unscored* with the absolute error in
  Sm³/day, and the cumulative bands cover the interval.
- **First draft of the refinement rule** (disclosed after review): each value's error against
  the oracle had to contract by 0.8 or sit below a floor (1e-4 bar, or the closure band). That
  is not #216's criterion. It passed values the referee fails, for example `q209` FIM cumulative
  oil at 0.25 d, whose referee ratio is 4.63. It survives only as a diagnostic count in the
  refinement column. The owner decided (2026-12-13) that the referee stays the criterion.
- **Disclosed after the second review**, all fixed in `judge.py` and covered by
  `check_judge.py`:
  - A report could be missing from the schedule without notice.
  - Flowing BHP was required only after the switch.
  - Nothing checked a zero target's rate absolutely.
  - Richardson estimates were taken from diverging sequences. One published estimate, 0.065 d
    for the 1 m³/day switch time, came from such a sequence and extrapolated to before the run
    started.
  - Unscored rate comparisons were printed as 0.
- **Disclosed after the third review**, fixed in the same way:
  - The judge trusted `run_native.py`'s exit status, not the records. Deleting a worker substep,
    removing all native reports of a run, or moving a native pressure by 10 bar left a row
    *supported*.
  - The oracle's self-error was quoted at the scheduled report times only (see *Oracle*).
  - IMPES's instantaneous rate compared a different observable (see above).
  - Finding 5 below gave the switch step's closure the wrong sign for two targets, and the
    other steps' closure as about 1e-12 Sm³ when it reaches 7.9e-9 Sm³.

### Results

Generated by `judge.py` at `1473caa4` from the runs at `fd685ec2`
(`python3 tools/blackoil_control_switch/judge.py --markdown …`). A row's verdict uses all
five levels; band values are at L4. *Bands met by level* applies the bands to each level on
its own, without refinement, so it shows the report spacings where a workflow holds.

| Target (m³/day) | Solver | Oracle cum oil at 2 d (Sm³) | Reached (d), L0 / L1 / L2 / L3 / L4 | Terminal status at L4 | Oracle switch (d) | Engine switch at L4 (d) | Control at L4 | Closure at L4 (rel) | Error at L4: cum oil / cum water / interval rate (rel) / instantaneous rate (of target) | Refinement, L2–L4 (referee 0.8 rule) | Bands met by level | BHP − limit after switch at L4 (bar) | Solver work at L4 | Verdict |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| stay (0.0037) | IMPES | 0.0060534 | 2 / 2 / 2 / 2 / 2 | batchComplete (32 steps) | — | — | matches oracle | 4.1e-09 | 5.9e-06 / 7.9e-06 / 5.9e-06 / 1.7e-09 | 24/24 pass; worst cum oil@2 0.50; oracle-error rule fails 0 | L0✓ L1✓ L2✓ L3✓ L4✓ | 0e+00 | 32 substeps | **supported** |
| stay (0.0037) | FIM | 0.0060534 | 2 / 2 / 2 / 2 / 2 | batchComplete (32 steps) | — | — | matches oracle | 3.2e-12 | 6.2e-06 / 9.3e-06 / 6.5e-06 / 5.2e-07 | 24/24 pass; worst cum water@1.5 0.50; oracle-error rule fails 0 | L0✓ L1✓ L2✓ L3✓ L4✓ | 0e+00 | 32 substeps, 96 Newton, 0 retries | **supported** |
| mid (0.025) | IMPES | 0.0121052 | 0.590629 / 0.590605 / 0.59069 / 0.590732 / 0.59075 | batchComplete (32 steps); warning: Adaptive timestep collapsed to non-physical dt=0.000000000000608476486 | 0.590834 | — | matches oracle | 9.6e-09 | 4.0e-05 / 5.3e-05 / 4.0e-05 (+1 unscored, abs 0.0e+00 Sm³/d) / 2.2e-08 | 6/6 pass; worst p@0.5 0.63; oracle-error rule fails 0 | L0✗ L1✗ L2✗ L3✗ L4✗ | 0e+00 | 22 substeps | **contradicted**: never reaches 2 d: L0 stopped at 0.590628916856 d, L1 stopped at 0.590605376805 d, L2 stopped at 0.590689960286 d, L3 stopped at 0.590732106037 d, L4 stopped at 0.590750370854 d |
| mid (0.025) | FIM | 0.0121052 | 2 / 2 / 2 / 2 / 2 | batchComplete (32 steps) | 0.590834 | 0.624375 (step from 0.583125) | matches oracle | 1.2e-07 | 1.5e-04 / 1.6e-04 / 2.0e-03 (+22 unscored, abs 5.4e-05 Sm³/d) / 1.1e-01 | 11/24 pass; worst p@0.75 0.90, not monotone; oracle-error rule fails 0 | L0✓ L1✗ L2✗ L3✓ L4✗ | 1e-09 | 34 substeps, 128 Newton, 1 retries | **contradicted**: interval-average oil rate 1.99e-03 rel; refinement fails the referee at 13 of 24 report values, e.g. p@0.75 (0.90, not monotone), cum oil@0.75 (0.65, not monotone), cum water@0.75 (2.81, not monotone) |
| early (0.3) | IMPES | 0.0121052 | 0.0480677 / 0.0480666 / 0.0480646 / 0.0480625 / 0.048074 | batchComplete (32 steps); warning: Adaptive timestep collapsed to non-physical dt=0.000000000000557275971 | 0.0481365 | — | matches oracle | 1.0e-08 | 5.9e-05 / 7.8e-05 / unscored (abs 0.0e+00 Sm³/d) / 2.5e-08 | — | L0✗ L1✗ L2✗ L3✗ L4✗ | 0e+00 | 49 substeps | **contradicted**: never reaches 2 d: L0 stopped at 0.0480676590799 d, L1 stopped at 0.0480665861404 d, L2 stopped at 0.0480646384077 d, L3 stopped at 0.0480625121595 d, L4 stopped at 0.0480739770981 d |
| early (0.3) | FIM | 0.0121052 | 2 / 2 / 2 / 2 / 2 | batchComplete (32 steps) | 0.0481365 | 0.0611903 (step from 0.0432218) | matches oracle | 3.6e-08 | 3.7e-03 / 3.7e-03 / 3.7e-03 (+31 unscored, abs 7.1e-04 Sm³/d) / 1.2e-01 | 15/24 pass; worst cum water@0.25 0.05, not monotone; oracle-error rule fails 0 | L0✗ L1✗ L2✗ L3✓ L4✗ | 1e-10 | 36 substeps, 176 Newton, 3 retries | **contradicted**: interval-average oil rate 3.66e-03 rel; cumulative oil 3.66e-03 rel at a report; cumulative water 3.72e-03 rel at a report; refinement fails the referee at 9 of 24 report values, e.g. p@0.25 (4.98), cum water@0.25 (0.05, not monotone), cum water@0.5 (0.05, not monotone) |
| q209 (1) | IMPES | 0.0121052 | 0.0135386 / 0.0135385 / 0.0135393 / 0.013537 / 0.0135398 | batchComplete (32 steps); warning: Adaptive timestep collapsed to non-physical dt=0.000000000000872920036 | 0.0136012 | — | matches oracle | 2.2e-09 | 9.6e-05 / 1.3e-04 / unscored (abs 0.0e+00 Sm³/d) / 4.9e-08 | — | L0✗ L1✗ L2✗ L3✗ L4✗ | 0e+00 | 105 substeps | **contradicted**: never reaches 2 d: L0 stopped at 0.0135386275148 d, L1 stopped at 0.0135384960359 d, L2 stopped at 0.013539329176 d, L3 stopped at 0.0135370081126 d, L4 stopped at 0.0135398360267 d |
| q209 (1) | FIM | 0.0121052 | 2 / 2 / 2 / 2 / 2 | batchComplete (32 steps) | 0.0136012 | 0.0625 (step from 0) | matches oracle | 1.1e-07 | 1.9e-02 / 1.9e-02 / 1.9e-02 (+31 unscored, abs 3.6e-03 Sm³/d) / 1.9e-01 | 7/24 pass; worst cum oil@0.25 4.63, not monotone; oracle-error rule fails 0 | L0✓ L1✓ L2✓ L3✓ L4✗ | 2e-09 | 32 substeps, 105 Newton, 0 retries | **contradicted**: interval-average oil rate 1.89e-02 rel; cumulative oil 1.89e-02 rel at a report; cumulative water 1.91e-02 rel at a report; refinement fails the referee at 17 of 24 report values, e.g. p@0.25 (6.30), cum oil@0.25 (4.63, not monotone), cum water@0.25 (10.73) |
| overdeliver (20) | IMPES | 0.0121052 | 2 / 2 / 2 / 2 / 2 | batchComplete (32 steps) | 0 | 2.61462e-05 (step from 0) | matches oracle | 9.4e-09 | 5.7e-05 / 5.6e-05 / 5.7e-05 (+31 unscored, abs 1.3e-05 Sm³/d) / 3.3e-05 | 16/24 pass; worst cum water@0.25 0.05, not monotone; oracle-error rule fails 0 | L0✓ L1✓ L2✓ L3✓ L4✓ | 0e+00 | 166 substeps | **contradicted**: refinement fails the referee at 8 of 24 report values, e.g. cum water@0.25 (0.05, not monotone), cum water@0.5 (3.39, not monotone), cum water@0.75 (4.72, not monotone) |
| overdeliver (20) | FIM | 0.0121052 | 2 / 2 / 2 / 2 / 2 | batchComplete (32 steps) | 0 | 0.0625 (step from 0) | matches oracle | 4.2e-10 | 1.9e-02 / 1.9e-02 / 1.9e-02 (+31 unscored, abs 3.6e-03 Sm³/d) / 9.5e-03 | 11/24 pass; worst cum oil@0.5 0.03, not monotone; oracle-error rule fails 0 | L0✓ L1✓ L2✗ L3✗ L4✗ | 3e-11 | 32 substeps, 96 Newton, 0 retries | **contradicted**: interval-average oil rate 1.88e-02 rel; cumulative oil 1.88e-02 rel at a report; cumulative water 1.90e-02 rel at a report; refinement fails the referee at 13 of 24 report values, e.g. cum oil@0.5 (0.03, not monotone), cum oil@0.75 (1.99, not monotone), cum water@0.75 (1.47) |
| zero (0) | IMPES | 0 | 2 / 2 / 2 / 2 / 2 | batchComplete (32 steps) | — | — | matches oracle | 7.4e-16 | 0.0e+00 / 0.0e+00 / unscored (abs 5.7e-14 Sm³/d) / 0.0e+00 | 24/24 pass; all at roundoff; oracle-error rule fails 0 | L0✓ L1✓ L2✓ L3✓ L4✓ | 0e+00 | 32 substeps | **supported** |
| zero (0) | FIM | 0 | 2 / 2 / 2 / 2 / 2 | batchComplete (32 steps) | — | — | matches oracle | 0.0e+00 | 0.0e+00 / 0.0e+00 / unscored (abs 0.0e+00 Sm³/d) / 0.0e+00 | 24/24 pass; all at roundoff; oracle-error rule fails 0 | L0✓ L1✓ L2✓ L3✓ L4✓ | 0e+00 | 32 substeps, 96 Newton, 0 retries | **supported** |

Can the study tell neighbouring targets apart? Every target that switches ends at the same
290 bar state, because a closed cell's oil/water split depends only on its state, not on how
it got there. So those pairs have nothing to resolve after the switch.

| Solver | Pair | Observable | Oracle Δ | Engine Δ at L4 | Richardson error (larger of the pair) | Resolved |
|---|---|---|---|---|---|---|
| IMPES | stay → mid | switch time (d) | — | — | — | n/a: no engine value |
| IMPES | stay → mid | p at 0.5 d (bar) | -7.196 | -7.196 | 0.00075 | yes |
| IMPES | stay → mid | cum oil at 2 d (Sm³) | +0.006052 | — | — | n/a: no engine value |
| IMPES | mid → early | switch time (d) | -0.5427 | — | — | n/a: no engine value |
| IMPES | mid → early | p at 0.5 d (bar) | -1.554 | — | — | n/a: no engine value |
| IMPES | mid → early | cum oil at 2 d (Sm³) | -3.553e-15 | — | — | nothing to resolve: oracle Δ ≈ 0 |
| IMPES | early → q209 | switch time (d) | -0.03454 | — | — | n/a: no engine value |
| IMPES | early → q209 | p at 0.5 d (bar) | -5.684e-13 | — | — | nothing to resolve: oracle Δ ≈ 0 |
| IMPES | early → q209 | cum oil at 2 d (Sm³) | +0 | — | — | nothing to resolve: oracle Δ ≈ 0 |
| IMPES | q209 → overdeliver | switch time (d) | -0.0136 | — | — | n/a: no engine value |
| IMPES | q209 → overdeliver | p at 0.5 d (bar) | +5.684e-14 | — | — | nothing to resolve: oracle Δ ≈ 0 |
| IMPES | q209 → overdeliver | cum oil at 2 d (Sm³) | -5.347e-13 | — | — | nothing to resolve: oracle Δ ≈ 0 |
| FIM | stay → mid | switch time (d) | — | — | — | n/a: no engine value |
| FIM | stay → mid | p at 0.5 d (bar) | -7.196 | -7.195 | 0.00037 | yes |
| FIM | stay → mid | cum oil at 2 d (Sm³) | +0.006052 | +0.006054 | not estimable | no |
| FIM | mid → early | switch time (d) | -0.5427 | -0.5632 | 0.009 | yes |
| FIM | mid → early | p at 0.5 d (bar) | -1.554 | -1.555 | 0.00037 | yes |
| FIM | mid → early | cum oil at 2 d (Sm³) | -3.553e-15 | -1.128e-06 | — | nothing to resolve: oracle Δ ≈ 0 |
| FIM | early → q209 | switch time (d) | -0.03454 | +0.00131 | not estimable | no |
| FIM | early → q209 | p at 0.5 d (bar) | -5.684e-13 | -6.765e-10 | — | nothing to resolve: oracle Δ ≈ 0 |
| FIM | early → q209 | cum oil at 2 d (Sm³) | +0 | -1.743e-06 | — | nothing to resolve: oracle Δ ≈ 0 |
| FIM | q209 → overdeliver | switch time (d) | -0.0136 | +0 | not estimable | no |
| FIM | q209 → overdeliver | p at 0.5 d (bar) | +5.684e-14 | -5.684e-14 | — | nothing to resolve: oracle Δ ≈ 0 |
| FIM | q209 → overdeliver | cum oil at 2 d (Sm³) | -5.347e-13 | +1.563e-06 | — | nothing to resolve: oracle Δ ≈ 0 |

Where the bands hold, by report spacing. Each cell is the worst error over the window:
cumulative oil / cumulative water / interval-average rate, all relative to the oracle. An
interval whose oracle rate is ~0 is *unscored*, and its absolute error is given in Sm³/day.

| Target | Solver | Window | L0 (1 d) | L1 (0.5 d) | L2 (0.25 d) | L3 (0.125 d) | L4 (0.0625 d) |
|---|---|---|---|---|---|---|---|
| mid | FIM | report holding the switch | 6.7e-05 / 1.1e-05 / 6.7e-05 | 5.2e-04 / 4.4e-04 / 4.2e-03 | 1.7e-04 / 8.7e-05 / 1.9e-03 | 7.1e-06 / 3.1e-05 / 4.8e-04 | 1.4e-04 / 1.6e-04 / 2.0e-03 |
| mid | FIM | later reports | 6.7e-05 / 1.0e-05 / unscored (abs 7.9e-09 Sm³/d) | 9.0e-04 / 8.2e-04 / unscored (abs 9.1e-06 Sm³/d) | 1.7e-04 / 8.8e-05 / unscored (abs 8.2e-09 Sm³/d) | 1.1e-04 / 6.7e-05 / unscored (abs 9.4e-06 Sm³/d) | 1.5e-04 / 1.3e-04 / unscored (abs 5.4e-05 Sm³/d) |
| early | FIM | report holding the switch | 1.6e-03 / 1.4e-03 / 1.6e-03 | 1.6e-03 / 1.4e-03 / 1.6e-03 | 1.6e-03 / 1.4e-03 / 1.6e-03 | 5.8e-05 / 1.0e-04 / 5.8e-05 | 3.7e-03 / 3.7e-03 / 3.7e-03 |
| early | FIM | later reports | 1.6e-03 / 1.4e-03 / unscored (abs 6.6e-10 Sm³/d) | 1.6e-03 / 1.4e-03 / unscored (abs 6.7e-10 Sm³/d) | 1.6e-03 / 1.4e-03 / unscored (abs 7.1e-09 Sm³/d) | 7.0e-05 / 8.8e-05 / unscored (abs 1.2e-06 Sm³/d) | 5.3e-05 / 8.0e-05 / unscored (abs 7.1e-04 Sm³/d) |
| q209 | FIM | report holding the switch | 1.6e-04 / 4.8e-05 / 1.6e-04 | 1.6e-04 / 4.8e-05 / 1.6e-04 | 1.6e-04 / 4.8e-05 / 1.6e-04 | 2.2e-04 / 1.5e-05 / 2.2e-04 | 1.9e-02 / 1.9e-02 / 1.9e-02 |
| q209 | FIM | later reports | 1.6e-04 / 4.8e-05 / unscored (abs 2.0e-10 Sm³/d) | 1.6e-04 / 4.8e-05 / unscored (abs 2.5e-10 Sm³/d) | 1.6e-04 / 4.8e-05 / unscored (abs 9.3e-10 Sm³/d) | 2.3e-04 / 1.8e-05 / unscored (abs 3.1e-07 Sm³/d) | 4.5e-04 / 6.6e-04 / unscored (abs 3.6e-03 Sm³/d) |
| overdeliver | IMPES | report holding the switch | 2.0e-05 / 5.8e-05 / 2.0e-05 | 2.4e-05 / 1.9e-05 / 2.4e-05 | 5.7e-05 / 4.8e-05 / 5.7e-05 | 4.5e-05 / 4.0e-05 / 4.5e-05 | 5.7e-05 / 5.6e-05 / 5.7e-05 |
| overdeliver | IMPES | later reports | 1.4e-05 / 6.4e-05 / unscored (abs 7.0e-08 Sm³/d) | 7.5e-06 / 1.3e-05 / unscored (abs 7.7e-07 Sm³/d) | 3.8e-06 / 1.3e-05 / unscored (abs 2.9e-06 Sm³/d) | 8.0e-06 / 1.4e-05 / unscored (abs 5.1e-06 Sm³/d) | 8.6e-06 / 1.0e-05 / unscored (abs 1.3e-05 Sm³/d) |
| overdeliver | FIM | report holding the switch | 3.1e-05 / 1.9e-04 / 3.1e-05 | 1.6e-05 / 2.0e-04 / 1.6e-05 | 4.7e-03 / 5.0e-03 / 4.7e-03 | 9.5e-03 / 9.7e-03 / 9.5e-03 | 1.9e-02 / 1.9e-02 / 1.9e-02 |
| overdeliver | FIM | later reports | 3.9e-05 / 1.8e-04 / unscored (abs 9.2e-08 Sm³/d) | 3.9e-05 / 1.8e-04 / unscored (abs 5.5e-07 Sm³/d) | 3.9e-05 / 2.0e-04 / unscored (abs 2.3e-04 Sm³/d) | 5.1e-05 / 2.7e-04 / unscored (abs 9.1e-04 Sm³/d) | 3.2e-04 / 5.3e-04 / unscored (abs 3.6e-03 Sm³/d) |

### What the results say

1. **IMPES stalls at the first 5 % of every rate-to-BHP switch.**
   - **What happens.** For 0.025, 0.3 and 1 m³/day, at all five levels, the run stops where
     the well's deliverability at the limit equals **1.05 × target**: 1.050000000 to nine
     digits, from the engine's own productivity index, on all 15 runs. That is 6e-5 to 2e-4 d
     before the oracle's switch, with the flowing BHP the rate needs still 0.001–0.04 bar above
     the limit.
   - **Cause.** `solve_well_bhp_for_pressures` (`well_control.rs:594-597`) declares a
     rate-controlled well BHP-limited when `target ≥ deliverability − 0.05 × target`. The code
     comment calls this a hysteresis margin, but nothing in it depends on the previous control,
     so it also applies on the way in.
   - **The trace** (`impes_trace.patch`, 1 m³/day, L0, one 1 d request). The patch prints, for
     every trial:
     - the control the trial's transport used;
     - the control the crossing check re-resolves at the start and at the trial pressure;
     - the pressure-equation and volume residuals of each volume-balance iteration;
     - every step factor, and which one set the retry size.

     It shows:
     - **Every trial's transport used rate control at the target**: 301 of 301 trials at
       1 m³/day, 213 of 213 at 0.3, 363 of 363 at 0.025.
     - **The 1.05 × target rate is not a rate any trial produced.** It is what the crossing check
       gets when it re-resolves the control at the trial pressure. At the stall that gives
       BHP-limited at 290 bar, 1.05 m³/day. The start pressure gives rate control with a needed
       BHP of 290.0405 bar. The two pressures differ by 1e-8 bar or less in the last trials.
     - **The trials are converged and physical.**
       - The last trial's closure converged after one volume-balance iteration: volume residual
         9.6e-9 m³, or 6.5e-6 bar pressure-equivalent against a 1e-4 bar tolerance.
       - Its well-rate residual is 0, and the linear solve converged.
       - Its pressure-equation residual reads 2.5e3 m³/day only because it divides that volume by
         dt = 3.9e-12 d.
       - Every change factor is 1: saturation, throughput, Rs, pressure and rate.
       - Transported masses are −1.6e-11 Sm³ oil and −3.5e-12 Sm³ water; S_w is 0.29991,
         inside [0.1, 0.9].
   - **The rejecting gates.** Each substep opens with a trial of about the remaining interval.
     At 1 and 0.3 m³/day, the 75 bar pressure-change limit and the crossing check both reject
     it. At 1 m³/day the physicality check rejects it as well, because the trial reaches
     −392 bar. The pressure-change factor (0.108 at the first 1 m³/day trial) is the smallest,
     so **it sets the retry size**; the physicality factor is 0.5. At 0.025 m³/day the crossing
     check alone rejects it. Every later rejected trial is rejected by the fixed control-transition
     factor of 0.5 alone (`impes/pressure.rs:500`, `crossed_control_mode`), which also sets its
     retry size. That factor halves any trial whose re-resolved control differs from the
     start-of-step control, whatever dt is, so a step can never cross the threshold.

     | Target (m³/day) | Accepted | Rejected | Control transition alone | Opening trials |
     |---|---|---|---|---|
     | 1 | 16 | 285 | 268 | 17, pressure change + crossing + unphysical |
     | 0.3 | 12 | 201 | 188 | 13, pressure change + crossing |
     | 0.025 | 18 | 345 | 345 | — (the opening trials are the crossing alone) |

     The accepted steps shrink geometrically towards the threshold (16 substeps at L0, 105 at L4)
     until the retry budget or the 1e-12 d floor ends the step. The worker then posts
     `batchComplete` (#210).
   - **Consequence beyond #209.** Even once the halving is fixed, the margin makes a
     rate-controlled IMPES well flow up to 5 % *above* its target, at the limit, while reported
     as BHP-limited. The IMPES flowing-BHP report (`reporting.rs:403`) uses the same resolver.
     FIM's own control has no margin (`fim/wells.rs:469`). Posted on #209, whose fix owns both.
   - **The stall's warning time is doubled.** At 1 m³/day it says `t=0.027077` against a clock
     of 0.0135386, because the transport has already advanced the clock (#210 records this).
2. **IMPES is accurate wherever it does not switch, but on BHP from the start its refinement
   does not contract.**
   - `stay` and `zero` are supported, with closure ≤ 1e-8. `stay` converges at first order
     (first-report cumulative error 9.4e-5 → 5.9e-6 over L0–L4).
   - `overdeliver` meets every band at every level: cumulative oil and water within 6.4e-5,
     15× inside the band. Its error does not shrink with the step, though: about 5e-5 at every
     level, non-monotone. So under #216's referee rule it is **contradicted on refinement**.
   - The owner decided (2026-12-13) that this verdict stays *contradicted on refinement*.
     Recorded separately: its measured errors meet every band at all five tested spacings, 1 to
     0.0625 d.
3. **FIM is first-order accurate, but its error near a switch is out of the user's reach.**
   - **Where the bands fail.** FIM reaches 2 d on every target. The bands fail in the report
     interval that holds the switch, and for `early` at L0–L2 also afterwards:
     - `mid`: interval-average rate 2.0e-3 at L4, 4.2e-3 at L1.
     - `early`: 1.6e-3 cumulative oil at L0–L2, which persists to 2 d (0.155 %); 3.7e-3 in the
       L4 switch interval.
     - `q209`: 1.9e-2 in the L4 switch interval.
     - `overdeliver`: 4.7e-3 to 1.9e-2 in the first interval at L2–L4.
   - **Why the early error persists.** In a closed cell, an error in the oil/water split made
     by one long step that crosses the switch never relaxes: the cell ends at 290 bar on a
     different saturation. Otherwise, once past the report interval that holds the switch,
     every level meets the cumulative bands. The worst later-report errors are 9.0e-4 for `mid`
     at L1 and 6.6e-4 cumulative water for `q209` at L4.
   - **Later interval rates are unscored, not exact.** There the oracle's rate has decayed to
     zero, so the relative rate band cannot be applied. The engine's backward-Euler tail still
     produces: `q209` and `overdeliver` average 3.6e-3 Sm³/day over the second 0.0625 d report,
     against an oracle of about 0, and `mid` 5.4e-5 Sm³/day. The range table prints these as
     absolute errors.
   - **Why the error does not refine.** FIM ignores all three user stability limits (#219). Its
     first trial is `min(report step, 0.25 d)` (`fim/timestep.rs:640`), and only a Newton
     failure shortens it.
     - For `early` and `q209` at L0–L2 the cutbacks made the first accepted step 0.027 d and
       0.009 d.
     - At L4 the 0.0625 d trial converged first time and crossed the switch in one step.
     - So halving the report step from L3 to L4 made `q209` worse: 2.2e-4 → 1.9e-2. The
       referee fails 9 to 17 of 24 report values on every switching FIM row.
   - **The scheme itself converges.** With report steps that resolve the transient, cumulative
     oil at 0.064 d is off by 9.2e-6, 4.4e-6, 1.8e-6 and 5.3e-7 for `q209` at 0.004, 0.002,
     0.001 and 0.0005 d, and by 2.5e-5 down to 6.4e-6 for `overdeliver`.
   - **At its own first report the error is that of one backward-Euler step.** For
     `overdeliver` with a 0.0005 d report it is 13.7 %, the review's observation. For an
     exponential decline, one backward-Euler step of x = dt/τ = 0.42 under-produces by
     1 − x/((1+x)(1 − e^(−x))) = 13.7 %.
     Only dt ≪ τ = 1.2e-3 d removes it.
4. **FIM's switch time is not resolved between 0.3 and 1 m³/day, and has no error estimate
   there.**
   - The oracle separates the two switch times by 0.035 d. At L4 the engine orders them the
     wrong way round: 1 m³/day switches 0.0013 d *after* 0.3 m³/day.
   - The 1 m³/day series diverges: 0.02695, 0.04125, 0.0625 d at L2–L4, contraction 1.486, observed
     order −0.57. Its Richardson extrapolation lands at −0.0024 d, before the run starts, so
     there is no error estimate and the pair is *not estimable*. The same holds for 1 → 20
     m³/day. (An earlier version of this section quoted a 0.065 d estimate from that sequence.)
   - The `mid` → `early` switch time and the `stay` → `mid` and `mid` → `early` pressures at
     0.5 d are resolved. The `stay` → `mid` cumulative oil at 2 d is not estimable: the `mid`
     series is non-monotone.
   - **A caveat on the resolved switch time.** The engine's switch time is the end of the step
     that holds the switch, so its error can be a whole step. `mid`'s series (0.6005, 0.6224,
     0.6244 d) passes the referee and gives an estimate of 2e-4 d. Its actual error against the
     oracle's 0.5908 d is 0.034 d. The pair is still resolved: the 0.54 d change is far larger
     than either.
5. **FIM's switch step is accepted at its material-balance tolerance.**
   - The step that reports the switch books between 1.55e-6 Sm³ *less* and 1.86e-5 Sm³ *more*
     oil than the cell lost. It books less for `q209` at L4 and for `overdeliver` at every
     level (3.0e-9 to 4.5e-8). This is the converged Newton residual
     (`material_balance_tolerance` 1e-5).
   - Every other FIM step closes to 7.9e-9 Sm³ or better. The largest is after `mid`'s switch,
     at 2 d with 1 d reports, and the residual falls with the step: 4.9e-10 at L4. An earlier
     version said about 1e-12.
   - IMPES stalls before every switch (finding 1), so only `overdeliver`, on BHP from the start,
     has a switch step there. Every IMPES step closes to 1.5e-7 Sm³ or better.
   - The engine's own `material_balance_error_oil_m3` agrees with the independent closure in
     magnitude. It reports the absolute value of the cumulative error (`reporting.rs:585`), so it
     cannot show the sign.

     Signed oil closure per accepted step (Sm³, oil booked minus oil the cell lost; positive books more). Each cell: the step that reports the switch / the largest other step, at its end time.

     | Target | Solver | L0 | L1 | L2 | L3 | L4 |
     |---|---|---|---|---|---|---|
     | mid | IMPES | no switch / +8.9e-09 at 0.5794 d | no switch / +4.0e-08 at 0.5456 d | no switch / +4.8e-08 at 0.5506 d | no switch / +5.8e-08 at 0.5563 d | no switch / -1.3e-07 at 0.5625 d |
     | mid | FIM | +6.35e-07 / +7.9e-09 at 2 d | +1.07e-05 / +4.0e-09 at 1.5 d | +1.85e-06 / +2.0e-09 at 1.25 d | +1.18e-06 / +9.9e-10 at 0.75 d | +1.72e-06 / +4.9e-10 at 0.6875 d |
     | early | IMPES | no switch / +2.3e-08 at 0.04644 d | no switch / +1.1e-07 at 0.0404 d | no switch / -1.5e-07 at 0.04804 d | no switch / +8.7e-10 at 0.04793 d | no switch / +1.3e-07 at 0.02839 d |
     | early | FIM | +1.86e-05 / +6.6e-10 at 2 d | +1.86e-05 / +3.3e-10 at 1 d | +1.86e-05 / +1.6e-10 at 0.5 d | +5.02e-07 / +8.2e-11 at 0.625 d | +5.04e-07 / +4.1e-11 at 0.125 d |
     | q209 | IMPES | no switch / +6.3e-09 at 0.01325 d | no switch / +1.1e-07 at 0.01202 d | no switch / +8.2e-10 at 0.01351 d | no switch / +1.3e-09 at 0.01346 d | no switch / +3.7e-10 at 0.01353 d |
     | q209 | FIM | +1.66e-06 / +2.0e-10 at 2 d | +1.66e-06 / +9.9e-11 at 1 d | +1.66e-06 / +4.9e-11 at 0.75 d | +2.27e-06 / +2.5e-11 at 0.5 d | -1.55e-06 / +1.2e-11 at 0.125 d |
     | overdeliver | IMPES | -1.26e-09 / +1.2e-09 at 0.07212 d | +1.42e-08 / -1.4e-07 at 0.001097 d | +7.30e-08 / -1.5e-07 at 0.001622 d | +3.21e-08 / -1.4e-07 at 0.0007398 d | +2.31e-09 / +2.3e-09 at 5.232e-05 d |
     | overdeliver | FIM | -4.49e-08 / +2.0e-10 at 2 d | -4.49e-08 / +9.9e-11 at 1.5 d | -4.49e-08 / +4.9e-11 at 0.5 d | -1.22e-08 / +2.5e-11 at 0.75 d | -3.00e-09 / +1.2e-11 at 0.125 d |

   - For `early` at L0–L2 the closure is 1.3e-6 of oil in place, just over the closure band
     (see *Bands met by level*). At L4 it is 3.6e-8, and with report steps of 0.004 d or less
     it falls to 1e-10.
   - Recorded, not filed: it is the solver's declared tolerance.
6. **A zero target produces nothing on either solver.** IMPES reports 7e-14 m³/day after a
   6e-14 bar roundoff move. This is unlike the compositional engine before #208.
7. **Native equals the production worker, bit for bit,** on every report step of all 60 runs.
   `judge.py` re-checks this on the records it judges, and `check_judge.py` shows it refuses a
   one-sided change. The
   cost is negligible: 1.7 s for all 60 worker runs (at most 86 ms for one), 0.27 s native.

### Disposition for this study

| Workflow | Verdict | Recommendation |
|---|---|---|
| IMPES, rate-controlled well whose deliverability falls to 1.05 × target during the run | contradicted | **Withhold** pending #209 (margin and halving) and #210, then rerun this ladder |
| IMPES, producer that stays on rate | supported | **Keep** |
| IMPES, producer on BHP from the start | contradicted on refinement (owner decision, 2026-12-13) | **Restrict** to the tested report spacings (1 to 0.0625 d). Recorded separately: the measured errors meet every band at all five, ≤ 6.4e-5 in cumulative oil and water. Refinement is not demonstrated |
| FIM, producer that stays on rate | supported | **Keep** |
| FIM, rate-to-BHP switch or start on BHP | contradicted | **Restrict.** At the report spacings tested (1 to 0.0625 d) cumulative oil and water can be off by up to 1.9 % in the report interval that holds the switch or the start on BHP, and by up to 0.16 % thereafter (`early` at 0.25–1 d reports). Rates in that interval are off by the same amount; the instantaneous rate up to 19 % of the target. Interval rates after that interval are unscored (the oracle's is ~0); the engine's backward-Euler tail still averages up to 3.6e-3 Sm³/day. Shortening the report step is not a remedy until #219: it can make the error larger. Switch times are not resolved between 0.3 and 1 m³/day, and that pair has no error estimate (diverging series) |
| Zero target, either solver | supported | **Keep** |

No row is inconclusive. The gated regressions this leaves are
`physics_wells_sources_rate_producer_on_target_matches_closed_cell_ode_on_both_solvers` (the
`stay` target at the one-day report step, on both solvers, against the oracle's values) and
`physics_wells_sources_zero_rate_producer_produces_nothing_on_both_solvers`.

**What this does not establish.** It covers one cell with no gravity and no gas, and one well
with one completion. Multi-completion allocation is #217's; phase appearance is #218's. Nothing
here exercises a PVT table, an injector, or a well that switches back from BHP to rate.

### #209 — single-completion IMPES producer transition

The pressure solve now uses the smaller of the requested rate and the producer's deliverability
at its BHP floor, with zero flow for nonpositive drawdown. It applies the same constraint during the
volume-balance correction and in transport. The old trial rejected a control change even after
the pressure and volume solves had converged. The regression
`physics_wells_sources_impes_producer_crosses_minimum_bhp` reproduces the stall on `164e54fb`
at day 0.01354 and checks the repaired connection law and independent component inventory closure.

Replay on `4f45cade` with the commands in the
[control-switch audit README](../tools/blackoil_control_switch/README.md).
All 60 runs reached day 2 with no solver warning. Native and the production WASM worker matched
bit for bit at every report. At the finest report spacing (0.0625 d), each IMPES switch was in
the accepted substep containing the oracle's switch. The reported flowing BHP was 290 bar after
the switch.

| Target (m³/day) | Accepted switch bracket (d) | Maximum relative component closure error | Maximum relative interval-average oil-rate error |
|---:|---:|---:|---:|
| 0.025 | 0.5625–0.625 | 9.6e-9 | 1.96e-2 |
| 0.3 | 0.0435524–0.0484084 | 4.3e-9 | 3.4e-4 |
| 1 | 0.0135742–0.0136123 | 1.8e-9 | 9.5e-5 |

The 0.025 m³/day case still exceeds the 0.1% interval-average rate band. The rate-change measure
is insensitive at this scale. [#222](https://github.com/sergeyfarin/ressim/issues/222)
The 0.3 and 1 m³/day cases meet the finest-level bands. All three crossing rows still fail at
least part of the existing refinement rule. The zero and stays-on-rate controls remain supported.
The BHP-from-start control meets every band at all five levels and still fails the refinement rule.
The broader sensitivity audit and release disposition remain open.
[#212](https://github.com/sergeyfarin/ressim/issues/212)

The reviews added gated IMPES cases. A zero-target producer delivers zero in a three-cell
depletion even after its neighbour drains its cell below the BHP floor. The long-report
regression covers four target and report-spacing pairs near a complete rate drop at the
default 0.75 rate-change limit. Once half the retry budget is used, IMPES cuts the trial to
at most half its size when two consecutive step-change rejections show a saturated response.
This covers either direction of a producer control switch and a rate drop
while the producer remains on its BHP floor. The tests include five 30-day reports with an
injector lifting a producer back to its target, and two 100-day reports for a one-cell depletion
with a target of 20 m³/day on a 290 bar floor. The surface-oil regression uses a three-phase
cell with mobile gas and a non-unit oil FVF, and checks stock-tank oil against the smaller
of the target and Peaceman deliverability across the switch.

The shipped `dep_pss` scenario crosses the same switch. On the merged tree `87cf9bbb`, run through
the app's payload and worker setup, IMPES completes all nine runs to day 20 at the 50 bar floor.
Its final oil rate is within 0.0017 m³/day of FIM. At any report the difference is at most
0.0045 m³/day in oil rate and 0.0016 bar in flowing BHP. `dep_pss.test.ts` gates the base run.

A year-long report can still exhaust the retry budget in a small isolated cell. The
1 × 1 × 0.5 m replay at 291 bar with a 290 bar producer floor stops at day zero
with a 365-day report and completes a 100-day report.
[#319](https://github.com/sergeyfarin/ressim/issues/319)

#### SPE1 cross-solver scorecard

The 30-day cross-solver scorecard changes two IMPES final pressure errors. SPE1 Case 1 improves
from 1.673 to 1.124 bar. Case 2 rises from 0.406 to 0.662 bar. The Case 2 rerun on canonical
`164e54fb` reproduced the 0.406 bar result and produced up to 3,208.55 Sm³/day at the
3,179.74 Sm³/day oil target. On `4f45cade` the maximum is 3,179.74 Sm³/day at each report
spacing tested. For Case 2, the Flow references at 3 and 1.5 days differ by at most 0.041 bar
in final cell pressure.

The table uses Flow at 1.5 days and a common grid of 120 checkpoints spaced 30 days apart.
The mean averages each checkpoint's maximum absolute cell pressure error.

| IMPES report spacing (days) | Base mean / final pressure error (bar) | Fixed mean / final pressure error (bar) |
|---:|---:|---:|
| 30 | 2.155 / 0.386 | 2.126 / 0.913 |
| 15 | 1.264 / 0.318 | 1.275 / 0.318 |
| 7.5 | 0.693 / 0.186 | 0.685 / 0.199 |

The repaired Case 2 run enforces the oil target and its final pressure error falls under
report refinement. The 30-day scorecard records the resulting discretization change with
the existing bands. Repeat the Case 2 pressure checks using
`OPM_SMALL_CASE=spe1-case2-10x10x3 OPM_SMALL_SOLVER=impes OPM_SMALL_REPORT_DT=<spacing>`
with `tests::opm_small_direct::opm_small_direct_run_ressim` in release, and generate the
refined Flow decks with `tests::opm_small_direct::opm_small_direct_write_decks` as in #225 above.

### #318 — multi-completion IMPES producer transition

A rate-controlled producer with several completions had the same stall. It stopped where its BHP
floor could deliver 1.05 times the target, because the control was resolved again at the trial
pressure and a changed mode rejected the substep at any timestep.

The completions share one BHP. For given cell pressures that BHP is exact: the one that meets the
target, or the floor when that is higher. IMPES now evaluates it at every iterate of the
volume-balance correction, so the switch happens inside the solve in both directions. The 5% margin
is gone for producers. Injectors kept it, and kept the stall, until #311 below.

A surface-oil target now counts each completion's own oil fraction and FVF at the start of the
substep. It used to be converted to one reservoir rate before the solve, so oil production missed
the target when flow moved between layers with different water cuts.

Two stacked 10 × 10 × 1 m cells at 300 bar, one producer through both, target 1 m³/day, floor
290 bar. The replay is in [#318](https://github.com/sergeyfarin/ressim/issues/318):

| Case | Stopped at on `982d62f7` (d) | On `fb8c9c12` |
|---|---:|---|
| 100 mD in both layers, 1-day reports | 0.027954 | reaches day 2 |
| 200 and 20 mD, 1-day reports | 0.027986 | reaches day 2 |
| 200 and 20 mD, gravity on, 1-day reports | 0.027867 | reaches day 2 |
| 100 mD in both layers, 0.0625-day reports | 0.027956 | reaches day 0.1875, all three reports run |

The gated regressions are the `physics_wells_sources_impes_multi_completion_*` tests and
`physics_wells_sources_impes_symmetric_completions_match_one_cell_at_half_target`. They check:

- each completion's rate against independent Peaceman deliverability at the floor plus its head
  offset, and the well's total against the smaller of target and deliverability, within
  1e-8 m³/day;
- independent water and stock-tank oil inventories, to 1e-6 of the initial inventory;
- two equal layers against one cell at half the target, to 1e-6 relative;
- the return from BHP to rate control with injection support, with gravity off and on;
- a surface-oil target over layers with different water cuts, and a zero target;
- the substep count of six- and seven-layer columns with contrasting permeability, where the
  open completions do not settle before the volume solve starts.

**What this does not establish.** The checks cover small columns, most with two layers, and no
Flow comparison of the switch itself. No shipped scenario has a rate-controlled producer with
several completions: every multi-completion producer in the catalog is on BHP, and the rate
producers in the Flow scorecard have one completion. Unchanged catalog and scorecard results
therefore say nothing about this code. The native/WASM check of it is the
`multi-completion-switch` case in `crates/ressim-py/parity/cases.json`. Coarse report steps still
carry IMPES's explicit-transport error. Crossflow between completions stays shut, as before.

This work also showed IMPES creating oil when a face flow reverses within a substep. That was a
transport defect, fixed in #321 below.

### #311 — IMPES injector rate-to-BHP transition

A rate-controlled injector stalled at its maximum BHP for the same reason as the producers in #209
and #318, whether it had one completion or several. In the replay below, a trace of every trial
shows each timestep limit at 1 except the fixed halving for a control-mode switch, which stayed at
0.5 from dt = 0.095 d down to 4e-12 d.

Injectors now use the producers' switch, mirrored by the sign of the flow: a single completion in
its cell's pressure row, several completions on one shared BHP. An injector with several completions
used to carry its BHP as a separate unknown that could reach the ceiling within a substep but not
leave it again. That code is gone, and so is the 5% margin.

Two errors in surface injection targets went with it:

- The target became a reservoir rate at the substep-start pressure, but transport converts injection
  at the solved pressure. Gas injection missed its target whenever the cell pressure moved. The
  target now uses the pressure transport uses.
- In a two-phase model the target was converted as gas unless the injected fluid had been set to
  water, although such a model always injects water.

The replay is one 10 × 10 × 1 m cell at 300 bar, 1 m³/day of water, 310 bar ceiling, one-day
reports. The second row adds a layer.

| Case | Stopped at on `42245780` (d) | On this fix |
|---|---:|---|
| One cell, 100 mD | 0.013351 | reaches day 2 |
| Two layers, 200 and 20 mD | 0.027977 | reaches day 2 |

The gated regressions are `injector_bhp_switch_does_not_cut_the_timestep`, which isolates the
limiting decision, and the `physics_wells_sources_impes_*injector*` tests. They check:

- every accepted substep of the replay against independent Peaceman deliverability and the target,
  within 1e-8 m³/day, at 1, 0.25 and 0.0625-day reports; two-layer wells per completion, with
  gravity off and on;
- independent water and oil inventories, to 1e-6 of the initial inventory;
- the return from the ceiling to rate control while a producer draws the cells down;
- surface water and surface gas targets through the switch, to 1e-9 of the target;
- a zero target while a neighbour raises the cell above the ceiling, and a 1e9 bar ceiling.

`physics_wells_sources_impes_surface_gas_target_keeps_its_timestep_at_high_throughput` guards the
pressure slope a surface gas target needs in the volume solve. Without it the same runs take 218 and
282 substeps instead of 61 and 86.

Gas injection rate on the SPE1 decks over the whole run, where the target is 2,831,680 Sm³/day:

| Deck | `42245780`, lowest to highest | On this fix |
|---|---:|---:|
| `spe1-10x10x3` | 2,802,339 to 2,936,639 | 2,831,680 in every substep |
| `spe1-case2-10x10x3` | 2,790,146 to 2,899,223 | 2,831,680 in every substep |
| `spe1-10x10x3-dt10` | 2,821,702 to 2,990,578 | 2,831,680 in every substep |
| `spe1-case2-10x10x3-dt10` | 2,816,415 to 2,918,099 | 2,831,680 in every substep |

#### Scorecard changes

Only the SPE1 decks and `gas-rate-10x10x3` move, all of them gas injectors on a surface target. The
other IMPES decks change by roundoff and FIM does not change. The error in gas injected goes to
zero, from 0.27 % and 0.30 % on the 30-day SPE1 decks and 0.10 % on both 10-day ones. Three metrics
leave their band against the recorded run:

| Metric | Deck | Before | After |
|---|---|---:|---:|
| `final.p` (bar) | `spe1-10x10x3-dt10` | 0.0780 | 0.1852 |
| `final.p` (bar) | `spe1-case2-10x10x3-dt10` | 0.0969 | 0.2375 |
| `cum.FOPT` | `spe1-10x10x3` (30-day reports) | 0.003 % | 0.191 % |

The old end pressures were close to Flow because two errors cancelled. Long steps leave the
pressure too high at the end of the run, in IMPES and in Flow. The old engine also injected
0.10 % too little gas at 10-day reports, which lowered it. Against Flow at 2.5-day reports, with the
final field's mean signed error and largest cell error, and the largest cell error averaged over
the 360 common 10-day reports:

| Case | Reports (days) | `42245780` mean / max / run average (bar) | This fix mean / max / run average (bar) |
|---|---:|---:|---:|
| 1 | 10 | +0.094 / 0.130 / 0.724 | +0.194 / 0.238 / 0.814 |
| 1 | 5 | +0.022 / 0.042 / 0.430 | +0.071 / 0.095 / 0.456 |
| 1 | 2.5 | −0.011 / 0.024 / 0.292 | +0.014 / 0.028 / 0.276 |
| 2 | 10 | +0.213 / 0.277 / 0.845 | +0.343 / 0.416 / 0.788 |
| 2 | 5 | +0.056 / 0.084 / 0.572 | +0.116 / 0.150 / 0.515 |
| 2 | 2.5 | −0.019 / 0.032 / 0.443 | +0.009 / 0.023 / 0.397 |

With the target met, the mean error shrinks steadily towards zero. The old error passes through zero
and changes sign. At 10-day reports the end pressure really is further from refined Flow, by about
0.11 and 0.14 bar. Flow's own 10-day run is 0.063 and 0.186 bar from its 2.5-day run there.
Cumulative oil and gas at 10-day reports improve on both cases. The 30-day decks are in the
oscillating range described under #321, so their single values move either way. No band changed.

**What this does not establish.** There is no Flow comparison of an injector crossing to its ceiling
during a run; no scorecard deck does so. The regression cases are one to six cells long. Coarse
report steps still carry IMPES's explicit-transport error, and crossflow between completions stays
shut.

### #321 — IMPES face flows that reverse within a substep

Transport chose the upwind cell of each face from the potential at the start of the substep, then
multiplied that cell's mobility by the potential difference at the solved pressure. When the face
reversed in between, a phase left one cell with the other cell's mobility. A cell at residual oil
lost oil it could not move, and once its oil mass went negative the flash clamped it to zero,
which created oil. Water and free gas had the same defect.

Each phase now takes its mobility and FVF from the cell it leaves at the solved pressure. The flux
is then continuous through a reversal. The volume-balance correction gives a reversed face the
coupling transport used, so the pressure solve, the correction and transport keep the same fluxes
and the #63 inventory closure holds. The limits, tolerances and retry budget are unchanged.

The replay in [#321](https://github.com/sergeyfarin/ressim/issues/321) is a 3 × 3 × 2 model with
residual oil 0.1 and 229.09 Sm³ of oil in place. The oil error is the engine's own balance:

| Producer schedule | Lowest So, `982d62f7` | Oil error (Sm³) | Lowest So, `43768f8e` | Oil error (Sm³) |
|---|---:|---:|---:|---:|
| 500 m³/day steady, 10 days | 0.10477 | 0.0000 | 0.10477 | 0.0000 |
| 10 and 600 m³/day alternating every 0.02 d, 10 days | 0.00000 | 2.6705 | 0.10651 | 0.0000 |
| same, 50 days | 0.00000 | 89.5395 | 0.10137 | 0.0000 |

The gated regressions check:

- `physics_flow_reversal_impes_two_phase_*` and `physics_flow_reversal_impes_three_phase_*`: the
  alternating schedule, without and with 10 % free gas. `So` stays at or above 0.1 − 1e-6 after
  every report, and independent water, oil and gas inventories close to 1e-6 of the initial
  inventory. The old engine drains a cell below residual at day 2.68 and day 10.42.
- `a_reversed_face_takes_nothing_from_a_cell_where_the_phase_is_immobile`: water, oil and gas in
  both phase modes, with the face reversing in either direction.
- `volume_balance_converges_when_a_face_reverses_to_a_much_larger_mobility`: fails when the
  correction keeps the couplings of the first direction.

Runs without a reversal are unchanged: steady line drives with and without gas or capillary
pressure and a five-spot give identical pressures, saturations and rates. A three-layer gravity
case that starts out of hydrostatic equilibrium has reversals, and moves by up to 3.3e-7 in
saturation and 1.2e-5 bar.

#### Scorecard changes

IMPES on the 27 cross-solver decks, `43768f8e` against `d2122337`:

- Eight decks are identical in every report: the three `bo-1d` and four `dep-pvt` columns and
  `go-1d-50`. Seven more move by less than 1e-6 bar.
- `spe1-10x10x3` moves out of its band: the final pressure error against Flow goes from 1.124 to
  3.386 bar. Its final gas saturation error also gets worse, from 0.0094 to 0.0127, inside its
  band. `spe1-case2-10x10x3` improves from 0.662 to 0.398 bar, and its final gas saturation error
  from 0.0188 to 0.0096. Cumulative errors go both ways, all inside their bands:

  | Cumulative error against Flow | Case 1 `d2122337` | Case 1 `43768f8e` | Case 2 `d2122337` | Case 2 `43768f8e` |
  |---|---:|---:|---:|---:|
  | Oil produced | 0.103 % | 0.003 % | 0.064 % | 0.042 % |
  | Gas produced | 0.224 % | 0.132 % | 0.286 % | 0.411 % |
  | Gas injected | 0.263 % | 0.273 % | 0.304 % | 0.295 % |

- On the other ten the final pressure moves by at most 0.007 bar and the final water
  saturation by at most 4.1e-4. The largest transient is in `wf-capillary`: 0.24 bar and 0.039 in
  one cell, with 764 substeps instead of 785.

The SPE1 change is a time-step oscillation that lands on another phase, not a different answer.
At 30-day reports IMPES swings from report to report near the end of the run: over the last ten
reports the maximum cell error against FIM is 1.1 to 3.5 bar before the fix and 2.5 to 4.0 after
it. The oscillation disappears with shorter reports, and both engines reach the same result. The
reference is IMPES at 2.5 days, where the two differ by at most 0.008 bar. The mean averages each
30-day checkpoint's maximum absolute cell pressure error.

| IMPES report spacing (days) | `d2122337` mean / final (bar) | `43768f8e` mean / final (bar) |
|---:|---:|---:|
| 30 | 2.152 / 1.222 | 2.535 / 3.288 |
| 10 | 0.549 / 0.128 | 0.551 / 0.128 |
| 5 | 0.215 / 0.040 | 0.215 / 0.040 |

The oscillation shows no clear change in size. Which engine looks better depends on the spacings
and on the part of the run that is averaged. The table takes each report's largest cell pressure
error against the 2.5-day run of `43768f8e`, interpolated linearly in time, then averages over
reports and over spacings with equal weight. Reports after 3,600 days are left out, so the final
error is that of the last report at or before 3,600 days.

| Mean error (bar), `d2122337` / `43768f8e` | Final report | Whole run | Last 600 days |
|---|---:|---:|---:|
| Set A | 0.83 / 0.86 | 2.18 / 2.11 | 0.97 / 1.14 |
| Set B | 1.11 / 0.93 | 2.14 / 2.23 | 1.08 / 1.28 |

Set A is 20, 22.5, 24, 25, 30, 36, 37.5, 40 and 45 days; all nine end exactly at 3,600 days. Set B
is 20, 22.5, 25, 27.5, 30, 32.5, 35, 40 and 45 days; three of them do not. In each column of each
set, the fix gives the larger error at four to six of the nine spacings.

The scorecard records the 30-day value. Since [#326](https://github.com/sergeyfarin/ressim/issues/326)
the end state is judged at 10-day reports instead, as the next section describes. Repeat with
`OPM_SMALL_CASE=spe1-10x10x3 OPM_SMALL_SOLVER=impes OPM_SMALL_REPORT_DT=<spacing>` and
`tests::opm_small_direct::opm_small_direct_run_ressim` in release.

**What this does not establish.** The cases are small, and there is no Flow comparison of an
alternating schedule. A substep can still take more *mobile* gas than a cell holds, with no
reversal, because the saturation-change limit can exceed the gas present.
[#324](https://github.com/sergeyfarin/ressim/issues/324)

### #326 — the SPE1 IMPES end state is judged at 10-day reports (2027-01-01)

**Problem.** The cross-solver gate compared `final.p`, the largest cell pressure error against Flow
at the last report, on SPE1 at 30-day reports. IMPES swings there from report to report, so the
value depends on where the swing stands at day 3,600. The #321 fix took Case 1 from 1.124 to
3.386 bar without moving the answer at short reports. With 3.386 bar recorded, the band would have
accepted 4.28 bar.

**Change.** Two decks repeat the SPE1 pair at 360 × 10 d reports: `spe1-10x10x3-dt10` and
`spe1-case2-10x10x3-dt10`. The gate bands `final.p` and `final.sg` of IMPES there. On the 30-day decks
it records and prints those two metrics but no longer bands them (`END_STATE_JUDGED_BY` in
`tools/opm_flow/compare_small_direct.py`). No value in `BANDS` changed. All other metrics of the
30-day IMPES rows, and all FIM rows, are banded as before.

**Why this is a better judge.** IMPES errors against Flow 2026.10 on the same deck, before
(`d2122337`) and after (`e708abf9`) the #321 fix:

| Metric | Case | 30 d, before → after | 10 d, before → after | 10-day limit from "before" |
|---|---|---:|---:|---:|
| `final.p` (bar) | 1 | 1.124 → 3.386 | 0.0774 → 0.0780 | 0.147 |
| `final.p` (bar) | 2 | 0.662 → 0.398 | 0.0942 → 0.0969 | 0.168 |
| `final.sg` | 1 | 0.0094 → 0.0127 | 0.00415 → 0.00413 | 0.0072 |
| `final.sg` | 2 | 0.0188 → 0.0096 | 0.00720 → 0.00645 | 0.0110 |

At 10 days every metric of both IMPES rows stays inside its band across the fix, not only these
two. The error is also smooth in time: over the last ten reports Case 1 goes from 0.068 to
0.078 bar and Case 2 from 0.067 to 0.097 bar on `e708abf9`.

**What this does not establish.** Ten days is not a converged time step. The worst error over the
run is still 14 bar in Case 1 (day 750) and 21 bar in Case 2 (day 1,330). It is banded as the
worst-over-reports `p`. The 30-day oscillation itself is unchanged.

Repeat the 30-day and 10-day rows with
`bash scripts/validate-cross-solver.sh --case spe1-10x10x3 --case spe1-10x10x3-dt10 --case
spe1-case2-10x10x3 --case spe1-case2-10x10x3-dt10`. `d2122337` has no 10-day deck: there, run the
30-day case with `OPM_SMALL_REPORT_DT=10` and compare it with the 10-day deck's Flow run.

## #219 — the #216 ladder with FIM honouring the stability limits (2026-12-13)

**Question.** #216 found FIM wrong near a rate-to-BHP switch because it ignored all three user
stability limits: its first trial was `min(report step, 0.25 d)`, and only a Newton failure
shortened it. The owner's decision on #219 was to honour the limits from the first accepted
step and to validate accuracy at fixed report times. This reruns the #216 ladder unchanged
(same targets, the same five levels with their per-level limits, the same oracle) on the #219
engine. Rerun 2026-12-14 after the PR #224 review, judged by the merged #221 judge.

**What changed in the engine.** A converged FIM trial is rejected when it exceeds the user's
limit on any of three changes: the largest cell saturation change of any phase (water, gas, or
oil, which moves by −(ΔS_w + ΔS_g)), the largest cell pressure change, or the per-well relative
rate change |Δq|/(|q_old|+1), which is IMPES's measure. The rejected trial is retried at
`0.9 × limit/change` of its length, clamped to [0.1, 0.9]. Two consecutive rejections by the
same limit measure the change's exponent in dt. If it is below 0.5, the retry extrapolates on
it, floored at 0.1, which is IMPES's rule from #10. The last of the 32 retries in a substep is
at the 1e-6 d minimum step. A step accepted past a limit is therefore always the minimum step,
and it raises a solver warning. The next step's growth is capped the same way. Each rejection
is a `step-limit` retry rung. The FIM registry row is `FIM-TIME-007`.

The exponent rule, the minimum-step fallback and the oil term came from the Codex review of PR
#224. Before them, a change that barely shrinks with dt beat the linear retry: a cell relaxing
to its BHP accepted 1.0056 bar against a 1 bar cap after 32 retries, with no warning. Also, a
0.02 saturation cap let S_o move 0.0238 while S_w and S_g each stayed inside it.

**Reproduce.** The #216 command list, on this branch after `master` at `6634f95b` was merged in
(#221's judge):

```bash
bash scripts/build-wasm.sh
cargo build --manifest-path Cargo.toml -p ressim-py --release
python3 tools/blackoil_control_switch/oracle.py tools/blackoil_control_switch/ladder.json
node tools/blackoil_control_switch/run_worker.mjs
python3 tools/blackoil_control_switch/run_native.py
python3 tools/blackoil_control_switch/judge.py --markdown tools/blackoil_control_switch/records/table.md
python3 tools/blackoil_control_switch/check_judge.py
```

Native still equals the production worker bit for bit on every report step of all 60 runs.
`check_judge.py` still refuses every tampered record. The IMPES rows are identical to #216's.

**Every accepted FIM step is within all three limits on every level.** The table gives the
largest change on any accepted step as a fraction of that level's limit. The rate fraction
starts from the second step, because the rate history has no start rate. Before #219,
`overdeliver` at L4 took a 9.81 bar first step against a 4.69 bar limit.

| Target | L0 | L1 | L2 | L3 | L4 | First step at L4 |
|---|---|---|---|---|---|---|
| `mid` | p 0.06, q 0.03 | p 0.11, q 0.05 | p 0.23, q 0.06 | p 0.23, q 0.22 | p 0.23, q 0.41 | 0.062 d, 1.06 bar |
| `early` | p 0.07, q 0.18 | p 0.15, q 0.37 | p 0.29, q 0.74 | p 0.89, q 0.98 | p 0.90, q 0.96 | 0.021 d, 4.18 bar |
| `q209` | p 0.08, q 0.46 | p 0.16, q 0.93 | p 0.32, q 0.80 | p 0.77, q 0.80 | p 0.99, q 0.96 | 0.0069 d, 4.64 bar |
| `overdeliver` | p 0.08, q 0.72 | p 0.08, q 0.83 | p 0.08, q 0.88 | p 0.10, q 0.90 | p 0.11, q 0.90 | 6.3e-5 d, 0.50 bar |

Saturation moves by at most 0.01 of its limit anywhere. `stay` and `zero` move nothing near a
limit.

**FIM rows, #216 → #219.** Errors are relative, at L4. The interval rate is the average over a
report interval. The instantaneous rate is the end-of-step rate as a fraction of the target.

| Target | Verdict | Cum oil / cum water | Interval rate | Instantaneous rate | Bands met | Refinement (referee) | Work at L4 |
|---|---|---|---|---|---|---|---|
| `stay` | supported → supported | unchanged, 6.2e-6 / 9.3e-6 | 6.5e-6 | 5.2e-7 | every level | 24/24 | unchanged, 32 substeps |
| `mid` | contradicted → contradicted | unchanged, 1.5e-4 / 1.6e-4 | 2.0e-3 | 1.1e-1 | L0, L3 | 11/24 | 34 → 34 substeps |
| `early` | contradicted → contradicted on refinement only | 3.7e-3 / 3.7e-3 → 2.6e-5 / 1.0e-4 | 3.7e-3 → 2.6e-5 | 1.2e-1 → 1.4e-3 | L3–L4 (was L3) | 15/24 → 16/24 | 36 → 45 substeps, 176 → 192 Newton |
| `q209` | contradicted → contradicted on refinement only | 1.9e-2 / 1.9e-2 → 1.5e-5 / 7.0e-5 | 1.9e-2 → 1.5e-5 | 1.9e-1 → 7.4e-6 | every level (was L0–L3) | 7/24 → 16/24 | 32 → 56 substeps, 105 → 194 Newton |
| `overdeliver` | contradicted → **supported** | 1.9e-2 / 1.9e-2 → 4.2e-7 / 1.9e-6 | 1.9e-2 → 2.1e-7 | 9.5e-3 → 8.8e-8 | every level (was L0–L1) | 11/24 → 24/24 | 32 → 98 substeps, 96 → 303 Newton |
| `zero` | supported → supported | 0 | 0 | 0 | every level | 24/24 | unchanged |

Findings:

1. **Shortening the report step now helps.** For `q209`, the error in the interval holding the
   switch falls with the report step: 1.6e-4, 1.6e-4, 5.0e-5, 2.2e-5 and 1.5e-5 from L0 to L4.
   Before #219 it rose from 2.2e-4 at L3 to 1.9e-2 at L4. `overdeliver` falls from 1.7e-5 to
   2.1e-7 over the same levels.
2. **At L4, `q209` and `early` fail only the referee's monotone rule, on errors near 1e-5.**
   The verdict judges bands at the finest level only. `q209` meets its bands at every level;
   `early` meets them at L3–L4 and misses them at L0–L2, with a 1.6e-3 cumulative error. For
   `q209`, cumulative oil from 0.25 d on is off by a few 1e-7 Sm³ at L2–L4, which is 5e-5 to
   1.5e-5 relative. The magnitude contracts, but the values straddle the oracle, so Richardson
   extrapolation is not defined and the referee fails those 8 values. `early` fails the same way
   on cumulative water at L3–L4 (1.3e-4 → 6.5e-5 after the switch).

   PR #224 first held `early` supported, as the Codex rerun with this judge on `faa616b7`
   confirmed. The exponent rule above changed its path. At the switch, two rate-limit rejections
   measure a sublinear response: Δq was 0.203 of q_old + 1 at 0.0151 d and still 0.126 at
   0.0031 d, an exponent of 0.30. The retry then cuts to 0.000314 d. That step is shorter than
   the limit needs. Every L4 error went down (cumulative oil
   3.5e-5 → 2.6e-5, instantaneous rate 1.7e-3 → 1.4e-3), but the sign of the 1e-5 residual
   flipped between levels. At L4 this is the shape of the IMPES BHP-from-start row in #216:
   contradicted on refinement with the bands met. Unlike that row, `early` misses its bands at
   the three loosest levels.
3. **`mid` is untouched, because no limit sees its switch.** Its target is 0.025 m³/day. The
   rate measure's +1 m³/day floor, inherited from IMPES, makes a 0.025 m³/day change register as
   at most 0.025 of q_old + 1. The rate limit therefore stays below half its value even at L4
   (0.41). Pressure falls slowly through the switch (0.23 of the limit). Its error is still one
   backward-Euler step that crosses the switch: 2.0e-3 on the interval rate and 11 % of the
   target on the instantaneous rate at L4 (#222).
4. **`early` at L0–L2 still carries its 1.6e-3 cumulative oil error to 2 d.** At those levels
   the limits are loose (rate fraction 0.75 to 0.19), so the step that crosses the switch is
   still long. The error goes once L3's and L4's limits bind.
5. **Sensitivities near the switch, by #221's judge.** For `early` → `q209`, the switch times
   differ by −0.03477 d against the oracle's −0.03454 d, with a Richardson error of 2.2e-5 d:
   resolved. Before #219 the same judge finds that pair not estimable. An earlier version of
   this section quoted a 0.065 d error for it, taken from a diverging sequence. For `q209` →
   `overdeliver`, FIM gives −0.01361 d against −0.0136 d, but the sequence does not contract
   monotonically, so its error is not estimable. For `mid` → `early`, FIM gives −0.5759 d
   against −0.5427 d, with a Richardson error of 0.0002 d. That resolves FIM's own sensitivity,
   but it does not close the 0.033 d gap to the oracle, which is `mid`'s switch error from
   finding 3.
6. **The cost is the limits' cost.** At L4, `early` takes 45 substeps instead of 36, `q209` 56
   instead of 32 and `overdeliver` 98 instead of 32. Accepted steps grow to at most 0.9 of the
   binding limit. Rejected trials are reported as `step-limit` retry rungs, within the 3 to 7
   retries these runs report at L4.

### Disposition for this study, updated

| Workflow | #216 verdict | #219 verdict | Recommendation |
|---|---|---|---|
| FIM, producer that stays on rate | supported | supported | **Keep** |
| FIM, start on BHP (`overdeliver`) | contradicted | supported | **Keep.** Error ≤ 1.7e-5 at every level and contracting |
| FIM, switch whose rate change the limits see (`early`, `q209`) | contradicted | contradicted on refinement only, on the sign of a ~1e-5 residual; `q209` meets every band at every level, `early` at L3–L4 | **Keep if the owner accepts the oracle error as the criterion here**, as for the IMPES BHP-from-start row. At loose limits (L0–L2), `early` keeps a 1.6e-3 cumulative error |
| FIM, switch on a well far below 1 m³/day (`mid`) | contradicted | contradicted, unchanged | **Restrict** as in #216: the interval holding the switch can be off by 2.0e-3 on the interval rate and 11 % of the target on the instantaneous rate. The rate measure's +1 m³/day floor is #222 |

#219 stays open: `q209`, `early` and `mid` do not pass the referee.

**What this does not establish.** Everything #216 left out still applies. The limits are tested
here only at the ladder's own values, which halve with the report step. A user who keeps the
default limits (0.1, 75 bar, 0.75) while shortening the report step gets #216's L0 limits at
every spacing.

## #217 — layered waterflood kv/kh sensitivity against Flow (2026-12-15)

Slice B of the #212 sensitivity audit. **Question:** does ResSim's response to vertical
permeability in a layered waterflood (completion allocation, BHP, breakthrough, water cut,
recovery) agree with OPM Flow's under grid and timestep refinement, on IMPES and on FIM, and does
the base grid run through the production worker?

**Answer, as far as this ladder can give one.** On #217's original ladder, the same-grid
comparison finds one contradiction (IMPES, bottom-layer producer share, 0.1 → 1, on 192 × 1 × 20).
The layers-only ladder finds three contradictions on 48 × 1 × 20 and four on 48 × 1 × 40, all in
producer allocations for layers L1 or L4. The recovery change from kv/kh 0.1 to 1 resolves and
agrees on the base grid. #217's ladder moves the wells as well as refining the cells (*The case*).
The owner chose a ladder that splits only the layers (#235 decisions 4 and 3). With 10, 20 and 40 layers,
Flow's reference starts to contract (*Forty-layer level*). The recovery change from kv/kh 0.1 to
1 then resolves on both solvers, and its extrapolations are within 1.4 % (FIM) and 4.2 % (IMPES)
of Flow's. In all, 15 changes per solver are supported at 40 layers and none is
contradicted. Spatial convergence holds for those changes, in z, on this case. The others stay
inconclusive, mostly because Flow's own sequence does not contract. Under the bands the owner
approved on #235, every kv/kh row is inconclusive on every ladder: none is supported as a whole and
none is contradicted. On 10/20/40 layers one ResSim sequence per solver, both at kv/kh 0.01, does
not contract where Flow's does (FIM `prod_L2`, IMPES water cut) (*Re-judged under the approved
bands*). Relative to each simulator's extrapolation, the 5-layer grid
overstates the recovery change by about 81 % in Flow, 83 % in FIM and 89 % in IMPES (#238).

**Revision and environment.** ResSim records built from `b455c80d` (the study drivers; the engine
is canonical master `5297cfa7` plus test-only completion reporting under `#[cfg(test)]`). Judged at
`8ea33066`, after the PR #236 review changed the judge (*Review of the first judgement*, below);
neither changes engine code. OPM Flow 2026.10 (`/usr/bin/flow`). Node v24.22.1 driving the
shipped wasm through `src/lib/workers/sim.worker.ts`. Linux 7.0, rustc 1.100.1, single-threaded Flow
(`--threads-per-process=1`).

**Current judgement.** The verdicts below are `judge.py`'s at `b45ba5f2`, under the approved bands,
on records regenerated from `ec3004fc` with OPM Flow 2026.10 (*Re-judged under the approved
bands*). Measured values and wall times are the original runs'.

**Replay after re-review.** The judge at `5fd2ec63` reproduced every row, finest-level sensitivity
and same-grid verdict across the original, 5/10/20-layer and 5/10/20/40-layer studies. The
tables retain their original measurement revisions. The replay used
`judge.py --out <study-dir> --legacy-ressim-revision <build-revision>` with `b455c80d`,
`1f1622d4` and `dc11b2ee`, respectively. The 5/10/20 replay used the ladder file from
`1f1622d4`, and the 5/10/20/40 replay used the current layers-only ladder.

```bash
python3 tools/layered_kvkh_audit/run_study.py --out "$OUT" --jobs 7   # decks, Flow, IMPES, FIM: 108 runs
python3 tools/layered_kvkh_audit/prereq.py --out "$OUT"
python3 tools/layered_kvkh_audit/judge.py --out "$OUT" --markdown "$OUT/table.md" --json "$OUT/judged.json"
python3 tools/opm_flow/grid_refinement_referee.py --ladder layered-kvkh --ressim-dir "$OUT/ressim" --kvkh 0.1 --ts 2 --solvers fim impes
bash scripts/build-wasm.sh && node tools/layered_kvkh_audit/run_worker.mjs "$OUT/worker.json"
```

Flow ran 36 runs in 99 s; ResSim 72 runs in 43 min on 7 cores, the 192 × 1 × 20 FIM runs at the
finest timestep taking 21–24 min each. Every run reached the 150 d horizon.

**Baseline before the change** (canonical master `5297cfa7`,
`bash scripts/validate-cross-solver.sh --case sweep-vertical`): Flow 301 steps, 615 Newton; FIM
419 substeps, FOPT 0.07 %, FWPT 0.60 %, FWIT 0.38 %; IMPES 541 substeps, FOPT 0.38 %, FWPT 1.51 %,
FWIT 1.04 %; check OK.

### The case

`Waterflood::layered_section(1.0)` (`src/lib/ressim/src/tests/layered_kvkh_audit.rs`), the
`sweep_vertical` section with three changes that make kv/kh matter: gravity on, a hydrostatic
initial state (300 bar at the top, 0 m), and the injector on a reservoir-volume rate instead of
BHP. Both wells are perforated in every layer and quote BHP at 2 m (the top layer's centre on the
base grid); the producer is on 100 bar BHP. kv/kh is applied to every layer with kx fixed. The
grid levels split every layer into r equal sublayers and every column into r: r = 1, 2, 4 gives
48 × 1 × 5, 96 × 1 × 10 and 192 × 1 × 20 (pore volume 19 200 m³ on each), #217's ladder.

**The ladder moves the wells.** Layer boundaries, completion intervals and the 2 m datum stay
put, but the wells stay in the first and last columns. Their cell centres therefore move from 5
and 475 m to 2.5 and 477.5 m, then to 1.25 and 478.75 m, and the Peaceman radius moves with the
cell. Under a ratio of 2 no uniform refinement keeps a cell centre fixed, so #217's ladder cannot
hold end-column wells in place. The grid axis is therefore a refinement towards wells on the
boundary faces, not a refinement of this case. This does not affect any comparison made on one
grid level, where Flow solves the same deck. It does affect every grid-axis Richardson estimate
below, ResSim's and Flow's alike (found in the PR #236 review). Two ladders would keep the wells
in place, both an owner decision in #235:
- refine z only (48 × 1 × 5, 10, 20), which is cheap and is the direction kv/kh acts in;
- an odd ratio, 1, 3, 9, at 432 × 1 × 45 for the finest level, which takes hours per run.

The owner chose the first; its results are in *Layers-only ladder*, below.

The timestep levels halve the report-step limits
(`max_sat_change`, `max_pressure_change`) and take 2^ts substeps per 0.5 d report; Flow's
levels cap its step at none, 0.25 and 0.125 d. 300 reports of 0.5 d, to 150 d.

Two inputs were fixed before the sweep, from the base run (kv/kh 0.1, r = 1), and recorded with
their basis in `tools/layered_kvkh_audit/ladder.json`:

- **Injection rate 100 rm³/day.** With the injector on its 500 bar limit instead, Flow's
  smallest injection rate over the run is 152.48 Sm³/day (3.5 d) and FIM's 153.14 (2.5 d); 100 is
  two thirds of that. The largest injector BHP in any run is 366.6 bar, so the limit never binds.
- **Fixed time 120 d** for water cut, recovery and the allocations: breakthrough is at 65.5 d on
  the base run.

### Prerequisite check

`prereq.py` compares what ResSim builds with what Flow builds from the same deck: INIT `DEPTH`,
`TRANX`, `TRANZ`, the summary `CTFAC` per connection, and Flow's own hydrostatic equilibrium (a
separate deck with `EQUIL` at 300 bar, 0 m, written beside each study deck) at report step 0.
The native prerequisite record carries its build revision, binary hash and both deck hashes.
Missing or mismatched provenance fails the comparison. Numerical differences above
`--tolerance` are flagged in the report for interpretation.

| Point | Quantity | Values | Flow / ResSim (median) | Largest relative difference | Largest absolute difference |
|---|---|---:|---:|---:|---:|
| kv/kh 0.001 and 1, r = 1 | cell-centre depth | 5 | 1 | 0 | — |
| kv/kh 0.001 and 1, r = 1 | x transmissibility | 235 | 1.0000033 | 3.35e-6 | — |
| kv/kh 0.001 and 1, r = 1 | z transmissibility | 192 | 1.0000033 | 3.35e-6 | — |
| kv/kh 0.001 and 1, r = 1 | injector and producer connection factors | 5 each | 1.0000033 | 3.34e-6 | — |
| kv/kh 0.001 and 1, r = 1 | initial pressure against Flow's `EQUIL` | 240 | — | 4.95e-8 | 1.49e-5 bar |
| kv/kh 0.001 and 1, r = 1 | initial S_w against Flow's `EQUIL` | 240 | — | 1.49e-8 | 1.49e-9 |

Every transmissibility and connection factor differs by the same factor, 1.0000033: ResSim's
metric Darcy constant (8.5269888e-3) is 3.3 ppm below Flow's (8.5270173e-3). That is explained
and too small to move any observable here, so the sweep went ahead; it is #232.

### Observables and bands

Per run, from per-completion rates recorded at every accepted step (test-only reporting; the
production build is unchanged): `rf` (oil recovery at 120 d), `wct` (producer water cut at
120 d), `t_bt` (when water cut reaches 0.01, interpolated between reports), `bhp_inj` (injector
BHP at 120 d), and each layer's share of the producer's liquid and of the injector's water
over 0–120 d (`prod_L0`–`L4`,
`inj_L0`–`L4`, from cumulative completion volumes; layer k sums its sublayers). Instantaneous
allocations are recorded as a diagnostic only. Run checks: horizon reached, allocations summing
to the well total, phase-inventory closure, injector below its limit.

The bands were **approved** by the owner on 2026-12-22 (#235; `bands_basis` in the ladder files).
The first three are #217's text except where marked:
- ResSim's change between neighbouring kv/kh values has Flow's sign, and differs from it by at
  most max(10 % of Flow's change, 2 × the combined numerical error);
- allocations sum to the well total within 1e-9 relative; closure within 1e-6 of pore volume on
  IMPES and, *as an exception for this study only*, 2e-5 on FIM. That is a round value just above
  the worst closure on these runs of FIM (1.3e-5) and of Flow itself (1.5e-5), so it asks no more of
  FIM than the reference delivers. It says nothing about how well FIM conserves mass, and is to be
  revisited when #233 is resolved;
- a zero change or a change smaller than 2 × its Richardson error is *unresolved*;
- *added:* a band as wide as Flow's change or wider supports nothing, because a ResSim that hardly
  responds would also fall inside it. Such a change is inconclusive;
- *added:* a refinement noise floor of 2e-5 on fractions, 0.05 d on breakthrough and 0.05 bar on
  BHP. A ResSim sequence that does not contract, with its full spread over the three levels below
  the floor, is labelled noise. It still has no error estimate, so it never supports a change.

How `judge.py` applies them, as revised after the PR #236 review:
- **Changes.** A change between neighbouring kv/kh values is judged as its own sequence: the
  signed change on each refinement grid level (at ts = 2) and on each timestep level at the
  finest grid. Its error is
  the grid plus the timestep Richardson estimate of those sequences, by the referee's rule
  (`grid_refinement_referee.richardson`: monotone, the finer difference at most 0.8 of the
  coarser).
- **Not estimable.** If any of the four sequences (ResSim's or Flow's, on either axis) fails that
  rule, the change has no estimate and is inconclusive, as in #216's judge.
- **Resolution.** A zero or unresolved Flow change is inconclusive. When Flow's change resolves,
  a gap outside the combined band is contradicted. Inside the band, a zero or unresolved
  ResSim change is inconclusive and a resolved change must have Flow's sign.
- **Point values** carry the same estimate, or *n/e* when not estimable.
- **Refinement verdicts.** A ResSim observable whose sequence does not contract has no error
  estimate, so the row is inconclusive. It is a missing measurement, not a disagreement with Flow.
  Where Flow's sequence does contract and ResSim's spread is above the noise floor, the observable
  is listed as *ResSim not converged where Flow is*.
- **Flow records** are refused unless their stamped deck hash, time-step cap and point match the
  study, and all come from one Flow.
- **ResSim records** carry the revision, the test-binary hash and the deck hash generated by that
  binary. The judge checks the point and deck and requires one build across the records. The
  archived runs in this section predate these stamps. To replay them, pass
  `--legacy-ressim-revision` with the build revision recorded for that ladder. The output marks
  the caller-supplied revision as unverified. A run that stops before its first report still
  records the achieved time and terminal reason.

**Disclosed:** every rule here beyond #217's text was set after results were seen. The change rule
replaced a |fine − medium| fallback that the review showed could certify a change whose own
sequence diverges. The FIM closure exception, the noise floor and the band-width cap came after the
full study. So did the refinement verdict: until the PR #253 review, a ResSim sequence that failed
where Flow's passed made the row *contradicted*. The owner changed that to inconclusive on
2026-12-22.

### Flow's own refinement

| kv/kh | Grid, worst ratio | Timestep, worst ratio | Sequences failing the 0.8 rule | Flow steps r1·ts0 / r4·ts2 |
|---:|---:|---:|---|---:|
| 0.001 | 9.84 | 1.40 | `rf` ts; `wct`, `bhp_inj`, `prod_L0`, `L1`, `L3`, `L4`, `inj_L0`, `L1`, `L3`, `L4` grid | 301 / 1201 |
| 0.01 | 1.50 | 2.31 | `rf`, `wct`, `t_bt`, `inj_L2` ts; `wct`, `bhp_inj`, `prod_L0`, `L1`, `inj_L1`, `L4` grid | 301 / 1201 |
| 0.1 | 1.15 | 10.83 | `rf`, `wct`, `t_bt`, `inj_L0`, `L1`, `L3`, `L4` ts; `bhp_inj`, `prod_L2`, `L3` grid | 301 / 1201 |
| 1 | 47.32 | 31.38 | 18 of 28 sequences | 301 / 1201 |

The reference is not in its asymptotic range on this ladder. The injector BHP fails on the grid
at every kv/kh. The moving well (*The case*) does not explain that: the injector BHP fails on
the layers-only ladder too, where the wells stay put (*Layers-only ladder*). That leaves
pre-asymptotic refinement. Most kv/kh changes below are not estimable for the same reason, on Flow
as much as on ResSim.

### Results

**Evidence table**, one row per kv/kh × solver. All 9 runs of every row reached 150 of 150 d
with terminal status `complete` and no solver warning; allocation sums are exact (0) and the
injector's largest BHP is 366.0–366.6 bar on every row, so neither appears below. Contraction
ratios are the worst over the 14 banded observables (above 0.8 or non-monotone fails).
Sensitivity counts the changes to the neighbouring kv/kh values judged against Flow's.

| kv/kh | Solver | Substeps r1·ts0 / r4·ts2 | Grid ratio, worst | Timestep ratio, worst | Sensitivity vs Flow: supported / inconclusive / contradicted | Worst closure (PV) | Verdict | Not supported because |
|---:|---|---:|---:|---:|---|---:|---|---|
| 0.001 | FIM | 436 / 5401 | 94.3 | 0.52 | 5 / 9 / 0 | 1.3e-5 | **inconclusive** | missing measurement: 9 of 14 changes not estimable, unresolved or with a band as wide as Flow's change |
| 0.01 | FIM | 418 / 4388 | 1.52 | 0.73 | 6 / 22 / 0 | 2.7e-6 | **inconclusive** | missing measurement: 22 of 28 changes, for the same reasons |
| 0.1 | FIM | 393 / 4173 | 2.69 | 0.83 | 1 / 27 / 0 | 3.1e-6 | **inconclusive** | missing measurement: 27 of 28 changes; `wct`, `prod_L0` grid sequences do not contract where Flow's do |
| 1 | FIM | 355 / 4155 | 11.1 | 1.98 | 0 / 14 / 0 | 4.3e-6 | **inconclusive** | missing measurement: all 14 changes; `t_bt`, `prod_L3` timestep sequences are below the noise floor |
| 0.001 | IMPES | 537 / 6174 | 11.8 | 8.72 | 5 / 9 / 0 | 5.2e-13 | **inconclusive** | missing measurement: 9 of 14 changes; `t_bt`, `prod_L0` timestep sequences are below the noise floor |
| 0.01 | IMPES | 523 / 5222 | 1.58 | 3.83 | 6 / 22 / 0 | 5.2e-13 | **inconclusive** | missing measurement: 22 of 28 changes |
| 0.1 | IMPES | 515 / 4869 | 2.79 | 8.84 | 1 / 27 / 0 | 5.2e-13 | **inconclusive** | missing measurement: 27 of 28 changes; `wct` grid and `prod_L0`, `prod_L2` timestep sequences do not contract where Flow's do |
| 1 | IMPES | 520 / 4630 | 13.1 | 5.64 | 0 / 14 / 0 | 4.7e-13 | **inconclusive** | missing measurement: all 14 changes; `t_bt`, `prod_L0`, `prod_L4` timestep sequences do not contract where Flow's do |

No run check fails and no sensitivity is contradicted. The ResSim-only refinement failures, as the
values at the three levels:

| Solver, kv/kh | Observable, axis | ResSim | Flow |
|---|---|---|---|
| FIM 0.1 | `wct`, grid | 0.708199, 0.708449, 0.707775 | 0.707948, 0.708289, 0.708455 |
| FIM 0.1 | `prod_L0`, grid | 0.369865, 0.368055, 0.366604 (ratio 0.801) | 0.36963, 0.36778, 0.366406 |
| FIM 0.1 | `inj_L2`, timestep | 0.176895, 0.176896, 0.176895 | 0.176884, 0.176901, 0.176902 |
| FIM 1 | `t_bt`, timestep | 72.957, 72.974, 72.947 d | 72.615, 72.884, 73.008 d |
| FIM 1 | `prod_L3`, timestep | 0.110765, 0.110762, 0.110764 | 0.111034, 0.110947, 0.110906 |
| IMPES 0.001 | `t_bt`, timestep | 60.605, 60.587, 60.587 d | 60.133, 60.405, 60.548 d |
| IMPES 0.001 | `prod_L0`, timestep | 0.378948, 0.378948, 0.378943 | 0.378257, 0.378564, 0.378731 |
| IMPES 0.1 | `wct`, grid | 0.708452, 0.708855, 0.707733 | 0.707948, 0.708289, 0.708455 |
| IMPES 0.1 | `prod_L0`, timestep | 0.366293, 0.366362, 0.366442 | 0.366185, 0.366354, 0.366406 |
| IMPES 0.1 | `prod_L2`, timestep | 0.178617, 0.178605, 0.178507 | 0.178184, 0.178248, 0.178291 |
| IMPES 1 | `t_bt`, timestep | 72.832, 72.812, 72.863 d | 72.615, 72.884, 73.008 d |
| IMPES 1 | `prod_L0`, timestep | 0.367864, 0.367909, 0.367971 | 0.367957, 0.367955, 0.367955 |
| IMPES 1 | `prod_L3`, timestep | 0.110784, 0.110778, 0.110772 | 0.111034, 0.110947, 0.110906 |
| IMPES 1 | `prod_L4`, timestep | 0.074790, 0.074814, 0.074836 | 0.075578, 0.075399, 0.075310 |

Six of these fourteen are below the noise floor: FIM `inj_L2`, `t_bt` and `prod_L3`, and IMPES
`t_bt` and `prod_L0` at 0.001 and `prod_L3` at 1. The other eight are the ones listed as *ResSim
not converged where Flow is*. IMPES `t_bt` at 1 misses the floor narrowly (a spread of 0.0503 d
against 0.05 d).

**Sensitivity, at the finest level.** Of the 42 neighbouring-pair changes per solver (3 pairs ×
14 observables), 6 are supported on each solver, 36 inconclusive and none contradicted. Every
grid-axis estimate here carries the moving-well caveat. Five more per solver agree within a band
that is wider than Flow's change, so they support nothing (marked † below). Recovery and water-cut changes fail the
grid contraction test on this ladder. For recovery 0.1 → 1, Flow's change on the three grids
is 0.02695, 0.02301 and 0.01850.

| Change | Observable | Flow | FIM | IMPES | FIM gap / band (%) | IMPES gap / band (%) |
|---|---|---:|---:|---:|---:|---:|
| 0.001 → 0.01 | `prod_L3` | 0.00381 | 0.00378 | 0.00377 | 0.73 / 26.5 | 0.97 / 25.7 |
| 0.001 → 0.01 | `inj_L0` | 0.00427 | 0.00418 | 0.00415 | 2.21 / 114.4 † | 2.89 / 114.2 † |
| 0.001 → 0.01 | `inj_L1` | 0.00420 | 0.00417 | 0.00416 | 0.62 / 69.1 | 0.84 / 69.2 |
| 0.001 → 0.01 | `inj_L2` | 0.00062 | 0.00065 | 0.00066 | 4.56 / 49.8 | 5.75 / 49.6 |
| 0.001 → 0.01 | `inj_L3` | −0.00350 | −0.00345 | −0.00344 | 1.34 / 74.3 | 1.76 / 74.2 |
| 0.001 → 0.01 | `inj_L4` | −0.00559 | −0.00555 | −0.00553 | 0.81 / 95.2 | 1.10 / 95.3 |
| 0.01 → 0.1 | `bhp_inj` | 1.458 bar | 1.463 bar | not estimable | 0.37 / 107.6 † | — |
| 0.01 → 0.1 | `inj_L0` | −0.00580 | −0.00588 | −0.00591 | 1.31 / 134.8 † | 1.77 / 132.2 † |
| 0.01 → 0.1 | `inj_L2` | 0.00237 | 0.00239 | 0.00240 | 1.08 / 43.8 | 1.49 / 42.2 |
| 0.01 → 0.1 | `inj_L3` | 0.00250 | 0.00254 | 0.00255 | 1.53 / 172.6 † | 2.05 / 169.9 † |
| 0.1 → 1 | `inj_L1` | −0.00258 | −0.00260 | −0.00261 | 0.71 / 174.3 † | 0.98 / 174.1 † |
| 0.1 → 1 | `t_bt` | 4.91 d | not estimable | 5.01 d | — | 1.97 / 114.0 † |

Gap and band are percentages of the magnitude of Flow's change. † marks a band wider than Flow's
change: inconclusive. The measured gaps in these 22 comparisons are at most 5.75 % of Flow's
change.

**Same grid level** (diagnostic, not a verdict): ResSim's change against Flow's on each grid level,
judged by the same rule with the timestep sequence on that level alone. Counts of the 14 banded
observables, supported / inconclusive / contradicted:

| Change | Solver | r = 1 | r = 2 | r = 4 |
|---|---|---|---|---|
| 0.001 → 0.01 | FIM | 9 / 5 / 0 | 10 / 4 / 0 | 8 / 6 / 0 |
| 0.01 → 0.1 | FIM | 10 / 4 / 0 | 7 / 7 / 0 | 7 / 7 / 0 |
| 0.1 → 1 | FIM | 11 / 3 / 0 | 8 / 6 / 0 | 9 / 5 / 0 |
| 0.001 → 0.01 | IMPES | 8 / 6 / 0 | 10 / 4 / 0 | 8 / 6 / 0 |
| 0.01 → 0.1 | IMPES | 11 / 3 / 0 | 7 / 7 / 0 | 5 / 9 / 0 |
| 0.1 → 1 | IMPES | 10 / 4 / 0 | 9 / 5 / 0 | 8 / 5 / 1 |

The first version of this section said all 14 agree on every level. That counted magnitude gaps
within band, unresolved changes included. One example: on the base grid, 0.01 → 0.1, Flow's
bottom injector layer share falls by 3.6e-6 while FIM's rises by 7.0e-6 and IMPES's by 3.2e-5,
none of them resolved. The table above counts only resolved changes as supported. On the base
grid, 0.1 → 1, recovery, water cut, injector BHP and every producer layer's share resolve and
agree on both solvers. The pair check below gates the recovery change. The resolved changes per
cell are in `judge.py`'s output.

**The one contradiction:** IMPES, the bottom layer's share of production, 0.1 → 1 on the finest
grid. ResSim's change is 5.50e-4 against Flow's 6.98e-4. Both timestep sequences contract, to
different limits: ResSim's 5.66e-4, 5.53e-4, 5.50e-4 and Flow's 6.37e-4, 6.74e-4, 6.98e-4. The
gap is 1.5e-4 against a band of 8.6e-5. FIM shows the same gap (5.42e-4), but its sequence does not
contract, so it is inconclusive. A gap of 1.5e-4 in a layer share sits inside the wellbore-density
bracket below, and the finest grid has 20 completions per well, so the one-density wellbore is the
untested candidate (#237).

**Base grid and timestep** (r = 1, ts = 0, what the browser runs), against Flow at the same level:

| kv/kh | Solver | `rf` | `wct` | `t_bt` (d) | `bhp_inj` (bar) | `prod_L0` | `prod_L4` | `inj_L0` | `inj_L4` |
|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|
| 0.001 | Flow | 0.52442 | 0.66643 | 57.805 | 313.678 | 0.38012 | 0.07086 | 0.38953 | 0.06345 |
| 0.001 | FIM | 0.52436 | 0.66384 | 58.002 | 313.445 | 0.38058 | 0.07072 | 0.38987 | 0.06329 |
| 0.001 | IMPES | 0.52481 | 0.64008 | 58.794 | 312.417 | 0.38088 | 0.07028 | 0.39047 | 0.06296 |
| 0.01 | Flow | 0.52763 | 0.70267 | 61.129 | 313.949 | 0.37416 | 0.07466 | 0.39666 | 0.05577 |
| 0.01 | FIM | 0.52752 | 0.70283 | 61.158 | 313.744 | 0.37453 | 0.07452 | 0.39690 | 0.05564 |
| 0.01 | IMPES | 0.52814 | 0.70460 | 61.946 | 312.830 | 0.37497 | 0.07402 | 0.39723 | 0.05545 |
| 0.1 | Flow | 0.53143 | 0.70671 | 65.031 | 316.350 | 0.36905 | 0.07625 | 0.39318 | 0.05570 |
| 0.1 | FIM | 0.53127 | 0.70713 | 65.044 | 316.169 | 0.36936 | 0.07601 | 0.39333 | 0.05561 |
| 0.1 | IMPES | 0.53184 | 0.70818 | 66.045 | 315.252 | 0.37016 | 0.07550 | 0.39346 | 0.05551 |
| 1 | Flow | 0.55846 | 0.68088 | 72.784 | 337.191 | 0.34747 | 0.07947 | 0.38571 | 0.05962 |
| 1 | FIM | 0.55830 | 0.68116 | 72.727 | 337.167 | 0.34758 | 0.07912 | 0.38584 | 0.05956 |
| 1 | IMPES | 0.55872 | 0.68232 | 73.761 | 336.552 | 0.34767 | 0.07868 | 0.38595 | 0.05951 |

FIM is within 0.2 d of Flow's breakthrough and 0.0005 of the allocations shown at every kv/kh. IMPES
breaks through 0.8–1 d late at this timestep; at the finest level it is within 0.25 d of Flow.

**Crossflow is material at kv/kh 0.1.** From 0.001 to 0.1 on the base grid, Flow's
breakthrough moves from 57.8 to 65.0 d and recovery at 120 d from 0.5244 to 0.5314, and FIM's
base-grid values follow Flow's within 0.2 d in breakthrough and 2e-4 in recovery (table above). With gravity
off, `sweep_crossflow`'s own ladder already shows the same at kv/kh 0.1 (35 % later breakthrough
than sealed). `sweep_vertical`'s description still calls its kv/kh 0.1 layers non-communicating:
#234.

**No crossflow in the wellbore.** The smallest connection rate in any run is 3.0e-8 m³/day of
the right sign, so FIM's crossflow clip (`raw_rate.max(0.0)` for producers) never acts.

**Wellbore density bracket.** ResSim carries a well's BHP to each completion with one mixture
density per well (`Well::head_offset_bar`); Flow uses per-segment densities from the connection
flows. To bound the effect, the producer's density was fixed at 800 and at 1000 kg/m³ (pure oil,
pure water) on the base grid and timestep, both solvers, every kv/kh:

```bash
KVKH_OUT="$OUT/bracket" KVKH_SOLVER=fim KVKH_RATE=100 KVKH_PRODUCER_DENSITY=800 \
KVKH_POINTS='0.001,1,0;0.01,1,0;0.1,1,0;1,1,0' \
  cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib \
    tests::layered_kvkh_audit::opm_layered_kvkh_run_ressim -- --ignored --exact
# and with KVKH_SOLVER=impes, and KVKH_PRODUCER_DENSITY=1000
```

The largest spread between the two is 0.0085 in a producer allocation (`prod_L0`, kv/kh 1),
1.5e-4 in `rf`, 7.4e-4 in `wct`, 0.04 d in `t_bt` and 0.095 bar in `bhp_inj`; the injector's
allocation moves by at most 6e-5 (kv/kh 0.001). On the base grid the runs sit much closer to Flow
than that (FIM's `prod_L0` within 1.1e-4 at kv/kh 1), so the one-density wellbore does not limit
agreement there. On the finest grid it is the candidate for the one same-grid contradiction above.

**Production worker.** `run_worker.mjs` drives the shipped wasm through `sim.worker.ts` with
`sweep_vertical`'s parameters plus the study's overrides (gravity, datum 0 m, rate injector,
`layerPermsZ` = kv/kh × `layerPermsX`):

| kv/kh | Solver | Achieved / requested | Terminal | Substeps (native) | Wall | Cumulatives, largest relative gap to native |
|---:|---|---|---|---:|---:|---:|
| 0.001 | FIM | 150 / 150 d | `batchComplete` | 436 (436) | 39.8 s | 1.7e-13 |
| 0.001 | IMPES | 150 / 150 d | `batchComplete` | 537 (537) | 4.3 s | 1.3e-13 |
| 0.01 | FIM | 150 / 150 d | `batchComplete` | 418 (418) | 31.7 s | 6.2e-14 |
| 0.01 | IMPES | 150 / 150 d | `batchComplete` | 523 (523) | 3.4 s | 8.4e-14 |
| 0.1 | FIM | 150 / 150 d | `batchComplete` | 393 (393) | 29.8 s | 1.9e-13 |
| 0.1 | IMPES | 150 / 150 d | `batchComplete` | 515 (515) | 4.5 s | 8.2e-14 |
| 1 | FIM | 150 / 150 d | `batchComplete` | 355 (355) | 26.5 s | 2.8e-13 |
| 1 | IMPES | 150 / 150 d | `batchComplete` | 520 (520) | 4.1 s | 2.1e-13 |

**Closure.** IMPES closes to 5e-13 of pore volume. FIM's closure reaches 1.3e-5 (kv/kh 0.001,
r = 4, ts = 0), drifting by about 1e-7 per report with one sign and shrinking with the timestep
at that kv/kh. That run first exceeds 1e-6 at the 7.5 d report (water 1.03e-6, oil 1.02e-6).
Flow's closure, measured the same way from its summary, reaches 1.5e-5 with mixed sign. FIM accepts
a step at a material-balance norm of 1e-5 (`fim/newton.rs`), Flow at 1e-7: #233. The approved FIM
band for this study, 2e-5, accepts it. The global closure is no bound on the error in recovery or
in a layer's share, because it can hide local errors that offset each other.

### Review of the first judgement

The PR #236 review (Codex, at `da34de4a`) found five problems. Each is fixed or recorded:

1. **A change could be certified with no error estimate.** The judge gave a non-contracting
   sequence the error |fine − medium| and let that error resolve a change. Judged as their own
   signed sequences, 7 of the first 10 supported FIM changes and 6 of the 10 IMPES ones fail the
   rule. They included the headline recovery change 0.1 → 1. Fixed in `9b20b301`. The supported
   changes are now different ones, 11 per solver, mostly injector allocations.
2. **The grid ladder moves the wells** (*The case*). Recorded here, and the owner chose a
   layers-only ladder that keeps them in place (#235 decision 4; *Layers-only ladder*).
3. **A failed Flow run could leave its old record in place.** The runner and the converter now
   fail and delete the record, and the judge checks each record's stamp (`aea0899d`, `9b20b301`).
   Replayed with a `flow` that exits 42: the stage exits 1, the record is gone, and the row reads
   "Flow reference incomplete".
4. **The scorecard did not gate the sensitivity.** It grades each case's final cumulatives on its
   own, so the scorecard still passed when FIM's day-120 oil was shifted by 91.8 Sm³. Fixed in
   `8ea33066` with a pair check, below.
5. **Same-grid agreement counted unresolved changes.** Fixed with item 1; see *Same grid level*.

The row verdicts did not move at that review: they were set by the run checks and refinement
rules, not by the sensitivity changes.

### Re-judged under the approved bands

The owner decided the open bands on 2026-12-22 (#235): FIM closure at 2e-5 of pore volume for this
study only, the noise floor on a sequence's full spread, and the band-width cap. After the PR #253
review the owner also decided that a sequence that does not contract is inconclusive, not
contradicted.

The original records had not been kept, so both ladders were rerun from `ec3004fc` with OPM Flow
2026.10: 108 runs (72 ResSim, 36 Flow) and 144 runs (96 ResSim, 48 Flow), all to 150 d. Judged by the
previous judge and the proposed bands, the new records gave the published row verdicts and counts
on every ladder, so each change below is the rules'.

| Ladder | Rows, before | Rows, now | Supported changes, FIM / IMPES | *ResSim not converged where Flow is* |
|---|---|---|---|---|
| #217's | 7 contradicted, 1 inconclusive | 8 inconclusive | 11 / 11 → 6 / 6 | FIM 0.1 (`wct`, `prod_L0`); IMPES 0.1 (`wct`, `prod_L0`, `prod_L2`) and 1 (`t_bt`, `prod_L0`, `prod_L4`) |
| Layers 5/10/20 | 6 contradicted, 2 inconclusive | 8 inconclusive | 13 / 13 → 11 / 11 | FIM 0.1 (`prod_L2`, `inj_L0`) and 1 (`prod_L2`); IMPES 0.01 (`wct`, `t_bt`) and 0.1 (`t_bt`) |
| Layers 10/20/40 | 4 contradicted, 4 inconclusive | 8 inconclusive | 15 / 16 → 15 / 15 | FIM 0.01 (`prod_L2`); IMPES 0.01 (`wct`) |

- **No row is supported as a whole.** Every row has changes that are not estimable.
- **No row is contradicted.** No run check fails and no finest-level sensitivity is contradicted.
  That is not agreement: the listed sequences are where ResSim's own refinement is the missing
  measurement.
- **FIM `prod_L2` at 0.01 on 10/20/40 layers** is 0.179091, 0.179099 and 0.179115 over the timestep
  levels: each step is below 2e-5, but the spread is 2.4e-5, so the floor does not cover it.
- **The same-grid counts are unchanged** on every grid, and so are the contradictions there (#237).

**Evidence kept.** `tools/layered_kvkh_audit/evidence/` holds the judge's full tables for the three
ladders, and for #217's and the 10/20/40-layer ladder its JSON: every change's sequences and
verdict, and every run's observables and checks, enough to judge again under other bands without a
rerun. The 5/10/20-layer runs are a subset of the 10/20/40-layer JSON. All records come from one
test binary, SHA-256 `fe50adcc2ff1e291719759b9955b59515c2acffaaf742e2daedb04bfa0d8540e`.

The commands are those above for #217's ladder and those of *Layers-only ladder*. The 5/10/20
tables use `ladder-z.json` with `grid_levels` cut to 1, 2, 4 and no `refinement_grid_levels`.

### Layers-only ladder (#235 decision 4)

The owner chose to refine the layers only: 48 × 1 × 5, 10, 20 (`ladder-z.json`, runs keyed
`-z<r>`). dx stays 10 m and the wells stay in columns 0 and 47, so their cell centres and
Peaceman radii are the same at every level. The kv/kh values, timestep levels, horizon, rate,
observables and bands are the first study's. Its base grid is the first study's base grid: the
r1 and z1 decks differ only in the run name, and their records are identical.

At `1f1622d4`, the three-level ladder ran as follows.

```bash
export KVKH_LADDER=$PWD/tools/layered_kvkh_audit/ladder-z.json
python3 tools/layered_kvkh_audit/run_study.py --out "$OUT_Z" --jobs 6   # 108 runs
python3 tools/layered_kvkh_audit/prereq.py --out "$OUT_Z"
python3 tools/layered_kvkh_audit/judge.py --out "$OUT_Z" --markdown "$OUT_Z/table.md" --json "$OUT_Z/judged.json"
```

ResSim records built from `1f1622d4`, judged there; OPM Flow 2026.10. Flow ran 36 runs in 72 s
and ResSim 72 runs in 6 min on 6 cores; the slowest, FIM at 48 × 1 × 20 and the finest timestep,
took about 100 s. Every run reached 150 of 150 d with no solver warning. The prerequisite check
covers z1 and z4 at kv/kh 0.001 and 1. Depths are exact and the initial state is within 1.5e-5
bar of Flow's EQUIL; every transmissibility and connection factor is the same 3.3 ppm low (#232).

**Flow's own refinement still does not contract.** Worst grid ratio 6.26, 8.29, 8.60 and 2.50 at
kv/kh 0.001, 0.01, 0.1 and 1; the injector BHP fails on the grid at three of the four. With the
wells fixed, the moving well cannot be the cause. On this ladder going from 5 to 20 layers
resolves the vertical saturation profile inside each geological layer, and the changes grow
rather than shrink. For example Flow's recovery change from 0.1 to 1 is 0.02695, 0.02355 and
0.01962 on 5, 10 and 20 layers.

**ResSim follows those sequences.** ResSim's recovery change from 0.1 to 1 at the finest timestep
is 0.02693, 0.02346 and 0.01946 on IMPES, within 1.6e-4 of Flow's at every level. The FIM share of
production from layer 2 at kv/kh 1 is 0.181309, 0.178626 and 0.174370 against Flow's 0.181275,
0.178593 and 0.174352. Neither sequence contracts, so neither change is estimable.

**Finest-level sensitivity** (each change judged as its own grid and timestep sequence):

| Change | FIM supported / inconclusive / contradicted | IMPES | Supported on both |
|---|---:|---:|---|
| 0.001 → 0.01 | 5 / 9 / 0 | 5 / 9 / 0 | `prod_L3`, `L4`, `inj_L1`, `L3`, `L4` |
| 0.01 → 0.1 | 4 / 10 / 0 | 4 / 10 / 0 | `rf`, `wct`, `inj_L0`, `L2` |
| 0.1 → 1 | 2 / 12 / 0 | 2 / 12 / 0 | `prod_L3`, `inj_L2` |

That is 11 supported changes per solver against 6 on #217's ladder, and recovery and water cut
from 0.01 to 0.1 are among them. Two more per solver agree within a band wider than Flow's change
(`prod_L2` from 0.001 to 0.01 and `inj_L3` from 0.01 to 0.1) and are inconclusive for that. Of the
other 29 inconclusive changes per solver, three in all are
inconclusive on ResSim's account alone, each a timestep sequence that does not contract:
- FIM: `bhp_inj` from 0.01 to 0.1, and `t_bt` from 0.1 to 1;
- IMPES: `t_bt` from 0.1 to 1.

Every other inconclusive change has a Flow sequence that does not contract either, or is
unresolved on both simulators.

**Same grid level** (supported / inconclusive / contradicted of the 14 banded observables):

| Change | FIM r1 | r2 | r4 | IMPES r1 | r2 | r4 |
|---|---|---|---|---|---|---|
| 0.001 → 0.01 | 9 / 5 / 0 | 11 / 3 / 0 | 12 / 2 / 0 | 8 / 6 / 0 | 11 / 3 / 0 | 12 / 2 / 0 |
| 0.01 → 0.1 | 10 / 4 / 0 | 12 / 2 / 0 | 10 / 3 / 1 | 11 / 3 / 0 | 9 / 5 / 0 | 10 / 3 / 1 |
| 0.1 → 1 | 11 / 3 / 0 | 10 / 4 / 0 | 9 / 5 / 0 | 10 / 4 / 0 | 9 / 5 / 0 | 10 / 3 / 1 |

Every contradiction is the bottom layer's share of production, `prod_L4`, on 20 layers:

| Change | Solver | ResSim | Flow | Gap | Band |
|---|---|---:|---:|---:|---:|
| 0.01 → 0.1 | FIM | 1.187e-3 | 1.326e-3 | 1.38e-4 | 1.33e-4 |
| 0.01 → 0.1 | IMPES | 1.180e-3 | 1.326e-3 | 1.45e-4 | 1.33e-4 |
| 0.1 → 1 | IMPES | 4.73e-4 | 6.71e-4 | 1.98e-4 | 7.4e-5 |

FIM's change from 0.1 to 1 has the same gap (4.57e-4, 2.14e-4) but is not estimable. This is the
gap #237 found on #217's finest grid, here on both solvers with dx unchanged. The forty-layer
level shows what it is: a gap of nearly constant absolute size on every grid, which only becomes
a contradiction where Flow's change, and with it the band, has shrunk (*Forty-layer level*).

**Rows.** Under the approved bands:
- FIM is inconclusive at every kv/kh. Its `prod_L2` timestep sequence is below the noise floor at
  0.001 and 0.01. It is not converged where Flow is at 0.1, in the `prod_L2` and `inj_L0` timestep
  sequences (spreads 6.8e-5 and 2.7e-5), and at 1, in `prod_L2` (4.8e-5). Its closure (8.4e-6 of
  pore volume at worst; #233) is within the study's band.
- IMPES is inconclusive at every kv/kh. It is not converged where Flow is at 0.01, in a non-monotone
  `wct` grid sequence (−0.0116, then +3.9e-5) and in the `t_bt` timestep sequence, 62.113, 62.114
  and 62.041 d against Flow's 61.47, 61.69 and 61.81 d. At 0.1 it is `t_bt` again, with a spread of
  0.22 d. The `prod_L0` timestep sequences are below the noise floor.

### Forty-layer level (#235 decision 3)

The owner then added a fourth level, 48 × 1 × 40 (`ladder-z.json` → `grid_levels` 1, 2, 4, 8).
The grid axis now refines over the finest three, 10/20/40 layers (`refinement_grid_levels`; the
judge and the referee read it). The 5-layer base grid stays in the same-grid and base-grid
tables. The commands are those of *Layers-only ladder*. ResSim records were built and judged at
`dc11b2ee`, from scratch: 96 ResSim runs in 14 min on 7 cores, and 48 Flow runs in 110 s. The
40-layer runs at the finest timestep took 4–5 min on FIM and 3–3.5 min on IMPES. Every run
reached 150 of 150 d with no solver warning. The prerequisite check at 40 layers matches the
others: exact depths, the initial state within 1.5e-5 bar, and the 3.3 ppm constant (#232).
The three-level result above is the same ladder file at `1f1622d4`.

**Flow's reference starts to contract.**

| kv/kh | Grid, worst ratio | Timestep, worst ratio | Sequences failing the 0.8 rule |
|---:|---:|---:|---|
| 0.001 | 6.43 | 11.23 | `wct` ts; `t_bt`, `bhp_inj`, `prod_L0`, `L1`, `L2`, `L4` grid |
| 0.01 | 0.96 | 0.72 | `prod_L1` grid |
| 0.1 | 3.22 | 0.86 | `t_bt`, `prod_L1`, `L3`, `L4` grid; `inj_L2` ts |
| 1 | 2.12 | 0.73 | `wct`, `prod_L2`, `inj_L0`, `L1`, `L2`, `L4` grid |

On 5/10/20 layers, 9, 7, 5 and 11 sequences failed at the four kv/kh values; on 10/20/40 the
counts are 7, 1, 5 and 6. Recovery contracts at every kv/kh.

**The recovery change from kv/kh 0.1 to 1 resolves, and agrees.**

| Layers | 5 | 10 | 20 | 40 | Extrapolated (10/20/40) | Contraction |
|---|---:|---:|---:|---:|---:|---:|
| Flow | 0.02695 | 0.02355 | 0.01962 | 0.01748 | 0.01490 | 0.55 |
| FIM | 0.02695 | 0.02353 | 0.01958 | 0.01739 | 0.01469 | 0.55 |
| IMPES | 0.02693 | 0.02346 | 0.01946 | 0.01720 | 0.01428 | 0.56 |

The extrapolated changes are within 1.4 % (FIM) and 4.2 % (IMPES) of Flow's, inside the 10 %
band on their own. The judge's band is wider (0.0111 and 0.0116): each simulator's Richardson
error at 40 layers is about 0.0028, 16 % of the change, and the band is twice their sum. Both
simulators show the same vertical-resolution effect: the 5-layer grid overstates the change
against the respective extrapolation by **81 % (Flow), 83 % (FIM) and 89 % (IMPES)**. #238 asks
whether `sweep_crossflow`'s quoted kv/kh numbers on 5 layers carry a similar error.

**Finest-level sensitivity** (40 layers, finest timestep):

| Change | FIM supported / inconclusive / contradicted | IMPES | Supported on both |
|---|---:|---:|---|
| 0.001 → 0.01 | 7 / 7 / 0 | 7 / 7 / 0 | `bhp_inj`, `prod_L2`, `L3`, `L4`, `inj_L1`, `L4` |
| 0.01 → 0.1 | 6 / 8 / 0 | 5 / 9 / 0 | `t_bt`, `inj_L0`, `L1`, `L2`, `L3` |
| 0.1 → 1 | 2 / 12 / 0 | 3 / 11 / 0 | `rf`, `prod_L0` |

That is 15 supported changes on each solver, against 11 on 5/10/20 layers and 6 on
#217's ladder, and none contradicted. ResSim alone accounts for 4 inconclusive changes on FIM
(`prod_L0`, 0.001 → 0.01; `prod_L1`, `L2` and `L4`, 0.1 → 1) and 3 on IMPES (`wct` twice,
`prod_L1` once), and one on IMPES (`prod_L1`, 0.001 → 0.01) has a band wider than
Flow's change. The rest have a Flow sequence that does not contract either, or are unresolved
on both.

The table gives the gap and band for each supported change as percentages of the magnitude
of Flow's change. The row marked † (IMPES producer layer L1) has a band wider than Flow's change:
inconclusive, with a measured gap of 7.98 %.

| Change | Observable | FIM gap / band (%) | IMPES gap / band (%) |
|---|---|---:|---:|
| 0.001 → 0.01 | `wct` | 0.30 / 10.0 | — |
| 0.001 → 0.01 | `bhp_inj` | 0.06 / 88.4 | 1.73 / 87.1 |
| 0.001 → 0.01 | `prod_L0` | — | 0.21 / 16.3 |
| 0.001 → 0.01 | `prod_L1` | — | 7.98 / 177.0 † |
| 0.001 → 0.01 | `prod_L2` | 0.30 / 21.0 | 1.49 / 21.1 |
| 0.001 → 0.01 | `prod_L3` | 0.73 / 10.0 | 1.41 / 10.0 |
| 0.001 → 0.01 | `prod_L4` | 1.29 / 11.6 | 1.73 / 11.3 |
| 0.001 → 0.01 | `inj_L1` | 0.16 / 10.0 | 0.51 / 10.0 |
| 0.001 → 0.01 | `inj_L4` | 0.24 / 10.0 | 0.70 / 10.0 |
| 0.01 → 0.1 | `wct` | 1.41 / 23.4 | — |
| 0.01 → 0.1 | `t_bt` | 0.41 / 43.4 | 0.63 / 44.6 |
| 0.01 → 0.1 | `inj_L0` | 1.02 / 37.1 | 2.64 / 36.8 |
| 0.01 → 0.1 | `inj_L1` | 1.22 / 31.0 | 4.08 / 30.2 |
| 0.01 → 0.1 | `inj_L2` | 0.63 / 28.2 | 1.44 / 28.0 |
| 0.01 → 0.1 | `inj_L3` | 1.94 / 69.2 | 5.40 / 68.3 |
| 0.1 → 1 | `rf` | 0.50 / 63.7 | 1.57 / 66.3 |
| 0.1 → 1 | `prod_L0` | 1.57 / 27.0 | 6.19 / 27.2 |
| 0.1 → 1 | `prod_L2` | — | 0.11 / 22.5 |

**Same grid level** (supported / inconclusive / contradicted; the 5–20-layer columns are those of
*Layers-only ladder*, unchanged):

| Change | FIM, 40 layers | IMPES, 40 layers |
|---|---|---|
| 0.001 → 0.01 | 12 / 2 / 0 | 12 / 2 / 0 |
| 0.01 → 0.1 | 9 / 4 / 1 (`prod_L4`) | 11 / 3 / 0 |
| 0.1 → 1 | 8 / 5 / 1 (`prod_L1`) | 9 / 3 / 2 (`prod_L1`, `prod_L4`) |

**The bottom-layer gap (#237) does not grow with refinement.** ResSim's change in `prod_L4`
against Flow's on every layer count:

| Change | Solver | 5 | 10 | 20 | 40 |
|---|---|---|---|---|---|
| 0.01 → 0.1 | FIM | 1.465e-3 / 1.606e-3 | 1.326e-3 / 1.463e-3 | 1.187e-3 / 1.326e-3 | 1.031e-3 / 1.172e-3 |
| 0.1 → 1 | FIM | 3.155e-3 / 3.283e-3 | 1.954e-3 / 2.131e-3 | 4.57e-4 / 6.71e-4 | 1.32e-4 / 3.49e-4 |
| 0.1 → 1 | IMPES | 3.153e-3 / 3.283e-3 | 1.970e-3 / 2.131e-3 | 4.73e-4 / 6.71e-4 | 1.33e-4 / 3.49e-4 |

The gap is 1.4e-4 at every level for 0.01 → 0.1, and 1.3e-4 to 2.2e-4 for 0.1 → 1. Where Flow's
change is large it lies inside the 10 % band. It breaks the band only where Flow's change has
shrunk, and at 40 layers ResSim's change from 0.1 to 1 is 62 % below Flow's. `prod_L1` at 40
layers is the same pattern on a smaller scale (2.4e-4 and 3.0e-4 against a band of 2.35e-4).
The one-density wellbore (#237) is still the candidate, and still untested.

**Rows** under the approved bands:
- FIM is inconclusive at every kv/kh. At 0.01 its `prod_L2` timestep sequence does not contract
  where Flow's does, with a spread of 2.4e-5, just above the noise floor. At 0.001 the same
  observable is below it (1.5e-5). Its closure (#233) is within the study's band at every kv/kh.
- IMPES is inconclusive at every kv/kh. At 0.01 one grid sequence is non-monotone where Flow's
  contracts: water cut at 120 d of 0.692958, 0.692997 and 0.692295 on 10, 20 and 40 layers, against
  Flow's 0.694503, 0.692968 and 0.692631.

### Disposition for this study

| Workflow | Verdict under the approved bands | Recommendation |
|---|---|---|
| Layered waterflood with gravity, kv/kh 0.001–1, ResSim against Flow on the same grid (either solver) | one contradicted producer-allocation change on the original ladder (IMPES, 192 × 1 × 20, #237). On the layers-only ladder, three at 20 layers and four at 40 layers. Recovery 0.1 → 1 resolves and agrees on the base grid | **Keep** the fixed-grid claim for the changes that resolve and agree |
| Spatially converged kv/kh sensitivity, layers-only refinement (either solver) | on 10/20/40 layers 15 changes per solver are supported, including recovery 0.1 → 1 (extrapolations within 1.4 % and 4.2 % of Flow's), and none is contradicted; the rest are mostly inconclusive because Flow's sequence does not contract | **Keep** for the supported changes, in z. No row is supported as a whole and none is contradicted; at kv/kh 0.01 one sequence per solver does not contract where Flow's does |
| Spatially converged kv/kh sensitivity, column refinement | not tested: #217's ladder moves the wells, and the layers-only ladder keeps dx | **Open** (#258) |
| Quoted kv/kh numbers on a 5-layer grid | the 5-layer recovery change is above each simulator's extrapolation by 81 % (Flow), 83 % (FIM) and 89 % (IMPES) | **Check** the shipped `sweep_crossflow` ladder (#238) |
| Base grid through the production worker | runs to the horizon, matches native to 3e-13 | **Keep** |

**Gated regression.** `layered-kvkh-0.1` and `layered-kvkh-1` are on the cross-solver scorecard
(base grid and timestep), which grades each case's runs against Flow on its own. The claim itself
is gated by `SENSITIVITY_CHECKS` in `tools/opm_flow/compare_small_direct.py`, which
`bash scripts/validate-cross-solver.sh` runs with every complete check. Each ResSim run's change in
oil produced by 120 d, from 0.1 to 1, must have Flow's sign and lie within 10 % of Flow's change.
At `8ea33066` the changes are Flow +467.19 Sm³, FIM +466.95 Sm³ and IMPES +464.49 Sm³, against a
band of 46.7 Sm³. The scorecard's rows are in `opm/reference-decks/small-direct/scorecard.json`
and are not copied here.

The verdicts use the bands the owner approved on #235. FIM's closure band is an exception for this
study only, and #233 stays open.

**What this does not establish.** One 2D section, one well pair, one mobility ratio, no
capillary pressure and no gas. Convergence under column refinement (the layers-only ladder keeps
dx at 10 m). Convergence of the changes that stay inconclusive at 40 layers. The shipped `sweep_vertical` and `sweep_crossflow` runs, which
have gravity off and a BHP injector, are not re-judged here. The wellbore-density bracket bounds
the one-density approximation for this producer only.
