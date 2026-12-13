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
tests at `fd685ec2` on the #216 branch; every number below was regenerated on that committed
tree. Node v24.22.1 driving the shipped wasm bundle through `src/lib/workers/sim.worker.ts`;
`ressim-py` release build for the native replay; Linux 7.0, rustc 1.100.1.

```bash
bash scripts/build-wasm.sh
cargo build --manifest-path Cargo.toml -p ressim-py --release
python3 tools/blackoil_control_switch/oracle.py tools/blackoil_control_switch/ladder.json
node tools/blackoil_control_switch/run_worker.mjs     # 60 runs through the production worker
python3 tools/blackoil_control_switch/run_native.py   # same calls through ressim-py; must be bit-identical
python3 tools/blackoil_control_switch/judge.py --markdown tools/blackoil_control_switch/records/table.md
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
- Its own error, h against h/2 at h = 1e-4 d, is at most 1.1e-10 on any observable.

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

### Bands

These are #216's **proposed** bands, which await the owner's decision:
- closure within 1e-6 of initial oil in place, for oil and for water;
- switch time inside the accepted step that holds the oracle's;
- flowing BHP within 1e-6 bar of the limit after the switch;
- achieved rate and cumulative oil within 0.1 % of the oracle at the finest level.

`judge.py` settles three points the issue left open. Each was settled in code; the two marked
"first draft" were changed after a first run, and are disclosed here.

- **Achieved rate is the interval-average rate.** It is the cumulative difference over each
  report interval. After a switch, a backward-Euler step longer than the 1.2e-3 d time constant
  reports the rate at its end, which differs from the exact instantaneous rate by order one.
  That is the method's documented first-order error, the same one the C12 forensics retracted a
  "1.29× connection-rate defect" for. First draft: also banded instantaneous rates, and required
  post-switch rates to fall below 1e-6 of the target.
- **On rate control, the reservoir liquid rate must equal the target within 1e-6.** First
  draft: 1e-9. That is below the tolerance FIM's Newton meets the well equation to (5e-9 and
  3e-8 were observed), so it was judging the nonlinear tolerance rather than the control.
- **Refinement is judged on the error against the oracle.** Each report value's error must
  contract (finest ≤ 0.8 × previous, the `grid_refinement_referee.py` ratio) or already be below
  a floor: 1e-4 bar, or the closure band in Sm³ for cumulative oil.

### Results

Generated by `judge.py` at `fd685ec2`. A row's verdict uses all five levels; the band values
are at L4.

| Target (m³/day) | Solver | Reached (d), L0 / L1 / L2 / L3 / L4 | Oracle switch (d) | Engine switch at L4 (d) | Closure at L4 (rel) | Report cum oil / interval rate error at L4 (rel) | First-report cum error, L0 → L4 | BHP − limit after switch at L4 (bar) | Solver work at L4 | Verdict |
|---|---|---|---|---|---|---|---|---|---|---|
| stay (0.0037) | IMPES | 2 / 2 / 2 / 2 / 2 | — | — | 4.1e-09 | 5.9e-06 / 5.9e-06 | 9.4e-05 → 4.7e-05 → 2.4e-05 → 1.2e-05 → 5.9e-06 | 0e+00 | 32 substeps | **supported** |
| stay (0.0037) | FIM | 2 / 2 / 2 / 2 / 2 | — | — | 3.2e-12 | 6.2e-06 / 6.5e-06 | 5.9e-05 → 2.4e-05 → 2.4e-05 → 1.2e-05 → 5.9e-06 | 0e+00 | 32 substeps, 96 Newton, 0 retries | **supported** |
| mid (0.025) | IMPES | 0.590629 / 0.590605 / 0.59069 / 0.590732 / 0.59075 | 0.590834 | — | 9.6e-09 | 4.0e-05 / 4.0e-05 | 2.3e-04 → 3.2e-04 → 1.6e-04 → 8.0e-05 → 4.0e-05 | 0e+00 | 22 substeps | **contradicted**: never reaches 2 d: L0 stopped at 0.590628916856 d, L1 stopped at 0.590605376805 d, L2 stopped at 0.590689960286 d, L3 stopped at 0.590732106037 d, L4 stopped at 0.590750370854 d |
| mid (0.025) | FIM | 2 / 2 / 2 / 2 / 2 | 0.590834 | 0.624375 (step from 0.583125) | 1.2e-07 | 1.5e-04 / 2.0e-03 | 6.7e-05 → 1.6e-04 → 1.6e-04 → 8.0e-05 → 4.0e-05 | 1e-09 | 34 substeps, 128 Newton, 1 retries | **contradicted**: interval-average oil rate 1.99e-03 rel |
| early (0.3) | IMPES | 0.0480677 / 0.0480666 / 0.0480646 / 0.0480625 / 0.048074 | 0.0481365 | — | 1.0e-08 | 5.9e-05 / 0.0e+00 | 1.8e-04 → 1.9e-04 → 2.3e-04 → 2.8e-04 → 5.9e-05 | 0e+00 | 49 substeps | **contradicted**: never reaches 2 d: L0 stopped at 0.0480676590799 d, L1 stopped at 0.0480665861404 d, L2 stopped at 0.0480646384077 d, L3 stopped at 0.0480625121595 d, L4 stopped at 0.0480739770981 d |
| early (0.3) | FIM | 2 / 2 / 2 / 2 / 2 | 0.0481365 | 0.0611903 (step from 0.0432218) | 3.6e-08 | 3.7e-03 / 3.7e-03 | 1.6e-03 → 1.6e-03 → 1.6e-03 → 5.8e-05 → 3.7e-03 | 1e-10 | 36 substeps, 176 Newton, 3 retries | **contradicted**: interval-average oil rate 3.66e-03 rel; cumulative oil 3.66e-03 rel at a report |
| q209 (1) | IMPES | 0.0135386 / 0.0135385 / 0.0135393 / 0.013537 / 0.0135398 | 0.0136012 | — | 2.2e-09 | 9.6e-05 / 0.0e+00 | 1.8e-04 → 2.0e-04 → 1.3e-04 → 2.9e-04 → 9.6e-05 | 0e+00 | 105 substeps | **contradicted**: never reaches 2 d: L0 stopped at 0.0135386275148 d, L1 stopped at 0.0135384960359 d, L2 stopped at 0.013539329176 d, L3 stopped at 0.0135370081126 d, L4 stopped at 0.0135398360267 d |
| q209 (1) | FIM | 2 / 2 / 2 / 2 / 2 | 0.0136012 | 0.0625 (step from 0) | 1.1e-07 | 1.9e-02 / 1.9e-02 | 1.6e-04 → 1.6e-04 → 1.6e-04 → 2.2e-04 → 1.9e-02 | 2e-09 | 32 substeps, 105 Newton, 0 retries | **contradicted**: interval-average oil rate 1.89e-02 rel; cumulative oil 1.89e-02 rel at a report |
| overdeliver (20) | IMPES | 2 / 2 / 2 / 2 / 2 | 0 | 2.61462e-05 (step from 0) | 9.4e-09 | 5.7e-05 / 5.7e-05 | 2.0e-05 → 2.4e-05 → 5.7e-05 → 4.5e-05 → 5.7e-05 | 0e+00 | 166 substeps | **supported** |
| overdeliver (20) | FIM | 2 / 2 / 2 / 2 / 2 | 0 | 0.0625 (step from 0) | 4.2e-10 | 1.9e-02 / 1.9e-02 | 3.1e-05 → 1.6e-05 → 4.7e-03 → 9.5e-03 → 1.9e-02 | 3e-11 | 32 substeps, 96 Newton, 0 retries | **contradicted**: interval-average oil rate 1.88e-02 rel; cumulative oil 1.88e-02 rel at a report |
| zero (0) | IMPES | 2 / 2 / 2 / 2 / 2 | — | — | 7.4e-16 | 0.0e+00 / 0.0e+00 | 0.0e+00 → 0.0e+00 → 0.0e+00 → 0.0e+00 → 0.0e+00 | 0e+00 | 32 substeps | **supported** |
| zero (0) | FIM | 2 / 2 / 2 / 2 / 2 | — | — | 0.0e+00 | 0.0e+00 / 0.0e+00 | 0.0e+00 → 0.0e+00 → 0.0e+00 → 0.0e+00 → 0.0e+00 | 0e+00 | 32 substeps, 96 Newton, 0 retries | **supported** |

Can the study tell neighbouring targets apart? A change is *resolved* when it is more than twice
the numerical error: the width of the engine's switch step for switch time, or the larger
pressure error for Δp.

| Solver | Pair | Oracle Δ switch (d) | Engine Δ switch at L4 (d) | Widest switch step (d) | Switch resolved | Oracle Δp at 0.5 d (bar) | Engine Δp at 0.5 d (bar) | Largest \|p error\| at 0.5 d (bar) | Δp resolved |
|---|---|---|---|---|---|---|---|---|---|
| IMPES | stay → mid | — | — | — | n/a | -7.196 | -7.196 | 2.7e-04 | yes |
| IMPES | mid → early | — | — | — | n/a | — | — | — | n/a (a run stopped before 0.5 d) |
| IMPES | early → q209 | — | — | — | n/a | — | — | — | n/a (a run stopped before 0.5 d) |
| IMPES | q209 → overdeliver | — | — | — | n/a | — | — | — | n/a (a run stopped before 0.5 d) |
| FIM | stay → mid | — | — | — | n/a | -7.196 | -7.195 | 3.7e-04 | yes |
| FIM | mid → early | -0.5427 | -0.5632 | 0.04125 | yes | -1.554 | -1.555 | 3.7e-04 | yes |
| FIM | early → q209 | -0.03454 | +0.00131 | 0.0625 | no | -9.663e-13 | -6.765e-10 | 9.6e-10 | no |
| FIM | q209 → overdeliver | -0.0136 | +0 | 0.0625 | no | +5.684e-14 | -5.684e-14 | 2.8e-10 | no |

### What the results say

1. **IMPES stalls before every rate-to-BHP switch.** This holds for 0.025, 0.3 and 1 m³/day, at
   all five levels. It stops 6e-5 to 2e-4 d short of the oracle's switch, at a pressure that is
   the same to ten digits at every level, with the flowing BHP the rate needs still 0.001–0.04
   bar above the limit. Its accepted steps shrink towards the switch without reaching it: 16
   substeps at L0, 105 at L4 for 1 m³/day. The worker then posts `batchComplete`. Owners: #209
   (the stall; evidence posted there) and #210 (the false completion). IMPES is correct where it
   never has to switch (`stay`, `overdeliver`, `zero`): closure ≤ 1e-8 and cumulative oil
   within 6e-5 at L4. `stay` converges at first order (9.4e-5 → 5.9e-6 over L0–L4);
   `overdeliver`'s error stays near 5e-5 at every level, inside the cumulative floor.
2. **FIM is first-order accurate, but its time error is out of the user's reach.** FIM reaches
   2 d on every target, and every band holds except the report interval that contains the
   switch or the start on BHP. There the error is that of one backward-Euler step across the
   1.2e-3 d transient: 2.0e-3 interval rate for `mid`; 3.7e-3, 1.9e-2 and 1.9e-2 cumulative oil
   for `early`, `q209` and `overdeliver`. It does not contract with the report step, because FIM
   ignores all three user stability limits. Its accepted steps are governed by fixed internal
   targets (0.2 saturation, 200 bar), so its first step is always the whole first report
   interval, and shortening that interval moves the comparison earlier into the transient. With
   report steps that resolve the transient the scheme converges. At 0.004, 0.002, 0.001 and
   0.0005 d, cumulative oil at 0.064 d is off by 9.2e-6, 4.4e-6, 1.8e-6 and 5.3e-7 for
   `q209`, and by 2.5e-5 down to 6.4e-6 for `overdeliver`. Filed as #219.
3. **FIM can't distinguish switch times closer than its step at these report steps.** At L4 the
   0.3 and 1 m³/day switch times (0.035 d apart) both land in one 0.0625 d step, so the study
   cannot tell them apart. Their late-time state is physically identical, so nothing else
   separates them. The `mid` → `early` and `stay` → `mid` sensitivities are resolved.
4. **FIM's switch step is accepted at its material-balance tolerance.** The step that crosses
   the switch books 1.7e-6 to 1.9e-5 Sm³ more oil than the cell lost. This is the converged
   Newton residual (`material_balance_tolerance` 1e-5); every other step closes to about 1e-12.
   The engine's own `material_balance_error_oil_m3` agrees with the independent closure to every
   printed digit. At L0 that is 1.3e-6 of oil in place for `early`, just over the proposed
   band; at L4 it is 3.6e-8, and with report steps of 0.004 d or less it falls to 1e-10. This is
   recorded, not filed, because it is the solver's declared tolerance.
5. **A zero target produces nothing on either solver.** IMPES reports 7e-14 m³/day after a
   6e-14 bar roundoff move. This is unlike the compositional engine before #208.
6. **Native equals the production worker, bit for bit,** on every report step of all 60 runs. The
   cost is negligible: 1.7 s for all 60 worker runs (at most 86 ms for one), 0.27 s native.

### Disposition for this study

| Workflow | Recommendation |
|---|---|
| IMPES, rate-controlled producer that reaches its BHP limit during the run | **Withhold** pending #209 and #210, then rerun this ladder |
| IMPES, producer that stays on rate, or is on BHP from the start | **Keep** |
| FIM, rate-to-BHP switch | **Keep, restricted.** Values from the report after the switch onward meet the bands. The report interval that holds the switch, or the start on BHP, can be off by up to 2 % in cumulative oil at report steps ≥ 0.0625 d, and switch times closer than one report step are not resolved. Revisit after #219 |
| Zero target, either solver | **Keep** |

No row is inconclusive. The gated regressions this leaves are
`physics_wells_sources_rate_producer_on_target_matches_closed_cell_ode_on_both_solvers` (the
`stay` target at the one-day report step, on both solvers, against the oracle's values) and
`physics_wells_sources_zero_rate_producer_produces_nothing_on_both_solvers`.

**What this does not establish.** It covers one cell with no gravity and no gas, and one well
with one completion. Multi-completion allocation is #217's; phase appearance is #218's. Nothing
here exercises a PVT table, an injector, or a well that switches back from BHP to rate.
