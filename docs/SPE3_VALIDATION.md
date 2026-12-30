# SPE3 compositional enablers (#51)

This is the fluid, separator and dew-point admission contract for
[#51](https://github.com/sergeyfarin/ressim/issues/51). The 9×9×4 reservoir scenario belongs to
[#52](https://github.com/sergeyfarin/ressim/issues/52); these small verification cases do not
validate that full reservoir or its published production history.

## Sourced characterization

`fluid::pinned::spe3()` uses the **nine-component Juell–Whitson–Hoda characterization**, not a
new fit and not an amalgam of participants' tables:

- Juell, A., Whitson, C.H., and Hoda, M.F. (2009), *Model-Based Integration and Optimization —
  Gas Cycling Benchmark*, SPE 121252-MS, **Tables 3–5**, pp. 8–9. The journal version is
  [SPE Journal 15(2), 646–657 (2010)](https://doi.org/10.2118/121252-PA);
  [the conference manuscript and tables are available here](https://www.researchgate.net/publication/237901380_Model-Based_Integration_and_Optimization-Gas-Cycling_Benchmark).
- Kenyon, D.E., and Behie, G.A. (1987), *Third SPE Comparative Solution Project: Gas Cycling
  of Retrograde Condensate Reservoirs*, [JPT 39(8), 981–997](https://doi.org/10.2118/12278-PA),
  **Table 3** for the separator and rate convention, **Table 17** for the original ARCO PR model.
  [Manuscript mirror](https://www.ipt.ntnu.no/~curtis/courses/PhD-PVT/PVT-HOT-Vienna-May-2016x/e-notes/GC-Papers/SPE12278-SPE3-comparative-study.pdf).

The ordering is `CO2, N2, C1, C2, C3, C4-6, C7+1, C7+2, C7+3`. Table 5's **Original**
composition is `SPE3_COMPOSITION`; its lean/rich alternatives are not used. Temperature is
200 °F, converted explicitly to kelvin. All critical properties, molecular weights,
acentric factors and BIPs are transcribed from Tables 3–4, including their stated zeros.
In particular the last component's molecular weight and acentric factor are taken directly
from the 2009 table; no substitution from another characterization is made.

The EOS is original Peng–Robinson (`PR`, the 1976 alpha polynomial), with the same cubic
constants used by OPM and MultiComponentFlash. The 2009 paper identifies this as the ARCO
model; the original paper explicitly names PR. Its volume shifts and critical compressibility
factors are the **published 2009 additions**, identified as estimates by that paper's footnote.
No estimate is performed here. Critical volume is `Zc R Tc/Pc`. The translation is
`V = ZRT/p − Σ x_i s_i (Ωb R Tc_i/Pc_i)`, on both phases, including composition derivatives.
The stored `z_factor` remains the untranslated cubic root. Equilibrium fugacity ratios are
unchanged by this pressure-independent translation. Viscosity is LBC at the translated density.

## Independent thermodynamic admission

`tools/opm_compositional/spe3_harness.cpp` transcribes the properties independently into an
OPM PTFlash system and reuses C0's cold-start runner. It writes `opm/compositional/spe3/ptflash.json`:
twelve pressure states on the 200 °F isotherm, spanning single vapour and retrograde two-phase
states. OPM's method and tolerance ladder are recorded per state, including any oracle failure.
`comp_spe3_c0_admission_matches_opm_ptflash` rejects any unresolved oracle state and checks
the component properties/BIPs, phase fraction, coexisting compositions, and raw cubic volumes.
OPM's raw volumes are compared by adding the published translation back to ResSim's result.

`tools/jutul/spe3_reference.jl` separately transcribes the tables and uses the pinned
JutulDarcy / MultiComponentFlash packages for a second flash reference. Its fixture includes
the **translated** volumes, both separator configurations, CVD and the 1D simulation below.
ResSim does not generate any reference number. Reference generator and environment hashes
are in `opm/compositional/spe3/manifest.json`.

OPM, MultiComponentFlash and ResSim have different gas constants. Volumes are converted by
the exact ratio `R_ResSim/R_oracle`, not a relaxed error band; mole fractions need no conversion.
The C0-style absolute split/composition and relative volume admission bands are `1e-8`.
Translated density derivatives are finite-difference checked in pressure and every independent
composition at both a single-vapour and a two-phase state.

## Three-stage separation

`spe3_separator_stages(false)` follows Kenyon–Behie Table 3: 815 psia / 80 °F, 65 psia / 80 °F,
14.7 psia / 60 °F. `true` selects the alternative 315 psia primary separator. For the eventual
reservoir case the primary switches when datum reservoir pressure drops below 2500 psia;
the fluid constructor explicitly selects the initial high-pressure train, and the case must
make the switch (see [Separator switch (#96)](#separator-switch-96)). There is no hidden
reservoir-pressure policy in the thermodynamic module.

At each stage the entire incoming stream is flashed. Gas leaves, and only liquid feeds the
next stage. Surface liquid is the final stock-tank liquid. All removed gas components are
combined, then metered on the vapour EOS branch at the declared surface pressure/temperature.
The gas meter is **not another equilibrium separator**; otherwise cooling the collected gas
would change the specified process by adding a fourth condensation stage. Intermediate gas
volumes are never added across different pressures.

`FluidSpecification::with_separator_stages` requires positive finite P/T, decreasing stage
pressures, and a final stage equal to the declared surface conditions. Without stages,
`surface_separation` keeps its single-stage convention. Compositional well surface controls
already call this conversion, so a specification with a train uses it for both rates and
reporting. A train is part of the serialized specification and survives component permutation.

The independent Julia flash runs both primary configurations. Tests compare each collected
component and both surface volumes, close every component balance, and cover zero stream,
scaling, and permutation. These are same-EOS verification references, not a claim that the
2009 characterization exactly reproduces the 1987 separator laboratory yields.

### Separator switch (#96)

#96 offered three ways to switch: schedule the train with the wells, let the case declare a
pressure-triggered train, or keep the fixed train and stop the case before the crossing. **The
pressure trigger (option 2) is implemented.** It is the published rule itself, so it stays right
when the pressure path moves, which a scheduled time chosen from one replay would not: produced-gas
recycling (#97) changes the path, and so did the rate-well fix (#163). A case declares it in
`CaseConfig::separator_switch`, never in `fluid`:

```json
"separator_switch": {
  "datum_depth_m": 2286.0, "datum_gradient_bar_per_m": 0.030348685,
  "below_datum_pressure_bar": 172.369,
  "stages": [{ "pressure_bar": 21.718, "temperature_k": 299.817 },
             { "pressure_bar": 4.4816, "temperature_k": 299.817 }]
}
```

- **Datum pressure** is the definition the #157 replay uses: each cell's pressure referred to
  `datum_depth_m` with `datum_gradient_bar_per_m`, weighted by the static pore volumes. It needs a
  box grid. `CompositionalCase::separator_datum_pressure_bar` reports it.
- **Stages** are the new train above the stock tank. The stock tank is the fluid's own surface
  conditions, appended by the engine, and the fluid's train checks apply (positive, strictly
  descending, above the stock tank).
- **When.** The rule is checked on every accepted state: at construction, after each accepted step
  and on restore. The first state below the limit switches the train for every later step. The
  step that crossed is metered on the train it ran with, so the surface ledger is never re-metered
  and cumulative volumes are the sum of what each step reported. The switch is a latch; it is not
  undone if the pressure rises. Unlike a schedule event it cannot be anticipated, so it never
  shortens a step: the switch lands at the end of the first accepted step below the limit, up to
  one step after the exact crossing.
- **Restart.** A latch on the pressure history is not in the state, so the checkpoint of a case
  with a switch always carries `separator_switch`: `{"state":"pending"}` or
  `{"state":"switched","at_days":…}`. Restore never infers it. Inferring from the restored pressure
  would undo a switch after the pressure recovered, or move the crossing to the checkpoint's clock.
  A missing record, a pending record on a state below the limit, a switch time after the
  checkpoint's clock, and a record for a case without a switch are all refused. So is a record
  that contradicts day 0: restore rebuilds the initial state from the config, which decides
  whether the switch applied at day 0, and the record must agree (`switched` at day 0 exactly when
  the initial datum is below the limit). What no check can catch is a run that switched after day
  0, recovered above the limit, and had its record edited to `pending`: the checkpoint is the only
  record of that history. `CompositionalCase::separator_switched_at_days` reports the time.
- **Schema.** A case with a switch uses `ressim-compositional-case/3`, so a build without switches
  refuses it rather than metering the whole run through the initial train.

`comp_spe3_separator_switch_*` (`compositional/separator_switch_tests.rs`) run the SPE3 fluid and
rock on a 2 x 1 x 2 box (SPE3 layers 2 and 3, 30 ft and 50 ft thick, so the datum average is
genuinely weighted) with a 60 000 m³/d surface-gas producer and a limit 6 bar below the initial
datum. They check that the engine's datum pressure equals one computed from the payload alone, and
differs from an unweighted mean of the same cells by about 0.04 bar; that each step's reported
rates equal `surface_separation` of the accepted component stream on the train in force, and
differ from the other train (by 0.16–0.23 % in condensate on that stream); that the gas target is met on both trains; that the cumulative and
gross surface volumes are the sum of the reported steps across the switch; that a checkpoint before
or after the switch restores onto the same trajectory and train and keeps the historical crossing
time; that a run which switches at day 0 and is then lifted back above the limit by gas injection
keeps the switch, restores onto the switched train from its recovered state, and refuses a record
that contradicts day 0; that every malformed record is refused; and that the payload is refused
field by field. The independent Julia flash already covers both trains on their own
(`comp_spe3_separator_train_matches_independent_flash_and_conserves_every_component`).

**What it does not cover.**

- It is not an independent check of the switch's effect on a full reservoir run. The authored
  payload declares it (#186), and the [#157 replay](#with-the-separator-switch-186) shows the
  engine switching on the step its own datum calculation crosses, but nothing outside the engine
  has metered that run yet.
- The switch is evaluated on accepted states, so with monthly reports it lands at the end of the
  accepted step that crosses, not at the exact crossing time. A run that needs the crossing
  resolved more finely has to take shorter steps there.
- The snapshot does not report the active train; the case accessor and the checkpoint do
  ([#189](https://github.com/sergeyfarin/ressim/issues/189)).
- One switch per case, case-wide. Per-well or per-group trains, and a switch back, are not
  modelled; SPE3 needs neither.

## CVD and 1D dew-point crossing

The constant-volume experiment starts with one mole of the original composition at 260 bar.
Each lower pressure is flashed, equilibrium vapour is withdrawn to restore the original volume,
and the retained mixture is flashed again. The fixture records composition, retained moles,
withdrawal and liquid volume fraction. Tests compare these against the independent flash,
close every component balance, and verify that re-equilibrated retained material fills the
original volume. This is a model-to-model CVD check, not a fit to the SPE3 laboratory curve.

The dynamic reference is a three-cell 1D column: 10 m cubic cells, 10 mD, porosity 0.2, fixed
pore volume, no gravity/capillary pressure, initial pressure 260 bar, and the sourced fluid.
A gas-only producer on cell 3 has BHP 140 bar and geometric well index
0.001 m³·cP/(day·bar). Liquid is immobile (`krL = 0`, `krV = Sv`); this is an explicit
verification constitutive law, not the SPE3 reservoir's relative permeability. Both engines
use the same grid, well index, backward-Euler schedule (150 one-day reports) and LBC.
JutulDarcy uses CNV `1e-9` / MB `1e-10`; ResSim's component-scaled Newton target is `1e-10`.

`comp_spe3_depletion_crosses_dew_point_without_fragmentation_against_jutul` compares **each
cell at every report** in pressure, liquid saturation and all nine overall fractions. Its
acceptance bands are 0.01 bar, `1e-4` saturation and `1e-5` composition. It requires single-phase
and two-phase states, all 150 report intervals accepted without retry or timestep cut, and
independent final-inventory-plus-production closure for every component at `1e-8` relative.
The test prints the measured worst gaps and Newton count; the committed oracle retains all
states. The existing `flowexp_comp` saturation-crossing limitation is not used as an oracle
here: the acceptance reference is JutulDarcy compositional.

## Gas cycling decision

Use **fixed separator-gas injection rate**, Case 1's 4700 Mscf/day during its ten-year cycling
period, then shut the injector for blowdown. This follows the original study and OPM deck.
Do not introduce a controller equating injection to the instantaneous produced gas minus sales:
that changes the benchmark when the producer reaches its BHP constraint. A future production
feedback/reinjection study must be a separately named sensitivity. #52 owns the reservoir
schedule and injection-composition wiring; this enabler does not claim that full run.

## Replay and gates

```bash
# Regenerate both independent references (needs OPM headers and Julia 1.12):
bash tools/opm_compositional/run-spe3.sh
# Verify both; reruns JutulDarcy, including the full depletion schedule:
bash tools/opm_compositional/run-spe3.sh --check
# OPM-only regeneration check, included in the ordinary compositional fixture gate:
bash tools/opm_compositional/run-spe3.sh --check --opm-only
# Acceptance contracts and measured gaps:
cargo test --release --manifest-path src/lib/ressim/Cargo.toml comp_spe3_ -- --nocapture
bash scripts/validate-compositional.sh native
```

The normal `thermo` gate includes every `comp_spe3_*` test. Julia is an offline fixture producer,
not a browser dependency. The public scenario picker remains governed by #52's admission gates.

## Reservoir scenario (#52)

`src/lib/catalog/scenarios/comp_spe3_gas_cycling.ts` builds the SPE3 Case 1 payload: the published
nine-component characterization, the deck's four-layer grid and two-completion wells, 6200 Mscf/d
separator-gas production, 4700 Mscf/d of the producer's own separator gas recycled for ten years,
then shut-in for the five-year blowdown. It is exported as `opm/compositional/spe3/case.json` and
is **withheld from the picker**, because the independent 3-D JutulDarcy reference and its scorecard
row are not committed. The replay and its separator regressions are recorded under "Full-horizon
replay (#157)" below. Until #97 the payload was a **modified** case that froze the recycle at the
initial separator-gas composition; the records before
[With produced-gas recycle (#97)](#with-produced-gas-recycle-97) ran that case.

### Produced-gas recycle (#97)

The published problem recycles the **combined separator vapour**, whose composition changes as the
reservoir produces. A case declares it in `CaseConfig::gas_recycle`, never on the fluid:

```json
"gas_recycle": [{ "injector": "INJ", "source": "PROD" }]
```

- **What follows the producer.** Only the composition. The injector's control, here the published
  4700 Mscf/d surface gas rate, is whatever the well and schedule declare; nothing equates
  injection to production minus sales.
- **When.** After every accepted step, the injector's stream becomes the source's separator vapour
  for that step: the accepted component stream the ledger integrated, separated with
  `surface_separation` on the train that step ran with (so a separator switch applies to the gas
  of the steps after it, not the one that crossed), all stages' gas combined, normalised. The next
  step injects it. **The composition lags production by one accepted step**; it is not an
  unknown of the implicit solve. A monthly report is usually one step here, so the lag is about a
  month. Coupling it implicitly would add the producer's stream derivatives to the injector's rows;
  it is not done. **The lag's effect is measured and kept** ([Recycle lag (#195)](#recycle-lag-195)):
  against a lag-free reference on the same steps, at monthly reports it lowers the datum pressure
  by at most 0.064 psi, moves the condensate rate by at most 0.0098 % and cumulative condensate by
  at most 0.0020 % (0.00049 % at 15 years), and leaves the 2500 psia crossing on the same report.
  From two steps a month down, the datum gap and each observable's largest gap halve each time the
  step halves, as a first-order lag should.
- **Seed.** Until the source has produced gas, the injector's own `injection_composition` is
  injected, so a recycling injector must declare one. The SPE3 seed is the initial fluid's
  separator gas on the 815 psia train, to 1e-9
  (`comp_spe3_case_recycles_the_producers_separator_gas`); it is the payload's former frozen
  stream.
- **No gas.** A step on which the source produced no separator gas (shut in, injecting, or
  crossflowing so that some component enters the reservoir), or whose stream the separator cannot
  split, keeps the last stream. The surface ledger reports a separator failure on its own: it
  drops the surface rates rather than reporting zero.
- **Ending it.** An event that sets the injector's `injection` ends the recycle for the rest of the
  run. A control-only event, a shut-in included, does not, so SPE3's injector keeps its recycle
  through the year-10 shut-in, where it injects nothing.
- **Restart.** The recycled composition comes from a past producer stream the state cannot
  reproduce, so a checkpoint of a recycling case always carries `gas_recycle`: one entry per well,
  the composition being injected or `null` (no recycle, recycle ended, or seed still in force).
  Restore never infers it, and refuses a missing record, a record for a case without recycling, a
  wrong length, an entry on a well that is not recycling at the checkpoint's clock, and a
  composition of the wrong width or not summing to one.
- **Schema.** `ressim-compositional-case/4`, so an older build refuses the case rather than injecting
  the seed for ten years.

`comp_spe3_gas_recycle_*` (`compositional/gas_recycle_tests.rs`) run the SPE3 fluid on a 2 x 1 x 2
box with a 60 000 m³/d gas producer, a 45 000 m³/d recycling gas injector in the opposite corner,
and a separator switch 2 bar below the initial datum, which fires on the third of six one-day
steps. The oracle is the ledger: each step's injected component moles, normalised, equal the
producer's previous step separated independently on the train in force (to ≤ 3.6e-15), which
differs from the other train by 1.9e-4; the first step injects the seed. The component ledger
closes, a restore through serde continues bit for bit, an event replaces the stream and ends the
recycle while a shut-in and reopening do not, every malformed checkpoint record is refused, and
the payload is refused field by field. On this box the producer's first separator gas differs from
the seed by 1.4e-8.

The remaining differences from published Case 1 are the model choices below and the one-step
lag, which moves no reported quantity by more than 0.064 psi or 0.01 %
([Recycle lag (#195)](#recycle-lag-195)). The published project solicited compositional simulations. The OPM deck available locally is
a black-oil approximation with `VAPOIL`; it supplies the grid, rock, wells and schedule, not the
benchmark's fluid model. A published comparison should use the compositional participants' curves.

### Other recorded model choices

- **Initial gradient 0.030348685 bar/m**, from the pinned EOS density at the 3550 psia / 200 °F
  datum. The completion head offsets use the same gradient. A closed-well replay holds the initial
  pressure (Δp < 0.01 bar over one day) and water saturation (ΔSw < 1e-6).
- **The published separator switch.** #51 records the rule: the primary switches from 815 to
  315 psia when reservoir pressure at the 7500 ft datum falls below 2500 psia. The payload declares
  it as a `separator_switch` ([Separator switch (#96)](#separator-switch-96), #186): datum 7500 ft,
  the initial EOS gradient, 2500 psia, and 315 psia / 80 °F and 65 psia / 80 °F above the fluid's
  own 14.7 psia / 60 °F stock tank. The stage pressures use the fluid module's exact psia factor, so
  the switched train is `spe3_separator_stages(true)`, the one the independent flash verifies; the
  limit uses the scenario's factor, the one its 3550 psia initial datum uses.
  `comp_spe3_case_declares_the_published_separator_switch` checks both against the exported
  `case.json`. On the #157 replay the switch fires at **3774.25 d** (report 124, the fourth month of
  blowdown); see [With the separator switch (#186)](#with-the-separator-switch-186).
- **Metadata agreement.** The generic `producerI/producerJ` are `(6, 6)`, matching the decoded
  completion cells, so spatial profiles sample the producer's actual location.

The reservoir case still needs a JutulDarcy 3-D reference and its rows on the shared scorecard
before it is offered.

## Full-horizon replay (#157)

`comp_spe3_full_horizon_replay` (`compositional/spe3_full_horizon_tests.rs`, `#[ignore]`) runs the
authored payload from scratch at its monthly reports, the loop `CompositionalSession.run` uses:
each 30.4375 d interval is advanced by `step(target - now)` until the report time. Every tolerance,
solver option, the separator train and the recycle are as authored. The records before
[With the separator switch (#186)](#with-the-separator-switch-186) ran the payload's earlier
fixed 815 psia train, and those before [With produced-gas recycle (#97)](#with-produced-gas-recycle-97)
its frozen recycle composition. The
module documentation lists the record's fields and the `SPE3_*` environment variables.

**Pressure conventions.** *Datum pressure* is the quantity the separator rule names: each cell's
pressure referred to 7500 ft with the case's initial EOS gradient (0.030348685 bar/m), then
pore-volume weighted. The datum is 25 ft below the base of the reservoir (7315–7475 ft). At t = 0
every referred cell is exactly 3550 psia, which `comp_spe3_datum_pressure_is_the_initial_datum_pressure`
pins; over the run the referred cells stay within about ±20 psi of the weighted value. *Average
reservoir pressure*, for the published endpoint, is ResSim's convention: the pore-volume-weighted
mean of cell pressures with static pore volumes. Kenyon–Behie (SPE 12278, pp. 983–984) end the run
at 15 years or 1,000 psi average reservoir pressure, whichever is first, without saying how they
average.

### Result on `c41a6b33`, before the rate-well fix

The rate-well BHP fix (#163, #175) changed the path, and the run now fails earlier on the same
defect; see *After the rate-well fix* below. This record stays because it is the only one that
reaches the blowdown and the 2500 psia crossing that #96 depends on.

Recorded on `c41a6b33`, release, one core, AMD EPYC 3251. A first run on `976e2afa` (the #162
fix, before the review changes to the driver) gave the same failure, counts, balance and seed:

```bash
SPE3_REPLAY_OUT=replay.json SPE3_SEED_OUT=seed.json \
  cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib comp_spe3_full_horizon_replay -- --ignored --nocapture
```

**The run fails at 4109.0625 d**, the start of report 136, in the 16th month of blowdown. All ten
attempts of that call fail. The last failure is the producer's separator flash: `stability test
failed: LiquidLike trial did not converge in 100000 iterations (residual norm 8.33e-27, K norm
617.8)`. The trial's residual is at roundoff, but its sum never stops moving by less than the
`1e-14` step tolerance (#164, likely mechanism). The failing call is the interval's first (no
accepted step before it; its request is the whole 30.4375 d report), and its starting state is
frozen as `opm/compositional/spe3/stall_4109.json`. The current seed regression requires a
successful step from that checkpoint.

Wall time 1,944 s (32 min; 2,125 s on the first run) and peak resident memory 38 MB for 135
reports: 180 accepted steps,
66 failed attempts and 1,223 Newton iterations in accepted attempts. The signed component balance,
`inventory − initial − Σ well moles` per component and water, is at most `6.85e-11` of the initial
inventory after every accepted step.

| Year | Day | Datum, PV (psia) | Average, PV (psia) | Separator gas (Mscf/d) | Condensate (STB/d) | Injector BHP (psia) | Two-phase cells | Steps | Failed | Newton | Wall (s) |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 365.25 | 3411.0 | 3396.9 | 6200 | 672 | 3425.5 | 299 | 16 | 6 | 85 | 469 |
| 2 | 730.50 | 3302.4 | 3288.3 | 6200 | 616 | 3317.0 | 290 | 31 | 26 | 204 | 390 |
| 3 | 1095.75 | 3201.3 | 3187.2 | 6200 | 567 | 3216.0 | 280 | 25 | 14 | 153 | 196 |
| 4 | 1461.00 | 3105.9 | 3091.9 | 6200 | 517 | 3120.6 | 271 | 12 | 0 | 106 | 148 |
| 5 | 1826.25 | 3015.2 | 3001.1 | 6200 | 458 | 3029.9 | 266 | 13 | 1 | 84 | 124 |
| 6 | 2191.50 | 2928.1 | 2914.0 | 6200 | 399 | 2942.9 | 261 | 13 | 1 | 100 | 117 |
| 7 | 2556.75 | 2844.0 | 2829.9 | 6200 | 343 | 2859.0 | 257 | 15 | 4 | 106 | 136 |
| 8 | 2922.00 | 2762.2 | 2748.1 | 6200 | 290 | 2777.4 | 253 | 14 | 2 | 103 | 116 |
| 9 | 3287.25 | 2682.2 | 2668.1 | 6200 | 247 | 2697.7 | 253 | 13 | 1 | 97 | 90 |
| 10 | 3652.50 | 2603.8 | 2589.7 | 6200 | 215 | shut | 247 | 13 | 1 | 95 | 75 |
| 11 | 4017.75 | 2292.1 | 2278.0 | 6200 | 177 | shut | 251 | 12 | 0 | 72 | 58 |
| 12, to report 135 | 4109.06 | 2217.2 | 2203.1 | 6200 | 168 | shut | 251 | 3 | 0 | 18 | 14 |
| failing call (report 136) | 4109.06 | | | | | | | 0 | 10 | 0 | 11 |

Values are at the year's last report; steps, failed attempts, Newton and wall time are the year's
totals, all from the `c41a6b33` record. The failing call's ten attempts and 11.0 s are on their
own row, because no report contains them; the rows then add up to the run's totals (180 steps, 66
failed attempts, 1,223 Newton, 1,932.7 s of reports plus 11.0 s, 1,944 s). The first run's
annual timings, on `976e2afa` (2,125 s), are not shown. On the same machine, with identical step, attempt and
Newton counts, they differ from these by −4 % to +29 % per year, so read the Wall column as an
order of magnitude.

Gas and condensate are separator volumes at
standard conditions (1 Mscf = 28.316846592 m³, 1 STB = 0.158987294928 m³).

What each question of #157 gets:

- **Robustness.** No failure in the ten cycling years once #162 was fixed; the first failure is in
  the blowdown (#164). The failed attempts before it each cost a step cut, not the run. An
  attempt-level trace of years 1–3 (46 failed attempts, the same counts as the recorded run)
  classifies them: 41 are a producer BHP update that overshoots the completion pressures and makes
  the rate row singular (#163); 3 are the #164 separator stability trial, which a shorter step
  recovered from here; 2 are a producer completion rejected for crossflow. None is a Newton
  iteration-cap hit. Months 1–10 have no failed attempt at all.
- **Datum pressure and #96.** The datum pressure falls 139 psi in year 1 (3550 to 3411.0 psia) and 78 psi in year 10
  (production 6200 Mscf/d against 4700 Mscf/d of recycle) and stays above 2500 psia throughout:
  its minimum is **2603.8 psia at 3652.5 d**, the last cycling day. The crossing is bracketed by
  two consecutive accepted states (one step per report in year 11): **report 123 at 3743.8125 d,
  2523.7 psia**, the last verified above 2500 psia, and **report 124 at 3774.25 d, 2497.4 psia**,
  the first below. It then falls about 26 psi
  a month after that.
- **Average pressure and the endpoint.** 2589.7 psia at the end of cycling and 2203.1 psia at the
  failure. This historical run ends before either endpoint. The
  [completed #164 replay](#separator-trial-roundoff-164) reached 15 years with average reservoir
  pressure still above 1,000 psia.
- **Control mode.** Taken from the engine, not inferred from rates: the accepted solve reports
  whether each rate-controlled well ran at its BHP limit, and the replay counts it per report. **No
  accepted step of either well ran at its BHP limit**, including the step that ends on the
  injector's shut-in event.
- **Producer.** On its 6200 Mscf/d separator-gas target throughout: its BHP stays 3.2–4.1 bar
  below the datum pressure (its lowest is 2170 psia, at the failure), far from the 500 psia limit.
  Condensate falls from 685 STB/d in month 1 to 168 STB/d.
- **Injector.** 4700 Mscf/d throughout cycling; its BHP peaks at 3556 psia (245.2 bar) in month 1
  against the 4000 psia limit and falls with the reservoir. It shuts at 3652.5 d as scheduled.
- **Cumulatives at the failure.** 25.48 Bscf of separator gas and 1.747 MMSTB of condensate
  produced, 17.17 Bscf injected, 148 STB of water produced.

**Cost, and #162.** The first replay, on `929a1203`, needed four accepted steps and five failed
20-iteration attempts per monthly report, and its wall time grew from 172 s for month 1 to 1,027 s
for month 5. Newton converged linearly (contraction 0.2–0.4 per iteration) with full steps and exact
linear solves. Probes isolated it to rate control on a two-completion well: the Schur elimination
dropped the cross blocks between completions (#162). With them, month 1 takes one attempt, six
iterations and 8 s.

### After the rate-well fix (#163, #175)

Recorded on `2b7e6c67` (the engine of `0b7b8b87` plus a refactor that changes no result), release, one core, AMD EPYC 3251, with other runs
on the box. The first run, on `0b7b8b87`, gave the same failure, counts, balance and seed.

**The run fails at 2937.21875 d**, in year 9 of cycling, half-way through report 97: one 15.22 d
step is accepted, and every attempt of the call for the report's remaining 15.21875 d fails. The
last failure is the same #164 separator flash as before: `stability test failed: LiquidLike trial
did not converge in 100000 iterations (residual norm 1.93e-28, K norm 278.8)`. Each of the ten
attempts fails at its first assembly, before any Newton step, so no timestep cut can help. **The
engine before the fix fails identically from this state.** Stepping the frozen state on `7518d043`
gives the same ten failures, with the same residual and K norm. So the fix did not create this
failure. It changed the path, and the new path met #164 about 1,172 days before the old one
did. The state is frozen as `opm/compositional/spe3/stall_2937.json`. The replay's no-regression
floor moved from 4109.0625 d to 2937.21875 d in the same commit, with that justification. The
current seed regression requires a successful step from that checkpoint too.

Wall time 1,546 s (26 min; 1,446 s on the first run) and peak resident memory 37 MB for 96
reports: 102 accepted steps, 16 failed attempts and 790 Newton iterations in accepted attempts. The signed component balance is at most
`3.53e-11` of the initial inventory after every accepted step.

| Year | Day | Datum, PV (psia) | Average, PV (psia) | Separator gas (Mscf/d) | Condensate (STB/d) | Injector BHP (psia) | Two-phase cells | Steps | Failed | Newton | Wall (s) |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 365.25 | 3410.9 | 3396.8 | 6200 | 672 | 3425.5 | 299 | 12 | 0 | 65 | 415 |
| 2 | 730.50 | 3302.3 | 3288.2 | 6200 | 616 | 3317.0 | 290 | 12 | 0 | 109 | 166 |
| 3 | 1095.75 | 3201.2 | 3187.1 | 6200 | 567 | 3215.9 | 280 | 12 | 0 | 97 | 136 |
| 4 | 1461.00 | 3105.9 | 3091.8 | 6200 | 517 | 3120.5 | 272 | 14 | 2 | 110 | 236 |
| 5 | 1826.25 | 3015.1 | 3001.1 | 6200 | 458 | 3029.9 | 266 | 13 | 1 | 102 | 242 |
| 6 | 2191.50 | 2928.1 | 2914.0 | 6200 | 399 | 2942.9 | 261 | 13 | 1 | 93 | 106 |
| 7 | 2556.75 | 2843.9 | 2829.8 | 6200 | 343 | 2858.9 | 257 | 13 | 1 | 111 | 132 |
| 8 | 2922.00 | 2762.1 | 2748.0 | 6200 | 291 | 2777.4 | 253 | 12 | 0 | 97 | 93 |
| report 97, to the failure | 2937.22 | | | | | | | 1 | 11 | 6 | 20 |

The last row is report 97 up to the failure: one accepted 15.22 d step, one failed attempt before
it, and the failing call's ten.

Columns as in the table above. Against the `c41a6b33` record, over the same eight years:

- **Failed attempts fall from 54 to 5.** Years 1–3 go from 6 / 26 / 14 to 0 / 0 / 0. Those 46 were
  41 singular rate rows (#163), 3 #164 stability failures and 2 crossflow rejections, and all are
  gone. Years 4–8 have 5, against 8; they are not classified.
- **Accepted steps fall from 139 to 101 and Newton iterations from 941 to 784.** Most reports now
  take one step.
- **The physics does not move beyond the path difference.** At each year's last report, datum and
  average pressure agree with the earlier record to 0.1 psia, condensate to 1 STB/d, and the
  injector BHP to 0.1 psia. The producer stays on its 6200 Mscf/d target, and no accepted step of
  either well ran at its BHP limit.

### Separator trial roundoff (#164)

With temporary logging on `9d8fdb12`, the last five iterations of the cold separator flash
showed each liquid-like trial alternating between the same two sums through iteration 100,000.
The relative change stayed just above the strict `1e-14` sum-step limit even though the squared
component-update residual was already at roundoff.

| Seed (d) | Separator stage (psia) | Trial sum | Absolute sum change | Absolute sum-step limit | Final squared residual |
|---:|---:|---:|---:|---:|---:|
| 2937.21875 | 815 | 984.8583064 | 1.046e-11 | 9.859e-12 | 1.933e-28 |
| 4109.0625 | 14.7 | 5,611,033.549 | 6.054e-8 | 5.611e-8 | 8.330e-27 |

The stability loop now also accepts three consecutive roundoff-scale substitutions when both
sums lie on the same side of one outside the `1e-9` split-seed band. Each sum change must be
below `1e-12 × (1 + sum)`, and the squared residual below `1e-24` bounds every component's update
ratio to within `1e-12` of one. This covers the measured oscillation while keeping the
`1e-14` sum-step requirement near the phase boundary and the `1e-12` instability margin from #93.
The short thermodynamics test flashes both traced feeds and checks component balance and fugacity
equality. The two checkpoint tests exercise the rate-well and separator path end to end.

On `a5fdc646`, the release replay completed all 180 reports through **5478.75 d**, passing both
historical stops. Each frozen seed advanced to its next report on the first attempt: to
2952.4375 d in 5 Newton iterations and to 4139.5 d in 6. The from-scratch run took 184 accepted
steps, 4 rejected attempts and 1294 Newton iterations in accepted steps. The worst relative
component balance was `6.384051631036567e-11`, and the wall time was 1958 s with other validation
running. Over the first eight years it took 99 accepted steps, 3 rejected attempts and 773 Newton
iterations, compared with 101, 5 and 784 after the rate-well fix alone.

```bash
SPE3_REPLAY_OUT=spe3-replay.json SPE3_SEED_OUT=spe3-later-seed.json \
  cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib comp_spe3_ -- --ignored --nocapture
```

In the fixed-recycle, fixed-train run, the injector shut in at year 10 as scheduled. Neither well reached its
BHP limit. Average reservoir pressure ended at **1140.6 psia**, so 15 years came before the
1000 psia endpoint. The datum pressure was **2603.8 psia** at the end of cycling. Its 2500 psia
crossing stayed in the historical monthly bracket: **2523.7 psia at 3743.8125 d** and
**2497.3 psia at 3774.25 d**. Each of those two reports took one accepted step.
The regression requires the replay to reach its requested last report without a failure and
checks the crossing window. A shorter replay ending before report 124 can finish without a crossing.

### What this allows for #96 (fixed-recycle variant only)

The full replay on `a5fdc646` confirms the `c41a6b33` pressure bracket. The fixed 815 psia train
is valid for **the ten cycling years and the first three blowdown months of this modified
payload**. The datum pressure stays at or above 2523.7 psia through report 123 (3743.8125 d),
and report 124 (3774.25 d) is below 2500 psia. So #96's option 3 (keep the
fixed train and restrict the case to the high-pressure window) is admissible for the fixed-recycle
variant only if the case stops at report 123, 3743.8125 d, the last report verified above the
switch pressure. That drops almost all of the five-year blowdown and the published endpoint.
Running the blowdown needs option 1 or 2. Option 2 exists in the engine ([Separator switch
(#96)](#separator-switch-96)), and the payload declares it (#186); the next section records the
replay.

This window was never a waiver for published Case 1: with produced-gas recycling (#97) the injected
composition, and with it the pressure path, differ. The pressure trigger removes the need for one,
because it switches wherever the path crosses.

### With the separator switch (#186)

The payload now declares the published switch. Recorded on `cb3d58f7`, release, one core, AMD
EPYC 3251, with the frontend and compositional gates and the control replay below running on the
box at the same time:

```bash
SPE3_REPLAY_OUT=spe3-replay.json SPE3_SEED_OUT=spe3-seed.json \
  cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib comp_spe3_full_horizon_replay -- --ignored --nocapture
```

The run reaches **5478.75 d** (all 180 reports) without a step failure: 184 accepted steps, 4
failed attempts and 1,293 Newton iterations in accepted attempts. The worst relative component
balance is `6.382615718551929e-11`. Wall time is 2,104 s against 1,644 s for the control below; the
gap is mostly year 1 (792 s against 418 s), when the box was busiest, so read the Wall column as an
order of magnitude. Neither well ran at its BHP limit on any accepted step.

**The switch fired at 3774.25 d**, report 124, the fourth month of blowdown. The record's
`separator_switched_at_days` is the engine's latch time. The replay's own datum pressure, computed
from the payload and not from the engine, first falls below 2500 psia on the same accepted state
(2497.34 psia; report 123 at 3743.8125 d was 2523.69 psia), and the regression now requires the
two to be equal. Report 124 was one accepted step, so the switch lands on the report boundary, and
that step's rates are still metered on the 815 psia train.

| Year | Day | Datum, PV (psia) | Average, PV (psia) | Separator gas (Mscf/d) | Condensate (STB/d) | Injector BHP (psia) | Two-phase cells | Steps | Failed | Newton | Wall (s) |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 365.25 | 3410.9 | 3396.8 | 6200 | 672 | 3425.5 | 299 | 12 | 0 | 65 | 792 |
| 2 | 730.50 | 3302.3 | 3288.2 | 6200 | 616 | 3317.0 | 290 | 12 | 0 | 94 | 186 |
| 3 | 1095.75 | 3201.2 | 3187.1 | 6200 | 567 | 3215.9 | 280 | 13 | 1 | 106 | 140 |
| 4 | 1461.00 | 3105.9 | 3091.8 | 6200 | 517 | 3120.5 | 272 | 13 | 1 | 111 | 187 |
| 5 | 1826.25 | 3015.1 | 3001.1 | 6200 | 458 | 3029.9 | 266 | 12 | 0 | 103 | 122 |
| 6 | 2191.50 | 2928.1 | 2914.0 | 6200 | 399 | 2942.9 | 261 | 13 | 1 | 101 | 119 |
| 7 | 2556.75 | 2843.9 | 2829.8 | 6200 | 343 | 2858.9 | 257 | 12 | 0 | 97 | 88 |
| 8 | 2922.00 | 2762.1 | 2748.0 | 6200 | 291 | 2777.3 | 253 | 12 | 0 | 96 | 81 |
| 9 | 3287.25 | 2682.2 | 2668.1 | 6200 | 248 | 2697.7 | 253 | 12 | 0 | 99 | 77 |
| 10 | 3652.50 | 2603.8 | 2589.7 | 6200 | 216 | shut | 251 | 13 | 1 | 101 | 89 |
| 11 | 4017.75 | 2292.2 | 2278.1 | 6200 | 174 | shut | 253 | 12 | 0 | 73 | 60 |
| 12 | 4383.00 | 1998.2 | 1984.1 | 6200 | 140 | shut | 253 | 12 | 0 | 67 | 51 |
| 13 | 4748.25 | 1714.5 | 1700.4 | 6200 | 114 | shut | 256 | 12 | 0 | 60 | 42 |
| 14 | 5113.50 | 1435.2 | 1421.1 | 6200 | 95 | shut | 286 | 12 | 0 | 60 | 37 |
| 15 | 5478.75 | 1155.4 | 1141.3 | 6200 | 82 | shut | 293 | 12 | 0 | 60 | 33 |

Columns as in the tables above, at each year's last report, from the `cb3d58f7` record. Average
reservoir pressure ends at **1141.3 psia**, so 15 years still come before the 1,000 psia endpoint.
The producer holds its 6200 Mscf/d target throughout; its lowest BHP is 1093.5 psia, far from the
500 psia limit. Cumulatives at 15 years: 33.97 Bscf of separator gas and 1.901 MMSTB of
condensate produced, 17.17 Bscf injected, 319 STB of water produced.

**What the switch changes.** A control replay on the same commit with the switch removed from
`case.json` (schema `/2`, a scratch worktree, not committed) reproduces the `a5fdc646` fixed-train
record exactly: 184 steps, 4 failed attempts, 1,294 Newton, worst balance
`6.384051631036567e-11`, the crossing at 3774.25 d. The comparison artifact is the control's
`SPE3_REPLAY_OUT` record, not its test result. The control reaches all 180 reports and writes the
record, then **exits 101 by design**: the replay's last assertion requires the engine's switch
time to equal the datum crossing, and with the switch removed the engine reports none
(`left: None`, `right: Some(3774.25)`). Any other failure, such as a step failure or a reached day
short of 5478.75 d, would be a real one. Against that control:

- **Through report 124 the two runs are identical**: every recorded field except wall time agrees
  to the last bit, as the latch requires. Report 125 is the first that differs.
- **Condensate falls on the 315 psia train**: 197.0 against 199.9 STB/d at report 125 (−1.5 %),
  growing to 81.7 against 85.6 STB/d at 15 years (−4.5 %). Cumulative condensate is 1.9015 against
  1.9074 MMSTB (−0.31 %).
- **Pressure moves very little**: the datum pressure at 15 years is 1155.40 against 1154.64 psia
  (+0.76 psi, +0.05 bar), with the separator-gas target the same on both trains. Steps and failed attempts are unchanged; Newton iterations differ by one.

These are the engine's own numbers on both trains. The separator flash on each train is verified
against the independent Julia flash; the reservoir run with the switch has no independent
reference yet (the 3-D JutulDarcy run #52 needs).

### With produced-gas recycle (#97)

The payload now recycles the producer's separator gas. Recorded on `9e05ecb0`, release, one core,
AMD EPYC 3251, with the same command as above. A first run on `458fa62a`, whose engine and payload
are the same, gave the identical record; its only failure was the crossing-window assertion, which
then still expected report 124 and is now (124, 125] (see below).

The run reaches **5478.75 d** (all 180 reports) without a step failure: 200 accepted steps, 21
failed attempts and 1,494 Newton iterations in accepted attempts. The worst relative component
balance is `2.5734606857662022e-11`. Wall time is 2,061 s with nothing else running (2,105 s for the first
run, alongside the frontend and compositional gates). Neither well ran at its BHP limit on
any accepted step. **The separator switch fired at 3804.6875 d** (report 125, 2476.27 psia), on
the same accepted state as the replay's own datum crossing; report 124 at 3774.25 d is 2502.49
psia.

| Year | Day | Datum, PV (psia) | Average, PV (psia) | Separator gas (Mscf/d) | Condensate (STB/d) | Injector BHP (psia) | Two-phase cells | Steps | Failed | Newton | Wall (s) |
|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|
| 1 | 365.25 | 3410.9 | 3396.9 | 6200 | 672 | 3425.5 | 299 | 12 | 0 | 65 | 378 |
| 2 | 730.50 | 3302.6 | 3288.5 | 6200 | 616 | 3317.2 | 290 | 12 | 0 | 95 | 132 |
| 3 | 1095.75 | 3202.0 | 3187.9 | 6200 | 567 | 3216.6 | 280 | 12 | 0 | 128 | 129 |
| 4 | 1461.00 | 3107.4 | 3093.3 | 6200 | 517 | 3122.0 | 274 | 13 | 1 | 94 | 161 |
| 5 | 1826.25 | 3017.5 | 3003.4 | 6200 | 459 | 3032.1 | 266 | 16 | 4 | 120 | 232 |
| 6 | 2191.50 | 2931.1 | 2917.0 | 6200 | 399 | 2945.9 | 262 | 16 | 5 | 134 | 227 |
| 7 | 2556.75 | 2847.6 | 2833.5 | 6200 | 343 | 2862.5 | 257 | 12 | 0 | 111 | 97 |
| 8 | 2922.00 | 2766.4 | 2752.3 | 6200 | 291 | 2781.5 | 255 | 15 | 3 | 146 | 167 |
| 9 | 3287.25 | 2687.0 | 2672.9 | 6200 | 248 | 2702.4 | 253 | 16 | 4 | 119 | 150 |
| 10 | 3652.50 | 2609.1 | 2595.0 | 6200 | 216 | shut | 253 | 16 | 4 | 150 | 162 |
| 11 | 4017.75 | 2296.9 | 2282.8 | 6200 | 173 | shut | 253 | 12 | 0 | 77 | 61 |
| 12 | 4383.00 | 2002.4 | 1988.3 | 6200 | 139 | shut | 253 | 12 | 0 | 68 | 51 |
| 13 | 4748.25 | 1717.9 | 1703.8 | 6200 | 113 | shut | 256 | 12 | 0 | 65 | 45 |
| 14 | 5113.50 | 1437.9 | 1423.8 | 6200 | 94 | shut | 286 | 12 | 0 | 62 | 37 |
| 15 | 5478.75 | 1157.3 | 1143.3 | 6200 | 81 | shut | 293 | 12 | 0 | 60 | 32 |

Columns as in the tables above, from the `9e05ecb0` record. Average reservoir pressure ends at
**1143.3 psia**, so 15 years still come before the 1,000 psia endpoint. The producer holds its
6200 Mscf/d target throughout; its lowest BHP is 1095.5 psia. Cumulatives at 15 years: 33.97 Bscf
of separator gas and 1.902 MMSTB of condensate produced, 17.17 Bscf injected, 317 STB of water
produced.

**What the recycle changes**, against the frozen-recycle record on `cb3d58f7` (same separator
switch, same engine apart from #97):

- **The first report is identical**, because the first step injects the seed. From report 2 the
  injector injects the producer's gas. On report 1 that gas differs from the seed by at most
  8.5e-12 in any mole fraction, which confirms the seed is the initial separator gas.
- **The recycled gas leans out in heavies as condensate drops out.** Its methane fraction rises from
  0.72186 (the seed) to 0.72239 at year 1, 0.72700 at year 5 and 0.72813 at year 10, and its C7+
  fraction falls from 1.73e-3 to 1.31e-3. At year 10 the largest difference from the seed in any
  mole fraction is 6.3e-3.
- **The reservoir holds slightly more pressure**: the datum ends cycling at 2609.1 against
  2603.8 psia (+5.3 psi). **The 2500 psia crossing moves one report later**, from report 124
  (3774.25 d) to report 125 (3804.6875 d), and the replay's crossing window moves with it, from
  (123, 124] to (124, 125] months. At 15 years the datum is 1157.3 against 1155.4 psia.
- **Condensate barely moves**: within 0.5 STB/d at every year-end shown during cycling. Cumulative
  condensate is 1.9020 against 1.9015 MMSTB (+0.03 %). Separator gas is on target in both runs.
- **The solve costs more during cycling**: 200 steps, 21 failed attempts and 1,494 Newton
  iterations against 184, 4 and 1,293. All 21 failed attempts are in years 4–10, while the
  injector is open (1, 4, 5, 0, 3, 4 and 4 a year); the blowdown years have none in either run. Each costs a step cut, not the run. All 21 had
  one cause and are gone since #273: see
  [Dependent-row rounding (#273)](#dependent-row-rounding-273), which is the current record.

The recycle has no independent reference yet: the 3-D JutulDarcy run #52 needs would have to
recycle the same way. The ledger oracle in `comp_spe3_gas_recycle_*` checks the mechanism on a
small box, not this run's answer.

### Recycle lag (#195)

The recycle injects the producer's separator gas from the previous accepted step
([Produced-gas recycle (#97)](#produced-gas-recycle-97)). This measures what that one-step lag does
to the replay, against a reference without it. **Verdict: ACCEPTED.** The explicit lag stays.
At monthly reports every observable is at least fifteen times inside its band. Under timestep
refinement, from k = 2 to k = 8, the datum gap at every year-end and the largest gap of each
observable over all reports halve each time the step halves, as a first-order lag should. Year-end
rate and cumulative gaps that are close to zero do not show a clean order, and from k = 1 to
k = 2 the late-time gaps fall more slowly (below).

**Baseline.** The replay above, rerun on `d9495cad` (master after #97 and #193) with the command in
[Reproducers](#reproducers), gives the `9e05ecb0` record exactly: 200 accepted steps, 21 failed
attempts, 1,494 Newton iterations, datum 2609.1 psia at the end of cycling, crossing at report 125
(3804.6875 d), 1.9020 MMSTB of condensate. Wall time 2,585 s, sharing the machine with the probe.

**Oracle.** A probe, in a scratch tree on `d9495cad` and not committed, runs two cases in lockstep:

- **Lagged.** The replay as authored. Each monthly report is split into k equal requests, each
  advanced by `step(target - now)`. At k = 1 this is the replay's own loop.
- **Lag-free.** On each step the lagged run accepted, the reference repeats the step from its own
  start. It injects the separator gas that the step's own production yields, and iterates until
  the injected composition changes by less than 1e-10 in every mole fraction. A test-only
  `step_lag_free` restores the run, train, wells, schedule cursor, switch latch and recycle state
  between passes. While the injector is shut in, the injected gas cannot matter, so one pass is
  taken.
- **One step sequence.** Every step is matched; the probe fails on a step it cannot match. When the
  reference's retry ladder cuts a step the lagged run took whole, the lagged run is restored and
  follows the reference's pieces. If the lagged run then cuts one of those, both runs are restored
  and the reference follows the lagged run's pieces, and so on until neither cuts. Temporal
  truncation of the rest of the solve is then common to both runs and cancels.
- **Starting guess.** At k = 2, 4 and 8 the iteration starts from the reference's last two
  converged compositions, extrapolated linearly in time. It saves a pass. It does not move the
  answer, because each step still iterates to the 1e-10 test.

```bash
# On d9495cad plus the probe diff (in PR #198); k = 1 without the guess, k = 2, 4, 8 with it
P195_K=<k> P195_EXTRAPOLATE=<0|1> P195_OUT=k<k>.json \
  cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib probe_195_recycle_lag -- --ignored --nocapture
```

**Why matching matters.** Matching re-steps a few steps of the replay, and that alone moves the
lagged run at k = 1 from the replay by up to 0.036 psi. It also moves cumulative condensate by
528 STB (0.028 %), fifty times the lag's own effect. An earlier version of the probe left seven
steps unmatched across the four runs, and each unmatched step put a jump of up to 37 STB into the
cumulative difference, more than its whole 15-year value. None of those numbers is used here.

**Monthly reports (k = 1), lagged minus lag-free, at year-ends:**

| Year | Datum (psi) | Condensate rate (%) | Cumulative condensate (%) | Cumulative condensate (STB) |
|---:|---:|---:|---:|---:|
| 1 | −0.007 | −0.0005 | −0.00008 | −0.2 |
| 2 | −0.033 | −0.0026 | −0.00087 | −4.2 |
| 3 | −0.053 | −0.0038 | −0.00162 | −11.3 |
| 4 | −0.062 | −0.0021 | −0.00199 | −17.8 |
| 5 | −0.061 | +0.0021 | −0.00163 | −17.5 |
| 6 | −0.059 | +0.0031 | −0.00105 | −12.9 |
| 7 | −0.058 | +0.0013 | −0.00072 | −9.8 |
| 8 | −0.061 | +0.0004 | −0.00062 | −9.2 |
| 9 | −0.063 | +0.0018 | −0.00052 | −8.2 |
| 10 | −0.064 | +0.0038 | −0.00035 | −5.8 |
| 11 | −0.058 | +0.0052 | −0.00015 | −2.6 |
| 12 | −0.050 | +0.0061 | +0.00003 | +0.6 |
| 13 | −0.042 | +0.0072 | +0.00020 | +3.6 |
| 14 | −0.033 | +0.0084 | +0.00035 | +6.5 |
| 15 | −0.024 | +0.0098 | +0.00049 | +9.4 |

Against the bands:

| Criterion | Band | Measured at k = 1 |
|---|---|---|
| Datum pressure at every year-end | ≤ 1 psi | 0.064 psi (year 10); 0.064 psi at any report |
| Condensate rate at every year-end | ≤ 0.5 % | 0.0098 % (year 15); 0.0098 % at any report |
| Cumulative condensate at 15 years | ≤ 0.1 % | 0.00049 %; 0.0020 % at any report (year 4) |
| 2500 psia crossing | same report | report 125 in both, on the same accepted state (3804.6875 d) |

The crossing has room. Report 124 is 2502.52 psia lagged and 2502.58 psia lag-free, so the lag
moves it by 0.06 psi against a 2.5 psi margin. At 15 years the lag-free run is 1157.38 psia and
1.90252 MMSTB.

**Refinement.** |lagged − lag-free| at k requests per month, and the ratio between successive k:

| Observable | Year | k = 1 | k = 2 | k = 4 | k = 8 | 1→2 | 2→4 | 4→8 |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| Datum (psi) | 1 | 0.0066 | 0.0033 | 0.0016 | 0.0008 | 2.00 | 2.00 | 2.00 |
| | 2 | 0.0333 | 0.0171 | 0.0086 | 0.0043 | 1.95 | 1.98 | 1.98 |
| | 5 | 0.0613 | 0.0329 | 0.0165 | 0.0083 | 1.87 | 2.00 | 1.98 |
| | 10 | 0.0642 | 0.0362 | 0.0182 | 0.0092 | 1.78 | 1.99 | 1.98 |
| | 15 | 0.0239 | 0.0136 | 0.0069 | 0.0035 | 1.75 | 1.98 | 1.98 |
| | largest, any report | 0.0643 | 0.0362 | 0.0183 | 0.0092 | 1.78 | 1.98 | 1.99 |
| Condensate rate (%) | 2 | 0.0026 | 0.0013 | 0.0007 | 0.0003 | 1.95 | 1.98 | 1.98 |
| | 5 | 0.0021 | 0.0011 | 0.0006 | 0.0003 | 1.85 | 1.87 | 1.95 |
| | 8 | 0.00038 | 0.00023 | 0.00008 | 0.00004 | 1.66 | 2.88 | 2.03 |
| | 10 | 0.0038 | 0.0025 | 0.0013 | 0.0006 | 1.53 | 1.99 | 1.96 |
| | 15 | 0.0098 | 0.0068 | 0.0035 | 0.0018 | 1.45 | 1.92 | 1.97 |
| | largest, any report | 0.0098 | 0.0068 | 0.0035 | 0.0018 | 1.45 | 1.92 | 1.97 |
| Cumulative condensate (%) | 2 | 0.00087 | 0.00041 | 0.00021 | 0.00010 | 2.09 | 2.00 | 2.00 |
| | 4 | 0.00199 | 0.00107 | 0.00054 | 0.00027 | 1.86 | 1.98 | 1.98 |
| | 10 | 0.00035 | 0.00017 | 0.00009 | 0.00005 | 2.03 | 1.89 | 1.99 |
| | 11 | 0.000151 | 0.000045 | 0.000026 | 0.000013 | 3.36 | 1.74 | 2.03 |
| | 15 | 0.00049 | 0.00038 | 0.00020 | 0.00010 | 1.28 | 1.94 | 1.98 |
| | largest, any report | 0.00199 | 0.00107 | 0.00054 | 0.00027 | 1.86 | 1.97 | 1.98 |

Rows are a selection; the records hold every report. Over all fifteen year-ends, the ratios are:

| Observable | 1→2 | 2→4 | 4→8 |
|---|---:|---:|---:|
| Datum | 1.75–2.00 | 1.98–2.01 | 1.98–2.00 |
| Condensate rate | 1.45–2.00 | 1.87–2.88 | 1.91–2.07 |
| Cumulative condensate | 0.43–3.36 | 1.74–2.19 | 1.96–2.10 |

- **What is first order.** From k = 2 to 8, the datum gap at every year-end and the largest gap of
  each observable over all reports halve within a ratio of 1.92 to 2.01. That is what a one-step lag
  should do, so the reference and the step sequences are consistent.
- **What is not, and why.** Year-end rate and cumulative gaps spread more widely, and the extremes
  are where the signed gap is near zero. The year-8 rate gap is 0.0004 %, at a local minimum
  of the rate gap, and the year-11 and year-12 cumulative gaps straddle its sign change. A ratio
  of two near-zero differences does not measure the order. These entries are at least 200 times
  inside their bands.
- **Monthly steps are at the edge of the first-order range for late-time quantities.** From k = 1
  to 2 the datum still halves to within 1.75. The largest rate gap, at year 15, falls by only 1.45.
- **The 15-year cumulative is a remainder of cancellation.** The rate difference is negative to
  about year 4 and positive after it. The largest year-end deficit is −17.8 STB, at the end of
  year 4; the deepest at any report is −18.6 STB, at report 53. The cumulative difference then
  changes sign between years 11 and 12 and ends at +9.4 STB. A small change in where it crosses
  zero moves that end value a lot: its ratio is 1.28 from k = 1 to 2, against 1.86 for the year-4
  year-end deficit. Its magnitude is still within 0.1 % at every k, by a factor of more than 200.
- **The crossing is on report 125 at every k.** Within that report the crossing day moves with the
  step: 3804.69, 3789.47, 3781.86 and 3778.05 d at k = 1, 2, 4 and 8.

**Controls and cost:**

| k | Steps (both runs) | Both restored | Unmatched | Lag-free passes (max per step) | Worst final change | Wall (s) |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 250 | 3 | 0 | 662 (5) | 8.4e-11 | 10,230 |
| 2 | 381 | 1 | 0 | 723 (6) | 1.0e-10 | 9,972 |
| 4 | 747 | 0 | 0 | 1,230 (4) | 9.8e-11 | 14,864 |
| 8 | 1,474 | 1 | 0 | 2,416 (3) | 4.9e-11 | 25,578 |

- **Every lag-free step with the injector open converged.** None reached the 60-pass cap, so no
  part of the verdict is INCONCLUSIVE. "Worst final change" is the largest change of injected
  composition on the last pass. "Both restored" counts the steps where the lagged run could not
  take the reference's pieces and both runs were restored; each resolved in two rounds.
- **The k = 4 run is reproducible.** It never needed both runs restored, and it reproduces an
  earlier k = 4 run bit for bit.
- **What the lag error is per step.** On the first pass, the gas the previous step made differs
  from the step's own by a median 1.7e-5 in any mole fraction at k = 1 (at most 2.2e-4). With the
  extrapolated guess, the first pass is off by a median 5.8e-7 at k = 2 and 3.6e-8 at k = 8.
- **The sign.** The lag lowers the datum pressure by up to 0.064 psi through cycling. The gap then
  narrows through blowdown, to 0.024 psi at 15 years.
- **The lag is small next to the monthly step itself.** The lagged run's own answer moves more
  with k than the lag does. Cumulative condensate is 1.90253, 1.90470, 1.90609 and 1.90679 MMSTB
  at k = 1, 2, 4 and 8, a 0.22 % change against the lag's 0.00049 %. The year-10 datum is 2609.15
  against 2609.26 psia.

### Dependent-row rounding (#273)

**Cause of the 21 failed attempts.** SPE3's last component is computed as `1 - sum(z)`, so it carries
an absolute error of a few units of `f64::EPSILON`. It is a trace in the cells swept by recycled gas
(the recycled stream holds 4e-10 of it at year 5), and there the convergence test asked its balance for less than that error. Newton reached the
rounding floor just above 1e-8 and hovered until its budget ran out. The test now leaves out of that
one row what rounding alone can put there
([C10 / #273](COMPOSITIONAL_VALIDATION.md#c10--273--rounding-in-the-dependent-row-2026-12-24)).
The 1e-8 tolerance, the row scaling, the flash and the timestep ladder are unchanged.

**Record.** The replay on `421e7fa`, against its parent `a1d0e4f`, which gives the `9e05ecb0` record
above. Same machine and command; release, one thread, Intel Xeon at 2.30 GHz, rustc 1.97.0:

| | `a1d0e4f` | `421e7fa` |
|---|---:|---:|
| Accepted steps | 200 | 180 |
| Failed attempts | 21 | **0** |
| Newton iterations in accepted attempts | 1,494 | 1,054 |
| Worst relative component balance, any report | 2.6e-11 | 9.7e-11 |
| Separator switch | 3804.6875 d, 2476.27 psia | 3804.6875 d, 2476.25 psia |
| Condensate produced (MMSTB) | 1.9020 | 1.9017 |
| Wall time, with other jobs running (s) | 383 | 231 |

Year-end values, and steps / failed attempts / Newton iterations in the year:

| Year | Datum before (psia) | Datum now (psia) | Condensate before (STB/d) | Condensate now (STB/d) | Solve before | Solve now |
|---:|---:|---:|---:|---:|---:|---:|
| 1 | 3410.94 | 3410.94 | 671.67 | 671.67 | 12 / 0 / 65 | 12 / 0 / 65 |
| 2 | 3302.56 | 3302.56 | 616.11 | 616.11 | 12 / 0 / 95 | 12 / 0 / 84 |
| 3 | 3202.02 | 3202.02 | 567.04 | 567.04 | 12 / 0 / 128 | 12 / 0 / 84 |
| 4 | 3107.41 | 3107.41 | 517.16 | 517.14 | 13 / 1 / 94 | 12 / 0 / 73 |
| 5 | 3017.50 | 3017.48 | 458.84 | 458.81 | 16 / 4 / 120 | 12 / 0 / 72 |
| 6 | 2931.14 | 2931.12 | 399.08 | 399.12 | 16 / 5 / 134 | 12 / 0 / 73 |
| 7 | 2847.62 | 2847.60 | 343.31 | 343.40 | 12 / 0 / 111 | 12 / 0 / 72 |
| 8 | 2766.38 | 2766.37 | 291.03 | 291.23 | 15 / 3 / 146 | 12 / 0 / 72 |
| 9 | 2686.97 | 2686.95 | 247.99 | 248.23 | 16 / 4 / 119 | 12 / 0 / 72 |
| 10 | 2609.12 | 2609.10 | 215.56 | 215.75 | 16 / 4 / 150 | 12 / 0 / 68 |
| 11 | 2296.93 | 2296.92 | 173.47 | 173.57 | 12 / 0 / 77 | 12 / 0 / 72 |
| 12 | 2002.37 | 2002.37 | 139.27 | 139.33 | 12 / 0 / 68 | 12 / 0 / 67 |
| 13 | 1717.92 | 1717.92 | 113.13 | 113.17 | 12 / 0 / 65 | 12 / 0 / 60 |
| 14 | 1437.90 | 1437.89 | 93.94 | 93.97 | 12 / 0 / 62 | 12 / 0 / 60 |
| 15 | 1157.35 | 1157.35 | 81.07 | 81.09 | 12 / 0 / 60 | 12 / 0 / 60 |

Every report is now one step. **What moved, and why:**

- **The answer moves because the steps are longer, not because the test is looser.** Over all
  reports the datum moves by at most 0.016 psi and the condensate rate by at most 0.10 %. Up to the
  first step the parent had to cut (report 48) the two runs take the same steps, and the datum agrees
  to 2e-12 relative and the condensate rate to 2e-9.
- **On one step sequence the two agree.** A scratch probe (not committed) ran both tests in lockstep
  over the 200 steps the old test accepted: the old one failed 21 attempts and the new one none. The
  datum never differed by more than 1.8e-9 bar, and the producer's gas and condensate rates by no
  more than 7.4e-9 relative.
- **The component balance is looser by a factor of about four**, 9.7e-11 at worst. That is ten times
  inside the replay's 1e-9 bound. The parent often took further iterations only to chase the
  dependent row, and these also tightened the other rows below the 1e-8 they are asked for.
- Both wells hold their targets on every step, as before. Separator gas is on target in both runs.

The bands elsewhere on this page (the recycle lag, the depletion comparisons) were measured on the
earlier step sequence and are not re-measured here; the movement above is inside them (1 psi on the datum and 0.5 % on
the condensate rate for the lag).

**Since #275** the rate wells start at the BHP that meets their target. On `47ca23b` the replay takes
the same 180 steps, with 702 Newton iterations instead of 1,054 and still no failed attempt. Pressures
move by at most 2.5e-8 bar, and the worst component balance is 1.9e-10
([C10 / #275](COMPOSITIONAL_VALIDATION.md#c10--275--rate-wells-start-at-the-bhp-that-meets-their-target-2026-12-29)).

### Reproducers

```bash
# The replay (about 4 min on a 2.30 GHz Xeon; 32-35 min on an EPYC 3251 before #263 and #273);
# writes the record and, on a failure, the failing call's starting checkpoint (the record gives
# that call's request). SPE3_LAST_DAY=<day> runs to that report and
# fails unless it gets there:
SPE3_REPLAY_OUT=replay.json SPE3_SEED_OUT=seed.json \
  cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib comp_spe3_full_horizon_replay -- --ignored --nocapture
# The #164 regressions step through both frozen checkpoints, at 2937.21875 d and 4109.0625 d:
cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib comp_spe3_seed_ -- --ignored --nocapture
```
