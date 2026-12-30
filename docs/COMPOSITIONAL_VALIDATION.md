# Compositional validation

Owning document for the compositional model's fluid dataset, numerical acceptance contract,
oracles and gate results. Created by task **C0** of the
[compositional fluid execution plan](COMPOSITIONAL_FLUID_EXECUTION_PLAN_2026-09-14.md), whose
[2026-09-16 corrections](COMPOSITIONAL_FLUID_EXECUTION_PLAN_2026-09-14.md#plan-corrections--2026-09-16)
pin the dataset and oracle recorded here. Tracking issue:
[#29](https://github.com/sergeyfarin/ressim/issues/29).

**Every claim here names what it does and does not cover.** The status table in section 7 records
the state of each task and the completion records in section 8 record how each one was measured.
C0–C12 are complete and **`NATIVE-COMPOSITIONAL-READY` is declared** (2026-09-18), with one
residual stated in the declaration rather than hidden: ResSim's surface-rate control on a mixture is
validated as a *conversion* (8e-6 against OPM's own flash) but not end to end against a simulator,
because **no rate-controlled fixture in `flowexp_comp` converges in the timestep**. That is an
oracle limitation, not a ResSim defect; §8's C12 record says what it does and does not leave open.

At matched temporal resolution the two simulators agree to **0.0074 bar** and **0.0014%**. A
previously reported 1.29× connection-rate defect was **retracted** — see
[`COMPOSITIONAL_C12_FORENSICS.md`](COMPOSITIONAL_C12_FORENSICS.md). C13 is complete (status
table, section 7). C14's rate-control performance subtask (#48) is complete and recorded in §8;
the rest of the C14 release matrix has not started; it is tracked as #155 (browser runtime
budget) and #156 (native/WASM execution parity). C10's sparse and iterative linear routes landed
under #49.

## Scope this document governs

Isothermal hydrocarbon compositional flow (**V1**): Peng–Robinson EOS, 2 or 3 components, one or
two hydrocarbon phases, phase appearance and disappearance, composition-dependent density and
viscosity, component-conservative fully implicit transport. Cartesian geometry, one fluid region,
constant prescribed temperature, no water, no hydrocarbon capillary pressure, zero gravity until
C9's own subtask enables it. Immiscible water is the separate V1b extension (C15), implemented
under [#46](https://github.com/sergeyfarin/ressim/issues/46) and recorded in §8.

CO2 appears in the fluid below as a PR-EOS component of a hydrocarbon system at fixed temperature.
This is **not** aqueous CO2. Brine, CO2 dissolution and any storage application remain out of
scope and would need a different thermodynamic model, not a parameter change.

## 1. The pinned fluid

The binary, ternary and SPE5 systems are sourced entirely from the installed OPM 2026.04 packages.
SPE3's nine-component characterization is sourced from published tables; see
[SPE3 validation](SPE3_VALIDATION.md) for its OPM PTFlash/JutulDarcy admission, volume translations,
three-stage separator and dew-point crossing contracts (#51). No property was fitted by ResSim.
Each carries its own temperature
(`FluidSpecification::reservoir_temperature_k`); there is no crate-wide one (#45).

### Ternary (N=3) — `Opm::ThreeComponentFluidSystem`

`/usr/include/opm/material/fluidsystems/ThreeComponentFluidSystem.hh`, owned by
`libopm-common-dev 2026.04-1~noble`, © SINTEF Digital 2022, GPL-2+. Used unmodified.

| Index | Component | Source header | MW [kg/mol] | Tc [K] | pc [Pa] | Vc [m³/kmol] | ω |
| --- | --- | --- | --- | --- | --- | --- | --- |
| 0 | CO2 | `components/SimpleCO2.hpp` | 0.044 | 304.10 | 7.38e6 | 9.412e-2 | 0.224 |
| 1 | C1 (methane) | `components/C1.hpp` | 0.0160 | 190.6 | 4.60e6 | 9.863e-2 | 0.011 |
| 2 | C10 (n-decane) | `components/C10.hpp` | 0.142 | 617.7 | 2.10e6 | 6.098e-1 | 0.488 |

`SimpleCO2::criticalTemperature()` is written as `273.15 + 30.95`.

### Binary (N=2) — `ressim::TwoComponentFluidSystem`

C1 and C10 only, components 1 and 2 above with the same values. Declared in
`tools/opm_compositional/two_component_fluid_system.hh` because OPM ships no two-component
system and its stability test cannot handle `z = 0` (see §4). It delegates every property to
OPM's own component classes and introduces no data.

### SPE5 (N=6) — `ressim::Spe5HydrocarbonFluidSystem` over `Opm::Spe5FluidSystem` (#45)

`/usr/include/opm/material/fluidsystems/Spe5FluidSystem.hpp`, `libopm-common-dev 2026.04-1~noble`,
citing Killough & Kossack (1987). Its six hydrocarbons in the header's order, `H2OIdx` dropped:
water is not part of this model. `tools/opm_compositional/spe5_fluid_system.hh` declares them as a
PTFlash system and delegates every property to the header, offset by one; `pinned::spe5()` writes
each constant as the header's own expression in the header's evaluation order, and the fixture
test holds every one to 4 ulp.

| Index | Component | MW [kg/mol] | Tc [K] | pc [Pa] | Z_c | ω |
| --- | --- | --- | --- | --- | --- | --- |
| 0 | C1 | 16.04e-3 | 343.0·5/9 | 667.8 psia | 0.290 | 0.0130 |
| 1 | C3 | 44.10e-3 | 665.7·5/9 | 616.3 psia | 0.277 | 0.1524 |
| 2 | C6 | 86.18e-3 | 913.4·5/9 | 436.9 psia | 0.264 | 0.3007 |
| 3 | C10 | 142.29e-3 | 1111.8·5/9 | 304.0 psia | 0.257 | 0.4885 |
| 4 | C15 | 206.00e-3 | 1270.0·5/9 | 200.0 psia | 0.245 | 0.6500 |
| 5 | C20 | 282.00e-3 | 1380.0·5/9 | 162.0 psia | 0.235 | 0.8500 |

psia is `x · 6894.7573` Pa as the header writes it. The critical volume is `Z_c R T_c / p_c` with
OPM's `R = 8.314472`, in m³/mol in the header and m³/kmol here.

**Interactions** are the header's `interactionCoefficient`: `k(C1, C15) = k(C1, C20) = 0.05`,
`k(C3, C15) = k(C3, C20) = 0.005`, zero for every other pair.

**EOS** is `PRCORR` (`EosVariant::PengRobinsonCorrected`). `Spe5FluidSystem` builds its
parameters with `PengRobinsonParamsMixture<…, useSpe5 = true>`; that template flag is unused in
the 2026.04 header, and the SPE5 relation it names is the body's `f(w)` switch to the 1978
quartic above `w = 0.49`, which is exactly `PRParams::calcOmegaA(modified = true)`. C15 and C20
take the quartic; no component sits at 0.49, so the header's `< 0.49` and PRParams' `<= 0.49`
agree. One difference is recorded rather than reproduced: the SPE5 mixture truncates
`Omega_A = 0.4572355` and `Omega_B = 0.0777961`, while PRParams, and so PTFlash and this crate,
use `0.457235529` and `0.077796074` — 6e-8 and 3e-7 relative. ResSim follows the flash oracle.

**Temperature** is 160 °F, `(160 + 459.67) · 5/9 = 344.261 K`, the reservoir temperature of
Killough, J.E. & Kossack, C.A. (1987), *Fifth Comparative Solution Project: Evaluation of Miscible
Flood Simulators*, SPE 16000, Ninth SPE Symposium on Reservoir Simulation. The header takes
temperature from its caller and does not carry it. The fixture's initial oil (`0.50, 0.03, 0.07,
0.20, 0.15, 0.05`), injection gas (`0.77, 0.20, 0.03`) and 4000 psia initial pressure are from
the same paper.

**Not carried:** the header's constant phase viscosities (0.0170 cP gas, 0.208 cP oil, 0.7 cP
water). Viscosity is LBC for every pinned fluid, and the fixture's SPE5 viscosities are OPM's LBC.

### Binary interaction matrix

All zeros, for the binary and ternary. `ThreeComponentFluidSystem::interactionCoefficient()` returns `0.0`
unconditionally. This is that source's explicit modelling choice, which is what makes it citable.
Zero BIPs are never a default, and a future fluid with nonzero BIPs needs its own source.

### EOS variant and constants

`CompositionalConfig::EOSType::PR` — unmodified Peng–Robinson. From
`/usr/include/opm/material/eos/PRParams.hpp`:

```text
Omega_A(T, i) = 0.457235529 * [1 + f(w_i) * (1 - sqrt(T/Tc_i))]^2
Omega_B        = 0.077796074
f(w)           = 0.37464 + 1.54226 w - 0.26992 w^2
m1, m2         = 1 + sqrt(2), 1 - sqrt(2)
```

`PRCORR` swaps `f(w)` for a quartic when `w > 0.49`. C10's `w = 0.488` sits just under that, so
PR and PRCORR coincide on this fluid. That coincidence is not a reason to leave the variant
unpinned — the binary and ternary are PR. SPE5 is PRCORR (above), and the fixture records the
variant per system.

Fugacity coefficient, from `eos/CubicEOS.hpp`:

```text
ln phi_i = -ln(Z - B) + (Bi/B)(Z - 1)
           + [ln((Z + m2 B)/(Z + m1 B)) * A / ((m1 - m2) B)] * ((2/A) sum_j A_ij y_j - Bi/B)
```

Root labelling, from `CubicEOS::computeMolarVolume`: with three real roots, the largest `Z` is the
gas branch and the smallest the liquid branch; with one real root, that root serves both. This is
*labelling*, not a stability decision — C2's requirement that two algebraic roots are not two
coexisting phases stands.

### Viscosity

Lohrenz–Bray–Clark, `/usr/include/opm/material/viscositymodels/LBC.hpp`, citing Lohrenz, Bray &
Clark, JPT 16.10 (1964), with OPM's noted correction of the paper's `-0.40758` typo to `-0.040758`.
Coefficients `{0.10230, 0.023364, 0.058533, -0.040758, 0.0093324}`. It consumes `criticalVolume()`
as **m³/kmol** (it divides by 1000 to reach m³/mol), which is why the tables above carry that unit.
LBC also reads the compressibility factor off the fluid state; it is not derived internally.

### Conditions

| | |
| --- | --- |
| Reservoir temperature | 423.15 K (150 °C) for the binary and ternary; 344.261 K (160 °F) for SPE5 |
| Second fixture isotherm | 333.15 K (60 °C) — proves temperature reaches the EOS |
| Pressure envelope | 10–500 bar (1e6–5e7 Pa) |
| Surface conditions | 1 atm (101 325 Pa) and 288.71 K, a single equilibrium stage — pinned by C5, see §6 |

## 2. Symbol and unit conventions

The two that have already caused confusion in the source material:

- **`beta` is the vapour mole fraction.** OPM's `L` is the **liquid** mole fraction and its
  `rachfordRice_g_` solves for `L`. `beta = 1 - L`. The fixture writes both fields out so nothing
  downstream infers which is which.
- **The gas constant differs from the oracle's.** OPM's `Constants.hpp` uses the superseded
  `R = 8.314472`; ResSim uses the exact SI `8.31446261815324`. The difference is **+1.128e-6
  relative**, an order of magnitude above the 1e-7 density target. It is handled by an exact
  conversion rather than a widened tolerance, because the dependence is analytic: `A_i = Omega_A
  p_r / T_r^2` and `B_i = Omega_B p_r / T_r` contain no `R`, so `Z`, `A`, `B` and every fugacity
  coefficient are `R`-independent, and only `V_m = Z R T / p` and its reciprocal carry the factor,
  linearly. A C2 test asserts the uncorrected density discrepancy is that ratio and nothing else,
  which turns the mismatch into a check on where `R` enters. LBC viscosity depends on `R`
  non-linearly through the reduced density, so C5 must handle it separately.
- **Flash phase fraction is not saturation.** `S_vapour = (beta/cV) / v_mixture` with
  `v_mixture = (1-beta)/cL + beta/cV`. Never set `S_vapour = beta`.

Unit boundaries are as specified in the plan: SI inside the thermodynamics kernel (Pa, K, mol, m³,
kg/mol, J/(mol·K)); m, mD, bar, cP, day outside it; `p_Pa = 1e5 * p_bar`;
`df/dp_bar = 1e5 * df/dp_Pa`; `mu_cP = 1e3 * mu_Pa_s`. The fixture is SI throughout and states its
units in its own `units` field.

## 3. Oracles

### 3a. Thermodynamic oracle — AVAILABLE

OPM's PTFlash / CubicEOS / LBC stack, called directly through a header-only harness. No OPM build,
no link against `flow`, no MPI.

```bash
bash scripts/validate-compositional.sh all        # the whole compositional gate
bash scripts/validate-compositional.sh thermo     # tests only, ~20 s
bash tools/opm_compositional/generate.sh          # regenerate the fixture
bash tools/opm_compositional/generate.sh --check  # verify the committed fixture reproduces
```

| | |
| --- | --- |
| Harness | `tools/opm_compositional/ptflash_harness.cpp`, `two_component_fluid_system.hh`, `spe5_fluid_system.hh` |
| Fixture | `opm/compositional/ptflash_fixtures.json` |
| Provenance | `opm/compositional/manifest.json` — compiler, package versions, sha256, source commit |
| OPM | `release/2026.04/final`, self-built into a private prefix since #166 (opm-common `0ea62974`); the `2026.04-1~resolute` packages before. `libdune-common-dev` 2.11.0-1 |
| Compiler | `g++ (Ubuntu 15.2.0-16ubuntu1) 15.2.0` on Ubuntu 26.04, `-std=c++20` (C++17 does not compile) |

**Re-baselined 2026-10-29** from Ubuntu 24.04 / g++ 13.3 / `2026.04-1~noble` to the environment
above. The OPM release is the same; the packaging, Dune and the compiler are not. The fixture
moved by at most 3e-8 relative outside the derivatives, and twelve states changed the method or
tolerance rung OPM reached them on (`method_used`, `flash_tolerance_used`). The two counts below
that depend on it are now **18** dew-sweep states at the 1e-9 rung and a derivative split of
**24 / 9** OPM-checked / difference-checked (26 / 7 in the #75 record). Every worst gap the #75
record quotes reproduced unchanged and no bound moved. The prose below is #75's measurement on
the noble build; the per-file account is in
[`opm/compositional/README.md`](../opm/compositional/README.md#build-environment).

**Flashed states: 47** — 29 two-phase, 15 single-liquid, 3 single-vapour — across both fluid
systems, two isotherms, a 10–500 bar pressure traverse that crosses a phase boundary, composition
sweeps from light-rich to heavy-rich, and trace-component states at 1e-6. Each carries
`L`/`beta`, `x`, `y`, per-phase molar volume, molar and mass density, Z factor, EOS `A`/`B`,
fugacity coefficients, LBC viscosity, and analytic derivatives of `L`, `x`, `y`, molar density,
mass density and viscosity with respect to `u = [p_Pa, z_0 .. z_(N-2)]`.

**Flash-free EOS states: 21**, added during C2 (schema `/2`). These evaluate OPM's cubic directly
at a given `(p, T, x)` with no stability test, and report both extreme roots. They exist because
**none of the 47 flashed states has three real roots** — at 150 °C every one is monotonic, so a
port could get the root-labelling rule completely wrong and still reproduce the entire flashed
fixture. C2 requires a multi-root state explicitly, and seven of these are genuinely multi-root:
pure n-decane below its vapour pressure at `T_r = 0.685`, plus C10-rich binary and ternary
mixtures in the same region. Pure methane is supercritical there and gives one root at every
pressure, which is the contrast that makes the test meaningful. They also cover pure components,
which PTFlash cannot flash at all (§4, limit 1) but the EOS evaluates without difficulty.

**SPE5, added with schema `/3` (#45): 29 flashed states** — 13 two-phase, 15 single-liquid, 1
single-vapour — and 8 flash-free EOS states (pure n-hexane through its vapour pressure, pure C20
on the PRCORR branch, the ideal-gas limit). The flashed states are the initial oil depleted
through its bubble point (20–276 bar), the oil diluted 10–90% with injection gas at 3000 and
4000 psia, the injection gas at 4000 psia, and two `STCOND 15.0 1.0` surface streams; #75 added
a third, the injection gas itself (`spe5_stcond_gas`), making 30 states and 14 two-phase. The
binary and ternary sections are byte-identical to schema `/2` apart from two keys every system
now carries: `eos` and `flash_tolerance`.

SPE5 is flashed at **1e-12**, not 1e-9. At 1e-9 `spe5_oil_p150` — 4% vapour just below the
bubble point, where OPM's `ssi+newton` throws and its plain `ssi` fallback answers — converges
far enough for the split but not for its derivatives, which then sit 9e-10 from the tighter
answer; at 1e-12 OPM moves onto ResSim's to 2e-12. Newton cannot reach 1e-12 on most two-phase
SPE5 states, so `method_used` records `ssi` for them.

Three things SPE5 found:

- **A test invariant that was only true of light fluids.** "The liquid has the larger molar
  density" holds for every C0 state and fails at SPE5 near its bubble point, where the methane
  vapour has more moles per m³ than the C10–C20 oil and a fifth of its mass density. ResSim and
  OPM agree on both densities; the tests now compare mass density, and the saturation-versus-`beta`
  test follows the molar volumes instead of assuming their order.
- **A flash ResSim could not converge** — fixed by #75, below. The injection gas with its 1e-6
  heavy traces condenses a 1.6e-6 liquid fraction at surface conditions. OPM resolved it; ResSim
  returned `NotConverged` at residual 5.5e-9 after 5000 iterations (target 1e-11), so the state
  was left out of the fixture, and the separator stream after breakthrough, equal moles of oil and
  gas, went in beside it. It is back as `spe5_stcond_gas`.
- **Derivatives near the critical region agree to 1e-8, not 1e-9.** At `spe5_mix3000_g9` (90%
  injection gas at 3000 psia) `dbeta/dz` reaches 6.5 and ResSim and OPM differ by 3–6e-9 on
  every column. The gap does not move between OPM tolerances 1e-9 and 1e-12, and a centred
  difference on ResSim's flash is noisier (5e-8), so neither side can be preferred. SPE5's
  derivative bound is 1e-8; the binary and ternary keep 1e-9 and 2e-9.

**Near-dew-point flash (#75, schema `/4`).** The stalled state was not a slow substitution. On
`spe5_dew_p20_t3e-5` `K` stopped moving at roundoff after 10 iterations while the residual sat at
5.2e-11 for the remaining 4990. The floor was the Rachford-Rice root: carried in `beta` with
`beta` near one, the heavy components' liquid denominators `1 + beta (K_i - 1)` are differences
of nearly equal numbers, and one ulp of `beta` is a 1e-9 relative error in `x_i` when the liquid
fraction is 1e-7. The flash now carries the root in `L = 1 - beta` whenever `beta > 0.5`, solving
the same equation with every `K_i` inverted, and ends a Rachford-Rice solve on a converged Newton
step as well as on a closed bracket. Substitution itself is unchanged. GDEM acceleration
(Crowe & Nishio; Michelsen & Mollerup ch. 10) was tried first: alone it did not fix the stall
(8 of 72 sweep states still failed, one newly), and with the root fix it only cut iteration
counts, which is C14's question, so it is not in.

The fixture gained a separate `spe5_dew_sweep` block: SPE5's injection gas with all three
heavies at the same trace `t` = 1e-7 to 1e-3 in half-decade steps, at `STCOND` and at 160 °F
from 10 to 276 bar, 72 states. It sits outside `systems` so the fixture-wide tests do not iterate
it; `comp_domain_spe5_dew_sweep_matches_the_oracle` gates it on phase state, `L`, `x` and `y` at
the fixture's 1e-8 bounds, and on derivatives against whichever oracle each state can support:
1e-8 against OPM, 2e-8 against the five-point difference (below).

**The sweep's derivative gap was OPM's `L`, not ResSim's derivatives** (#75 follow-up). A step
from the dew point the two first differed on `dbeta/dz` by up to 2.4e-6 relative (at
`spe5_dew_stcond_t3e-6`), and on `dx`, `dy` and the molar densities by up to 7.9e-6. Every gap
above 1e-8 was on one of the 7 states OPM answered with plain `ssi`, and on those OPM's own result
does not close its own mass balance: `L x + (1 - L) y` misses the heavies' `z` by 3.7e-6 relative
at `spe5_dew_stcond_t3e-6`, and the derivative gap follows that miss state by state (2.4e-6,
1.2e-6, 4.9e-7, 2.4e-7, ...). The cause is in `PTFlash::solveRachfordRice_g_`. Its Newton runs in
`V` from the midpoint of the pole window, so near `V = 1` it nearly always steps outside the window
and falls back to bisection in `L`. That bisection stops at an *absolute* half-width of 1e-10, a
relative error of up to 1.7e-5 when `L` is 6e-6. Plain `ssi` returns that `L` unchanged
(replaying OPM's routine in Python on the `K` it reports gives OPM's `L` to seven digits, 3.7e-6
from the exact root of the same `K`), and `updateDerivatives_` linearizes at it. `ssi+newton`
solves `L` along with `x` and `y` in its Newton step, so those 26 states close mass balance to
roundoff. The tolerance rung does not matter: the 7 `ssi` states were all solved at 1e-12, and
the 1e-9-rung states are all `ssi+newton`.

The independent oracle is a centred five-point difference of ResSim's flash. Each perturbed flash
is started from the base state's `K`, with a step a fraction of the smaller perturbed feed. Over
the 7 states the worst gap is 1.4e-8 at 1e-2 (truncation), 4.2e-9 at 5e-3, 6.9e-9 at 3e-3,
6.4e-9 at 2e-3 and 1.0e-8 at 1e-3 (roundoff). On `spe5_dew_stcond_t3e-6` the difference sits
within 3e-9 of ResSim on every column across the plateau and 4e-7 to 2.4e-6 from OPM. Started
cold, the perturbed flashes add up to 3.5e-7 of iteration-path noise at `spe5_dew_p20_t1e-3`,
which is why the gate warm-starts them. Verdict: an **oracle limit**. ResSim's derivatives are
right and OPM's plain-`ssi` references are not, to that extent. The gate now checks derivatives
against OPM on the states whose reference closes its mass balance to 1e-12 (24 on the current
oracle build; `dbeta`, `dx`, `dy`, `dcL`, `dcV`; worst 1.9e-9), and `dL/du` against the difference
at a 5e-3 step on the other 9. The smallest-step stencil floor moved from 1.0e-8 to 1.6e-8 when the
near-critical switch was moved to `beta ~ 1e-8` (#93), so that difference-only bound is 2e-8; the
OPM-checked bound stays 1e-8. The same bisection floor is in the flash comparison too: the sweep's
worst |ΔL| of 3.7e-11 (`spe5_dew_stcond_t3e-5`) is OPM's error, 4.7e-7 relative.

The derivative pass still forms the liquid denominators as `1 + beta (K_i - 1)`, as the flash did
before #75. `FlashState` carries only `beta`, so the derivatives inherit a relative error of
ulp(`beta`) / `L` in the heavies' `x`: 1e-9 at the sweep's smallest `L`, 1.1e-7. The measured
gaps do not show it above 2e-9, and they do not scale with `1/L`: `spe5_dew_stcond_t1e-4`, at
`L` = 2.9e-4, is the worst at 1.9e-9. So it is left as it is. Carrying `L` in the state would
remove it if a tighter bound is ever needed.

PTFlash cannot resolve most of the sweep at SPE5's 1e-12: neither method converges on 21 of the
72, nor on `spe5_stcond_gas`. The harness therefore takes a tolerance ladder — 1e-12, then 1e-9 —
and writes the rung each state was solved at as `flash_tolerance_used`; that new per-state key is
why the schema is `/4`. Every other state, binary and ternary included, keeps its old tolerance.

| Measure | Before (8729b89) | After |
|---|---|---|
| Dew sweep, 72 states: converged | 61 (11 `NotConverged`, all at `STCOND`, 10 and 20 bar) | 72, every one OPM's phase state |
| Dew sweep: worst \|ΔL\|, \|Δx\|, \|Δy\| vs OPM | — | 3.7e-11, 1.4e-12 |
| Dew sweep: substitution iterations, converged states | 359 total, worst 47 | 446 total, worst 47 (`p150_t1e-3`) |
| Fixture two-phase iterations: binary / ternary / SPE5 | mean 18.0 / 18.8 / 28.5; worst 35 / 50 / 79 | unchanged, plus `spe5_stcond_gas` in 8 |
| C6 domain sweep worst iterations: binary / ternary | 339 / 747 | 339 / 747 |
| C6 domain sweep worst `z` reconstruction | 1.1e-14 | 2.2e-16 |

The eleven newly converged states take 89 iterations between them; the 61 that converged before
moved by at most one iteration each (net -2), since their split is now rounded differently. The
GDEM measurement above was taken on an uncommitted tree and is provisional. Reproduce with
`cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib -- comp_flash_report_iteration_counts comp_domain_report --ignored --nocapture --test-threads=1`.

**Near-critical flash acceleration (#99).** SPE5 Case 1's late-life states are
near-critical enough that successive substitution's convergence ratio approaches one. With the
acceleration disabled on the final tree, four states captured from the 5-day replay restarted at
the month-192 checkpoint needed 78, 173, 4,520 and more than 5,000 substitutions; the last one
failed at residual 4.3e-8 and ended the timestep at 6366.59 d. The flash now takes a **damped
Newton step on the full equilibrium system** `[ln K, beta]` — the fugacity-equality rows plus the
Rachford–Rice row that `fluid/derivatives.rs` already differentiates — when a substitution step
retains at least 70% of its residual after ten iterations. The line search accepts only a decrease
in the full-system residual; a singular Jacobian, an EOS-domain failure, a trial outside the
physical window or a failed line search returns to substitution, so acceleration can shorten a
slow path but cannot turn a convergent flash into a failure. The Newton answer is checked by the
same reconstruction and fugacity-residual assertions as every other flash, and the final state is
built with the `L`-carried split so the dew-point precision of #75 is preserved.

| State (5-day replay from `stall_192.json`) | beta | substitution | accelerated |
|---|---|---|---|
| 6179.0 d, cell 40 | 0.377 | 173 | 15 |
| 6319.25 d, cell 9 | 0.635 | 4,520 | 16 |
| 195.58 bar near-critical state | 0.644 | 133 | 29 |
| 239.0 bar near-dew state | 0.945 | 1,403 | 18 |
| 6366.59 d, cell 10 | 0.155 | >5,000 (failed) | 20 |

`comp_flash_accelerates_spe5_late_life_near_critical_states` pins the four states with the
recorded substitution counts. The fixture answers are unchanged: the binary and ternary keep their
substitution path, one SPE5 state (`spe5_mix3000_g8`) now uses Newton, and every fixture comparison
against OPM still passes. The C6 domain sweep's worst substitution count falls from **2,497 to 60**
(binary) and **765 to 62** (ternary) over 7,620 samples, with no classification change. Its
reconstruction floor moves from 2.2e-16 to 1.2e-13 because Newton stops on the full-system
residual, leaving a raw phase-sum imbalance of order 1e-11; that is still three orders below the
1e-10 sweep gate.

The flash acceleration alone did not unblock the replay. The next step at 6366.59 d failed in the
stability test's `LiquidLike` trial, which needed **28,946** substitutions and was rejected by the
inherited OPM cap of 20,000. That is the same linear near-critical stall one level down, so the
trial now takes its own damped Newton step on the tangent-plane stationarity equations when a
substitution step retains at least 95% of its residual after ten iterations. The fallback set is
the same as the flash's — singular Jacobian, EOS-domain failure, failed line search or iteration
cap — and an accelerated trial must still meet the trial-sum-stopped criterion and, on the
unstable side, the existing 1e-15 residual, so the verdict rules are unchanged. (A stable-side
trial may use the practical 1e-12 residual floor added for #112; it needs no flash seed.) The
6366.59 d `LiquidLike` trial converges in **60
substitutions** and `VapourLike` in 65, down from 28,946, and the later **6646.0625 d** cell-33
trial that sat just above the trivial-solution threshold and needed more than 100,000 substitutions
no longer stalls. The
month-192 → month-240 SPE5 replay now completes; the C6 sweep tallies and reconstruction floor are
unchanged, and `comp_stability_accelerates_a_near_critical_trial` pins both trials below 100
substitutions. `MAX_TRIAL_ITERATIONS` remains at 100,000 as a backstop. (#102)

Newton is an accelerator, not an oracle. A converged flash root is admitted only when its phase
split is physical, its `K` is non-trivial and `two_phase_from_iterate` still reports a two-phase
state; otherwise the flash resumes substitution. A stability seed is admitted only when the two
trial compositions give a usable non-trivial `K`; the norm counts only components present in the
feed, so an absent component's Wilson fallback cannot mask a coincident active pair. If
accelerated trials coincide, that seed is re-run on plain substitution before the verdict is
returned, and the instability is recorded before the retry so a failed retry cannot erase the
lower tangent plane. Reported flash iterations include every Newton iteration attempted, whether
the attempt was accepted, rejected or followed by substitution. These safeguards are pinned by
`comp_flash_rejects_a_trivial_newton_root`,
`comp_flash_warm_start_survives_coincident_stability_trials`,
`comp_stability_rejects_a_coincident_trial_pair`,
`comp_stability_ignores_an_absent_component_in_the_seed_norm` and
`comp_flash_warm_start_with_an_absent_component_stays_two_phase`.

**Derivatives are a first-class part of this oracle, not a bonus.** PTFlash reconstructs them by
implicit differentiation of the converged equilibrium, which is the pattern C4 is instructed to
follow. The harness seeds the dependent `z_(N-1)` with `dz_(N-1)/dz_k = -1`, so C4's required
invariant is enforced by the oracle rather than assumed by its consumer.

### 3b. Trajectory oracle — AVAILABLE since 2026-09-16

**This was BLOCKED and is no longer.** Nothing is packaged — `libopm-simulators-bin` ships only
the black-oil `/usr/bin/flow` — so the compositional simulator was **built from pinned upstream
source**, on the maintainer's instruction.

```bash
bash tools/opm_compositional/build-flowexp-comp.sh
```

| | |
| --- | --- |
| Executable | `flowexp_comp` — **not** `flow_comp`, which is what the plan guessed |
| Source | `OPM/opm-simulators`, tag `release/2026.04/final`, commit `b82f21dba405286c4c4446614dd3bf9cdebf7a2c` |
| Why that tag | it is the release every committed fixture was generated with. Since #166 opm-common and opm-grid are built from the same tag (`0ea62974`, `d6a1a35c`) into a private prefix, because the packages moved to 2026.10, whose compositional simulator OPM presents as a technology preview. Evaluating `master` is #167 |
| Configure | `-DCMAKE_BUILD_TYPE=Release -DOPM_COMPILE_COMPONENTS="2;3" -DOPM_ENABLE_PYTHON=OFF -DBUILD_TESTING=OFF` |
| Built with | `g++ (Ubuntu 15.2.0-16ubuntu1) 15.2.0` on Ubuntu 26.04 against the self-built static 2026.04 opm-common and opm-grid (#166, 2026-11-29; every fixture reproduced byte for byte). Before that, against the `2026.04-1~resolute` packages, rebuilt 2026-10-29 (g++ 13.3 / `~noble` before), when `1d_comp/refined/n020` moved in the eighth significant digit |
| Build-tree patches | three, all recorded in the script, none changing OPM behaviour: two unconditional CMake hooks that assume a full build, and two test targets that link `Boost::unit_test_framework`, which is not installed |
| Location | outside the repository (`../ressim-opm-build/`, ~1 GB of sources and build trees; the build takes ~18 min on eight cores) |

**It runs.** `OPM/opm-tests`'s `compositional/1D_COMP.DATA` — a five-cell 1D CO2 flood in CO2 /
methane / decane, which is ResSim's own V1 fluid — completes 28 report steps in 0.2 s and writes
`UNRST`, `SMSPEC`/`UNSMRY` and `ESMRY`.

**Three mismatches between that deck and ResSim's pinned fluid, which C12 must respect rather than
paper over:**

1. **The EOS data is not identical.** The deck carries more precise values than
   `ThreeComponentFluidSystem`'s hard-coded ones — e.g. `ACF = [0.22394, 0.01142, 0.4884]` against
   `[0.224, 0.011, 0.488]`, and `PCRIT = [73.773, 45.992, 21.03]` bar against
   `[73.8, 46.0, 21.0]`. Critical volumes and the zero interaction matrix do match. C12 must build
   its fluid from **the deck's** numbers, because the deck is what the oracle ran.
2. **The deck supplies its own relative permeability.** `SGOF` is a Corey-squared table keyed on
   gas saturation. This is precisely the "benchmark cases can supply their own curves" the
   pluggable `RelativePermeabilityModel` exists for; the table is keyed on liquid saturation here,
   so `S_L = 1 - S_g`.
3. **The deck supplies its own surface conditions.** `STCOND 15.0 1.0` is 15 °C and 1 bar, not the
   288.71 K / 1 atm pinned in §6. Another quantity that is data rather than a constant.

### 3c. Independent invariants

Available now and not dependent on either oracle: composition normalization, `z` reconstruction
from `L`, `x`, `y`; fugacity equality between coexisting phases; ideal-gas and pure-component
limits; dimensional checks; analytic-vs-FD derivative agreement; local and global mole
conservation; component-permutation invariance.

Single-component states have **no** external oracle here (§4), but a pure PR root is its own
analytic oracle: `A` and `B` reduce to closed forms in reduced temperature and pressure.

## 4. Measured oracle domain limits

Measured on the committed fixture, not assumed. The Rust implementation is not required to share
these limits — but a state OPM cannot resolve has no external referee and needs an invariant
instead.

| Limit | Evidence | Consequence |
| --- | --- | --- |
| An exactly zero component is unsupported **by the flash** | `checkStability_` forms `z_i/K_i` and `K_i*z_i`; every `z_i = 0` state throws `Stability test did not converge`. OPM's own TODO: "make sure that no mole fraction is smaller than 1e-8?" | The binary is its own fluid system, not the ternary with `z_CO2 = 0`. Composition sweeps stop at 0.001. **C1's active-component policy for true zeros and C3's zero-component handling cannot be validated against the flash.** The *EOS* has no such limit, and the flash-free section covers pure components — so this constrains C3, not C2 |
| `K` must be seeded by the caller | PTFlash never applies its own `wilsonK_`; `K = 0` fails every state | "Cold start" in this fixture means the Wilson correlation, not zero |
| Flash tolerance floor ≈ 1e-9 | At `--tolerance 1e-11`, 27 of 47 states fail `Newton composition update did not converge`; at `1e-9` all 47 resolve | Pinned tolerance is `1e-9`. This caps the achievable equilibrium residual — see §5 |
| Six states need the SSI-only path | Method chain is `ssi+newton` then `ssi`; `method_used` is recorded per state | No fixture value is anonymous about how it was reached |
| `Z` must be written before viscosity | LBC reads `compressFactor`; nothing in PTFlash sets it | Without the write, every viscosity is `NaN` |
| OPM clamps `phi` to `[1e-10, 1e10]` | `CubicEOS.hpp` | No fixture state reaches the clamp. **The Rust port must not copy it** (plan rule 6). A future clamped state would be excluded, not matched |

## 5. Numerical acceptance contract

The plan proposed these targets and required C0 to confirm the fixture can actually resolve them
before implementation. Column 3 is what the committed fixture measures **of itself** — the
oracle's own quality, which bounds any target a test can hold ResSim to.

| Quantity | Admission target | Oracle's own measured value | Confirmed? |
| --- | --- | --- | --- |
| Composition normalization | ≤ 1e-12 absolute | 2.2e-16 (`ternary_p90`) | Yes, 4 orders of margin |
| Flash `z` reconstruction | ≤ 1e-10 max absolute per component | 1.1e-16 (`ternary_p90`) | Yes, 6 orders of margin |
| Two-phase equilibrium | ≤ 1e-8 max abs log-fugacity ratio | 5.1e-10 (`binary_p100`) | Yes, ~20x margin. Set by the 1e-9 flash tolerance floor; a tighter target would need a better reference |
| Scalar EOS/flash fixture | 1e-7 relative on density/fugacity, 1e-8 absolute on `beta`/composition | Fixture stores 17 significant digits, so serialization never limits the test; the reference's own equilibrium quality is 5.1e-10 | Yes |
| **C2 EOS vs fixture** — mixture `A`, `B` | — | `< 1e-13` relative over 188 comparisons | **Met** |
| **C2 EOS vs fixture** — compressibility factor | — | `< 1e-12` relative over 94 branch evaluations | **Met** |
| **C2 EOS vs fixture** — fugacity coefficients | 1e-7 relative | `< 1e-11` relative over 244 comparisons | **Met**, 4 orders of margin |
| **C2 EOS vs fixture** — densities | 1e-7 relative | `< 1e-7` after the exact gas-constant correction; the uncorrected discrepancy is a pure ratio to `< 1e-12` | **Met** |
| **C2 EOS vs fixture** — flash-free states | — | `< 1e-11` relative over 150+ comparisons including 7 multi-root states | **Met** |
| **C3 flash vs fixture** — phase state | — | 47/47 states, 29 two-phase / 15 liquid / 3 vapour | **Met** |
| **C3 flash vs fixture** — vapour fraction | 1e-8 absolute | `< 1e-8` absolute on `L`, converted from `beta` | **Met** |
| **C3 flash vs fixture** — phase compositions | 1e-8 absolute | `< 1e-8` absolute on every `x_i` and `y_i` | **Met** |
| **C3 flash** — own equilibrium residual | 1e-8 on the log-fugacity ratio | `< 1e-11`, three orders inside the target | **Met** |
| **C3 flash** — normalization, `z` reconstruction | 1e-12, 1e-10 | `<= 1e-12`, `<= 1e-10` | **Met** |
| **C4 derivatives vs fixture** — `dbeta`, `dx`, `dy` | 1e-4 relative on a frozen scale | `< 1e-9`; worst 8.7e-10 at `binary_p100/dbeta/dp` | **Met**, five orders of margin |
| **C4 derivatives vs fixture** — molar density | 1e-4 relative | `< 1e-9`; worst 3.4e-10, after the same exact `R` correction | **Met** |
| **C4 derivatives** — FD plateau | plateau demonstrated, not a single step | `dbeta/dp` agrees to `< 1e-7` with at least 4 of 8 steps inside 1e-5 | **Met** |
| **C4 derivatives** — `sum_i dx_i/du = 0` | — | `< 1e-12` relative to the column's own magnitude | **Met** |
| **C4 derivatives** — `dz_(N-1)/dz_k = -1` | exact | exact, on all 18 single-phase states | **Met** |
| **C4 conditioning** — equilibrium Jacobian | — | min pivot `> 1e-6` across all 29 two-phase states | Recorded |
| **C4 conditioning** — cubic root separation | — | min `\|dP/dZ\|` `> 1e-3` across all 47 states | Recorded |
| **C5 LBC vs fixture** | 1e-7 relative | `< 1e-13` relative over 94 comparisons, evaluated at OPM's own molar density | **Met** |
| **C5 LBC** — gas-constant sensitivity | — | the `R` shift moves viscosity by `< 1e-5` relative; **not** a clean ratio, since LBC's density dependence is a quartic | Recorded |
| **C5 saturations** | reconstruction exact | `< 1e-14` against an independent volume split; `S_V - beta` reaches `> 0.3` | **Met** |
| **C5 surface** — component conservation | — | `<= 1e-9` relative per component, on binary and ternary streams | **Met** |
| **C5 surface** — gas molar volume | — | within 2% of `RT/p` at 1 atm, as an ideal-gas sanity anchor | **Met** |
| **C6 sweep** — binary, 2 940 samples | every sample classified | 0 failures: 744 two-phase, 1 901 liquid, 295 vapour | **Met** |
| **C6 sweep** — ternary, 4 680 samples | every sample classified | 0 failures: 1 273 two-phase, 2 826 liquid, 581 vapour | **Met** |
| **C6 sweep** — `z` reconstruction | 1e-10 | 1.2e-13 worst over 7 620 samples (#99) | **Met** |
| **C6 sweep** — `sum_i dx_i/du = 0` | — | 2.9e-16 worst | **Met** |
| **C6 sweep** — equilibrium-Jacobian pivot | — | 4.8e-4 worst | Recorded |
| **C6 sweep** — substitution iterations | bounded below the 5 000 cap | 60 binary / 62 ternary worst (#99; 2 497 / 765 before) | Recorded |
| **C6 trace components** | conserved | `< 1e-8` relative down to `z_i = 1e-10` | **Met** |
| **C7 layout** — indexing | bijective for N=2,3,4 | every cell column and row reached exactly once, round-tripping through the split | **Met** |
| **C7 layout** — shared metadata | identical partition | `FimLinearBlockLayout` and `CompositionalLayout` agree on every cell column, for all three N | **Met** |
| **C7 state** — cache neutrality | results unchanged | bit-identical flash results with the cache dropped | **Met** |
| **C8 inventory** — phase-sum vs `PV z_i / v_mix` | roundoff | `< 1e-12` relative across all three phase regimes | **Met** |
| **C8 residual** — stationary closed cell | exactly zero | exactly zero in all three regimes | **Met** |
| **C8 Jacobian** — vs FD | 1e-5 scaled entrywise | `< 1e-5` over every entry, both phase regimes, pressure and composition columns | **Met** |
| **C8 scaling** — trace component visibility | a trace component must not hide | a 20% error in a component holding 1e-4 of the cell reports `> 0.1`, where a cell-wide scale reports `< 1e-5` | **Met** |
| **C9 flux** — local conservative exchange | opposite contributions cancel | exactly, from one flux inserted with two signs | **Met** |
| **C9 flux** — Jacobian vs FD | 1e-5 scaled | `< 1e-4` over every entry of the `N x 2N` face block, both neighbours, both regimes | **Met** |
| **C9 assembly** — closed-grid closure | — | internal faces cancel exactly; the residual sums to the source term to `< 1e-9` relative | **Met** |
| **C9 assembly** — Jacobian vs numerical | 1e-5 scaled entrywise | `< 1e-5` on 2- and 3-cell grids, binary and ternary, column-scaled | **Met** |
| **C9 assembly** — sparsity | neighbours only | every non-adjacent entry is exactly zero | **Met** |
| **Relperm** — pluggability | caller-supplied, no engine default | `Linear`/`Corey`/`Tabulated`, no `Default` impl, all parameters required and validated; flux gives different answers under different models | **Met** |
| **C12 vs OPM** — phase state | must agree | 140 states across a full CO2 displacement; every two-phase/single-phase classification agrees | **Met** |
| **C12 vs OPM** — vapour saturation | — | worst **1.31e-7** absolute; the reference writes single precision, so this is its own output resolution | **Met** |
| **C12 vs OPM** — phase compositions | 1e-8 absolute (C0 target) | worst **5.55e-8** absolute, likewise at the reference's float32 floor | **Met** at the oracle's precision |
| **C12 vs OPM** — initial state | — | `S_g`, `x` and `y` agree to every one of the 8 digits OPM printed | **Met** |
| **C12 vs OPM** — final pressures | two settled solutions must agree | worst **0.003 bar** on the deck's grid; **≤ 0.031 bar** at every resolution from 5 to 40 cells, with no drift | **Met** |
| **C12 vs OPM** — developed displacement | — | worst **3.708 bar** from 2 days on (cell 3, 14.11 d) | **Met** |
| **C12 vs OPM** — startup transient | — | worst **3.970 bar** (cell 0, 0.35 d). It was 20 bar until the refinement study exposed two driver defects — a well-opening tolerance too tight for a single-precision report time, and `COMPDAT` item 9 read as a radius when it is a diameter | **Met**, and reported separately rather than folded into one number |
| **C12 vs OPM** — CO2 front | — | worst **0.1327** in `z_CO2` (cell 4, 17.11 d); on five cells a small difference in front arrival reads as a large composition difference in the cell the front is crossing | **Met** |
| **C12 vs OPM** — CO2 held by the grid | — | **≤ 0.02%** at every resolution from 5 to 40 cells. Conversion-free, so this is the load-bearing transport result | **Met** |
| **C12 vs OPM** — cumulative injection, plain deck | ≤ 1% on cumulative quantities | **1.10%** on the deck's grid, **5.12%** at 40 cells. The injector runs at ~1 bar of drawdown against a 150 bar limit, so `dq/q = dp/(BHP-p)` amplifies the pressure observable ~100×; the measured discrepancy sits below that bound at every resolution. Ruled out: the surface conversion (`FGIR` reproduced to 0.4% through it) and the transport (CO2 in place ≤ 0.02%) | **Not met, and the observable is the reason.** Kept as the evidence for that |
| **C12 vs OPM** — cumulative injection, skin variant | ≤ 1% on cumulative quantities | **0.858%.** `COMPDAT` skin 60 moves the resistance to the well: drawdowns become 10 bar on the injector and 34 on the producer instead of 2 and 5. Same grid, fluid, controls and report times — one number changes | **Met** |
| **C12 vs OPM** — skin variant trajectory | — | final state **2.09 bar**, developed **2.99 bar**, CO2 front **0.037**. Larger in pressure than the plain deck's 0.003 bar and much sharper on the front, which is the same conditioning seen from the other side: with the resistance at the well the rate is pinned and the pressure field is free | **Met** |
| **C12 depletion** — surface gas/oil ratio | — | **1.4e-8** relative, at the reference's single-precision floor. The first head-to-head comparison of the two surface flashes on a mixture that genuinely splits | **Met** |
| **C12 depletion** — phase appearance | must agree | single phase through 111.55 bar, two-phase at 109.10, agreeing at all seven report steps | **Met** |
| **C12 depletion** — surface volume scale | ResSim vs OPM's own flash | ResSim **236 926** mol/day for 30 sm³/day of surface oil, OPM's PTFlash at `STCOND` **236 582** — **0.15%**, the two fluid systems' critical constants | **Met** |
| **C12 depletion** — the reference's rate control | must converge in the timestep | **It does not.** Implied withdrawal 227 888 → 231 373 → 244 887 → 269 638 mol/day as its `TSTEP` is refined 1.0 → 0.05 → 0.01 → 0.0025 d, walking past ResSim's timestep-independent 236 926 without settling | **OPEN, and not ours.** The ORAT fixture cannot referee a withdrawal at any timestep. This supersedes a "3.8% surface metering" row, which was this divergence sampled at one step size |
| **C12 depletion** — pressure path | — | separates by 0.23 bar/day, 1.38 bar over six days, which is the 3.8% above integrated. Timestep-independent to 0.001 bar over a 16-fold sub-step change | **Explained** — the band is that consequence, bounded below as well as above |
| **C12 BHP depletion** — producer connection rate | — | **1.0000–1.0014** at the end-of-step state, which is where the reference's backward-Euler step evaluates it. (Evaluated at the interval midpoint it reads 1.29, and that was reported as a defect until 2026-09-18 — see the [forensics](COMPOSITIONAL_C12_FORENSICS.md)) | **Met** |
| **C12 BHP depletion** — trajectory at matched resolution | — | **0.0074 bar** over twenty days, `S_g` to **1.8e-4** | **Met** |
| **C12 BHP depletion** — cumulative production | ≤ 1% on cumulative quantities | **0.041%** in total and **0.088%** worst component, over twenty days. Conversion-free: the cell is closed apart from one well, so the reference's own inventory change *is* its production. ResSim's side is its well's own accounting, not its inventory change | **Met** — this is the production-total acceptance the ORAT fixture could not provide |
| **C12 1D** — trajectory at matched resolution | — | skin variant **0.0074 bar** and **0.0014%** on cumulative injection; plain deck 1.68 bar, whose residual is the sub-day `TSTEP`s where the reference cut extra steps | **Met** |
| **C12 BHP depletion** — settled pressure | both reach the well's 80 bar | **0.003 bar** at day 20 | **Met** |
| **C12 BHP depletion** — composition drift | — | the reference moves methane 0.300 → 0.29557 and decane 0.600 → 0.60516; at matched resolution ResSim follows to **7.5e-5**. The only place in C12 where phase behaviour, not a flood, changes a cell's composition | **Met** |
| **C0** — surface conditions | 1e-8 (C0 target) | `ternary_stcond_*` added to the fixture: two flashed states at 1 bar / 288.15 K, both genuinely two-phase. They pass the existing C0/C3/C5 comparisons unchanged — the surface flash needed no widened tolerance | **Met** |
| **C12 injection** — surface-rate conversion on a **mixture** | 1e-8 (C0 target) | **8e-6**: ResSim 105 025.5 mol/day for 2000 sm³/day of 0.5 CO₂ / 0.3 C₁ / 0.2 C₁₀, OPM's own PTFlash 105 024.7. The tightest such agreement in C12, and the gap it was built to close | **Met** |
| **C12 injection** — the reference's rate control | must converge in the timestep | **It does not**, on an injector either: its own trajectory injects **76 583** mol/day, 0.73× its own flash, and refining moves it toward ResSim without settling. Both fixtures failing the convergence census are rate-controlled; both BHP-controlled ones pass | **OPEN, and not ours** |
| **C0** — accumulation along a depletion path | — | `eos_depletion_*`, seven flash-free states at the depletion reference's own pressures. `Δc` between consecutive states agrees to **0.069%**; comparing `c` itself would not have been a test, since `Δc` is 0.4% of `c` | **Met** |
| **C10 Newton** — convergence rate | quadratic near the solution | a quadratic reduction is observed and asserted; a merely-close Jacobian would converge linearly and still terminate | **Met** |
| **C10 Newton** — domain | `p > 0`, `z` on the simplex including `z_(N-1)` | fraction-to-boundary at 0.99, one global scale factor, no clamping or renormalization after the step | **Met** |
| **C10 lifecycle** — rejected step | nothing mutates | state, clock and cumulative totals all unchanged, structurally | **Met** |
| **C10 lifecycle** — multi-step closure | — | over 5 accepted steps, what the grid lost equals what was produced to `< 1e-6` relative | **Met** |
| **C10 diagnostics** — failure classification | five kinds distinguished | flash, linear, nonlinear, admissibility and budget are separate, and budget carries the underlying failure | **Met** |
| **C9 gravity** — single-phase hydrostatic | stationary at analytic equilibrium | liquid potential `< 1e-10` bar, flux `< 1e-8` mol/day; a 4-cell column assembles to a scaled residual `< 1e-12` | **Met** |
| **C9 gravity** — head uses mass density | analytic | matches `rho_mass g dz 1e-5` to `< 1e-9` relative; the molar density is 10x larger and would not | **Met** |
| **C9 gravity** — Jacobian vs FD | 1e-5 scaled | `< 1e-4` including the new downstream-composition coupling | **Met** |
| **C11 wells** — derivatives | AD/FD agreement | `< 1e-4` on the `N x N` cell block and the `N x 1` BHP column, producer and injector | **Met** |
| **C11 wells** — injected composition | exactly the prescribed one | `< 1e-12` on every component, for three different cell compositions. The mobility is one scalar multiplying every component, so taking it from the cell changes how much enters and never what enters | **Met** |
| **C11 wells** — injectivity | must not vanish | a vapour injector into a single-phase liquid cell still injects — the failure the plan names. Since C12 the mobility is the perforation cell's **total** mobility (OPM's law), which is a sum over the phases present and so cannot vanish for the reason the plan warns about | **Met** |
| **C11 wells** — inventory closure | — | over 5 accepted steps, the grid's loss equals the well's production to `< 1e-6` relative | **Met** |
| **C11 wells** — control switching | limit overrides target | a binding BHP limit reverts to BHP control and reports the achieved rate, not the target | **Met** |
| **C11 wells** — crossflow | implemented **or** explicitly rejected, never clipped | **rejected**, with a typed error naming the completion, cell and potential. A single-completion well at or above cell pressure is shut in instead, since nothing is being invented there | **Met** |
| **C11 wells** — multi-completion | one shared BHP | rates scale with each completion's index; head offsets differentiate the connections; rate control targets the well total | **Met** |
| Derivative closure | — | `sum_i d(x_i)/du_v` and `sum_i d(y_i)/du_v` worst 6.1e-16 (`binary_T333_p150`) | The oracle's derivatives satisfy the normalization identity to roundoff |
| Smooth property derivatives | ≤ 1e-4 relative, on a frozen nonzero derivative scale, over an FD step plateau | Deferred to C4 — needs the Rust implementation to compare against | Not yet |
| Tiny assembled Jacobian | ≤ 1e-5 scaled entrywise vs FD at smooth states | Deferred to C8/C9 | Not yet |
| Tiny direct linear oracle | ≤ 1e-10 full-system relative residual | Dense and sparse LU both reported on the true full-system residual (`LinearSolveReport`); asserted ≤ 1e-10 on both by `comp_linear_routes_agree_with_the_dense_oracle`; measured ≤ 1.3e-14 at 882 rows and 2.5e-15 at 3,240 (#49) | **Met** |
| Local conservative face exchange | Cancellation to roundoff | Deferred to C9 | Not yet |
| Global closed/source balance | ≤ 1e-8 relative accumulated mole error per component | First long-run measurement (#218): up to **1.8e-6** over 944 steps on a one-cell depletion, growing with the step count because Newton accepts a residual up to 1e-8 on every step | **Not met** — [#254](https://github.com/sergeyfarin/ressim/issues/254) |
| Refined external trajectories | ≤ 1% on cumulative quantities, per-observable tolerances in C12 | **Study done.** Sub-step halved four times (first-order convergence confirmed; the comparison step is on the converged part of the curve) and the grid refined 5 → 10 → 20 → 40 with the reference re-solved on each. Per-observable bands frozen from those measurements (rows above). The cumulative target is **not met** — see the C12 record | Partial — the study is complete, the cumulative target is not |
| Newton acceptance | Derived and frozen in C8/C11 | Deferred | Not yet |

No existing black-oil benchmark tolerance is changed by any of this.

## 6. Open decisions this document owes

1. ~~**Surface conditions are not pinned.**~~ **CLOSED by C5.** `1 atm = 101 325 Pa` and
   `288.71 K` (15.56 °C), a **single equilibrium stage**. Sourced, not chosen:
   `opm/input/eclipse/EclipseState/Compositional/CompositionalConfig.hpp` sets
   `standard_pressure = 1 * unit::atm` and `standard_temperature = 288.71` as the defaults for
   **compositional** runs specifically, and `Units.hpp` defines `atm = 101325 Pa`. These are not
   inherited from the black-oil path, whose standard-volume outputs keep their own separate
   meaning. The surface flash produces no `Bo`, `Bg` or `Rs`, and its gas/liquid ratio is
   deliberately not called GOR.
2. ~~**The hydrocarbon relative permeability law is pinned only provisionally.**~~
   **DECIDED 2026-09-16 by the maintainer.** V1 runs on **straight-line** relative permeability
   (`kr_L = S_L`, `kr_V = S_V`, no residual saturations, no endpoint scaling) as an **explicitly
   documented verification assumption**. No arbitrary Corey parameters and no residual saturations
   are introduced, and the straight-line model is **not** the physical or default model for real
   reservoirs.

   *Why straight lines for verification.* The plan forbids reusing the existing water/oil curves,
   which were fitted for a different pair of phases, and no sourced hydrocarbon liquid/vapour table
   exists in this environment. Straight lines add no fitted parameters, so an error in a
   displacement front is attributable to the thermodynamics and the discretization rather than to a
   curve nobody can cite.

   *How the decision is enforced structurally.* `compositional::relperm::RelativePermeabilityModel`
   has three variants — `Linear`, `Corey` and `Tabulated` — and **no `Default`**, because a default
   would make the most consequential unsourced assumption the one nobody had to type. `Corey` and
   `Tabulated` take every parameter as a required, validated input, so a benchmark case can supply
   its own curves and no number in that file describes any particular rock.
   `is_verification_only()` returns true for `Linear` so a scenario-admission check can refuse to
   ship a case still running on it, instead of relying on someone noticing.

   *What it is still not.* A real displacement front will be less sharp under straight lines than
   under a Corey curve. A sourced table remains preferable for any case that claims to represent a
   reservoir.
3. ~~**The first flow fixture is specified but not built.**~~ **CLOSED by C12**, and better than
   specified. The note said such a fixture "cannot be given an external reference (§3b), so its
   acceptance rests on invariants"; §3b is no longer blocked, and there are now **four** externally
   referenced flow fixtures rather than one on invariants: the 1D displacement, its three-point
   grid refinement, a skin variant conditioned to test a cumulative, and a single-cell depletion on
   two different controls. A phase change inside the declared domain is forced by the depletion
   pair, not by a chosen composition.
4. ~~**The iterative linear adapter is deferred.**~~ **CLOSED by #49**: sparse LU and
   FGMRES-CPR landed beside the dense oracle, and `NewtonReport::linear_history` carries the
   observables the precondition below demands, in the same change. See §8's linear-route record.
   The original text follows. C10 delivers the direct dense solve the plan
   asks it to start with. A component-aware block-ILU or CPR path is not implemented, and it is
   not needed until C14's performance work gives it a budget to meet: its entire value is being
   compared against a correction known to be right, which is what the direct solve now provides.
   When it lands, the plan's warning applies — do not copy black-oil quasi-IMPES weights because
   the matrix sizes happen to match.

   **A report-contract precondition applies to that landing.** `NewtonReport` today carries
   `residual_history`, `step_scale_history` and `min_pivot` — coherent for a direct solve, where
   reduction and backend identity are not defined and the smallest pivot is the conditioning
   signal. An iterative path makes them defined, and this repository's own rule is that a
   cross-backend result is not a valid pass/fail gate until both reports carry comparable
   initial/RHS norm, final **full-system** residual norm, reduction, and finite-solution status
   (`.claude/skills/ressim-validation/SKILL.md`, hard rule 5; the black-oil equivalent is
   `FimLinearSolveReport`, whose F4 repair exists precisely because a wrapper/reduced-system norm
   mismatch made earlier FIM experiments `INCONCLUSIVE`). So the iterative adapter must extend
   `NewtonReport` with those observables **in the same change that introduces it**, before any
   direct-vs-iterative comparison is used as evidence. Measuring the new path against the direct
   solve is the entire point of keeping the direct solve; that comparison is not admissible
   through a report that cannot express it.
5. ~~**The near-critical domain is unclassified.**~~ **CLOSED by C6, and declared supported** for
   the pinned fluids over 10–500 bar at 423.15 K. The C1/C10 binary's two-phase envelope closes
   between 200 and 250 bar at `z = [0.6, 0.4]`; a 0.1 bar traverse across it finds the phase
   boundary sharp (the two states do not interleave over more than 0.15 bar), every sample
   classified, and **no** degenerate derivative state. The declaration is conditional in the test
   itself: if a merged cubic root or a singular equilibrium Jacobian ever appears on that traverse,
   the test fails and the domain must be narrowed rather than the assertion relaxed.

## 7. Gate status

| Task | Deliverable | Status | Evidence |
| --- | --- | --- | --- |
| C0 | Frozen scope, fluid dataset, oracles, acceptance contract | **COMPLETE** | This document; `opm/compositional/`; `tools/opm_compositional/` |
| C1 | Fluid specification and unit-safe input | **COMPLETE** | `src/lib/ressim/src/fluid/{specification,units,pinned}.rs`; 26 `comp_spec_*` / `comp_units_*` tests |
| C2 | PR mixture EOS and single-phase properties | **COMPLETE** | `src/lib/ressim/src/fluid/eos.rs`; 22 `comp_eos_*` tests |
| C3 | Stability and scalar PT flash | **COMPLETE** | `fluid/{stability,flash}.rs`; 7 `comp_stability_*`, 12 `comp_flash_*`, 4 `comp_rr_*`; 47/47 states match OPM |
| C4 | Equilibrium and property derivatives | **COMPLETE** | `fluid/derivatives.rs`; 11 `comp_derivatives_*` tests |
| C5 | Transport properties and surface flash | **COMPLETE** | `fluid/transport.rs`; 17 `comp_transport_*` / `comp_surface_*` tests |
| C6 | **THERMO-READY** | **DECLARED** | `scripts/validate-compositional.sh`; 110 tests; 7 620-sample domain sweep. External flash parity met (§3a). Trajectory parity was blocked when C6 closed; the oracle has been available since 2026-09-16 (§3b) and C12 reports against it |
| C7 | Component layout and state | **COMPLETE** | `compositional/{layout,state}.rs`; 30 `comp_layout_*` / `comp_state_*` tests |
| C8 | Cell inventory, accumulation and scaling | **COMPLETE** | `compositional/accumulation.rs`; 19 `comp_accumulation_*` / `comp_scaling_*` tests |
| C9 | Component face flux, gravity and global assembly | **COMPLETE** | `compositional/{flux,assembly}.rs`; 33 `comp_flux_*` / `comp_assembly_*` / `comp_gravity_*` tests |
| C10 | Linear solve, Newton, timestep lifecycle | **COMPLETE**, direct and iterative | `compositional/{newton,timestep}.rs`; 20 `comp_newton_*` / `comp_rollback_*` tests. Block-sparse Jacobian, sparse LU and FGMRES-CPR (#49): `compositional/{block_matrix,linear}.rs`, 11 `comp_linear_*` tests — see the linear-route record |
| C11 | Compositional wells | **COMPLETE** | `compositional/wells.rs`, [design note](COMPOSITIONAL_WELL_DESIGN.md); 33 `comp_well_*` tests, single and multiple completions, BHP and rate controls. **Derived from first principles — C11's OPM reference is unavailable here** (plan correction 3), so no OPM agreement is claimed |
| C12 | NATIVE-COMPOSITIONAL-READY | **COMPLETE — milestone DECLARED 2026-09-18**, with one residual stated: ResSim's surface-rate control on a mixture is validated as a conversion (8e-6) but not end to end, because no rate-controlled fixture in the oracle converges. At matched resolution the two simulators agree to **0.0074 bar / 0.0014%**; cumulative production to **0.041%** | `compositional/reference_tests.rs`, 10 `comp_reference_*` + 9 `comp_depletion_*` + 3 `comp_skin_*` + 2 `comp_injection_*` + 1 `comp_matched_*` + 3 `comp_oracle_*` + 3 `comp_refinement_*`. Found and fixed three real defects: explicit wells, the injector connection law, and `COMPDAT`'s diameter. A 1.29× connection-rate finding was retracted |
| C13 | WASM and product integration | **COMPLETE** (2026-10-08) | Engine boundary, worker path, run series, quantity registry and the `comp_co2_1d` scenario are landed (`661431a`…`5d9f1ce`). Since 2026-10-07 the scenario is offered: it runs through the scenario run-set queue, the chart stack sources its compositional quantities into their own panels (no black-oil curve key), stop and failure reasons reach the UI, and vapour saturation and pressure follow the 3D view and spatial profile. The browser run loop also now steps each report interval to its time; it had counted engine calls, so a run whose steps were cut ended short (40 cells: 16.6 of 20 days). The native C12 comparisons drive their own loops and are unaffected. Since 2026-10-08 the 3D view and spatial profile also show each component's overall mole fraction per cell: the spatial snapshot carries the engine's composition unchanged, and one selector (`visualization/spatialProperty.ts`) offers `z` per component and drops water saturation, which a water-free case does not have ([#29](https://github.com/sergeyfarin/ressim/issues/29)). Restart stays API-only by policy. |
| C14 | Release | **IN PROGRESS — #48 complete** (2026-10-30); steps 1–2 (performance budget) are [#155](https://github.com/sergeyfarin/ressim/issues/155), step 3 (native/WASM execution parity) is [#156](https://github.com/sergeyfarin/ressim/issues/156) | Rate-controlled wells are a Newton equation with a locally eliminated BHP unknown; the single-cell release cost is **~1.4×** a BHP-controlled step and ORAT's seven-step rate-controlled depletion fell from 3.5 s to 0.13 s. See §8. C13's reporting must name what it means by surface gas rather than inherit Li's pressure-blind label, and must not treat a surface **rate** as validated end to end — see the C12 record |
| C15 | V1b immiscible water | **COMPLETE** for [#46](https://github.com/sergeyfarin/ressim/issues/46)'s acceptance (2026-10-29) | `compositional/water.rs`; 19 `comp_water_*` tests: layout and state contracts, zero-water reduction, accumulation and assembled FD Jacobians (gravity, both well directions), closed and well-ledger conservation, all three linear routes, water surface-rate control through #48's equation, and a JutulDarcy water-into-gas fixture that converges in time (§8). Taken ahead of C14 because the SPE5 → SPE3 roadmap (#52) needs it; no capillary pressure, no aqueous solubility |
| #45 | Up to 10 components; per-fluid temperature and BIPs; SPE5 fluid pinned from OPM | **COMPLETE** | `MAX_COMPONENTS = 10` in `fluid/specification.rs` (re-exported by `compositional/layout.rs`); `pinned::spe5()`; `EosVariant::PengRobinsonCorrected`; SPE5 in the fixture (§3a) and in every fixture-driven test; `comp_surface_separation_matches_opm_on_the_spe5_fluid`; N=10 kernels FD-checked in `compositional/cost_tests.rs`. Cost record below |
| #51 | SPE3 characterization, staged separators, dew-point robustness | **Implemented** | [SPE3 validation](SPE3_VALIDATION.md): published nine-component fluid with volume translations; OPM PTFlash admission, independent Jutul separator/CVD fixtures and a matched 1D dew-point crossing; eight `comp_spe3_*` contracts. Full reservoir execution remains #52 |
| #48 | Rate-controlled wells at BHP-control cost | **COMPLETE** (2026-10-30) | `comp_well_rate_*` and `comp_cost_rate_controlled_*`: BHP as a Newton unknown with a locally eliminated rate row, 5% control hysteresis, FD-checked rate-row derivatives, and two source evaluations per assembly. §8 |
| #50 | Compositional well schedules: WAG alternation and shut-in | **COMPLETE** (2026-10-30) | One engine-neutral event envelope (`schedule.rs`) shared with #17, compositional control/injection changes, exact-time step capping, both directions of short event boundaries, a `ShutIn` control and an explicit checkpoint cursor plus consumed-remainder flag. Scheduled cases use schema `/2` so pre-schedule builds refuse them. Ten `comp_schedule_*` tests; the WAG gate switches water → gas → water → gas → shut-in → open on exact days with a closed component ledger. §8 |
| #95 | Compositional well surface volumes | **COMPLETE** | `Snapshot.well_surface_rates` and `cumulative_well_surface_volumes` carry per-well separator liquid/vapour/water rates and accepted-step net integrals from the same `surface_separation` the controls use; `cumulative_well_surface_production_volumes` carries gross production, so a well that later injects cannot reduce production it already made. The compositional run series derives produced rates, separator gas/liquid ratio and surface water cut; the chart layout gives each phase its own panel; `<case>.comp.json` carries `average_pressure_bar` and a `surface` block; the comparator compares the final report's `FOPT`/`FGPT` and treats a missing final block as unreported. A missing block means the fluid pins no surface conditions and is reported as unreported, not zero. The per-phase split inherits the single-phase surface label, which is pressure-blind, so a CO2-rich stream can land in separator liquid where the fixture meters gas; the record keeps the separator names rather than relabelling. `comp_api_snapshot_reports_surface_rates_and_cumulative_volumes`, `comp_reference_surface_ledger_closes_through_the_separation`, `runSeries.test.ts`, `test_small_direct_records.py` |
| #47 | Structured grids, gravity, multi-layer completions | **COMPLETE** (2026-10-29) | `grid.box_grid` with per-layer `dz/kx/ky/kz`, TPFA x/y/z faces, a hydrostatic gradient initialization and multi-completion head offsets; 1-D path unchanged. 2-D quarter five spot against `flowexp_comp`: 0.0070 bar, 2.8e-5 saturation, 4.2e-5 composition, 5.4e-12 cumulative. #49 already measured the 7 × 7 × 3 and 9 × 9 × 4 wasm memory/time budget — see §8 |

## 8. Completion records

### C10 / #313 — a rate well keeps its target inside the switching margin (2026-12-29)

**Defect.** Within 5% of what its BHP limit delivers, a rate well had two answers for a step: on its
target, or on its limit delivering up to 5% more. Newton reported whichever it reached, so the start
could decide.

**Rule (owner's decision).** The target wins. A solve that converges with a well on its limit past its
target continues from there with that well held to its target, and keeps the answer on the limit only
if that does not converge. The switching margin itself is unchanged
([the well design](COMPOSITIONAL_WELL_DESIGN.md#control-switching-and-hysteresis)).

**Effect.** Before is `5d322bb`, after is `5d26f79`; release, Linux x86-64.

| | Before | After |
| --- | ---: | ---: |
| One-cell producer grid from both starts (`comp_newton_rate_well_two_start_grid`): pairs that end on different controls, of 12,549 that converge from both | 16 | 0 |
| The same grid: steps accepted on the limit past the target, from the old guess / the solved start | 67 / 73 | 0 / 0 |
| The same grid: Newton iterations, both starts | 112,890 | 113,318 |
| `comp_newton_rate_producer_sweep`: failures of 1,944 | 0 | 0 |
| SPE5 Case 1 to its shut-in: Newton iterations (1,239 steps, no failed attempt) | 5,065 | 5,075 |
| SPE3, 15 years: Newton iterations (180 steps, no failed attempt) | 702 | 702 |

The grid's before row is the same code with the rule switched off.

- **SPE3 is bit-identical.** No step of it lands in the margin.
- **SPE5 moves where its producer leaves the plateau.** Two reports, at 471.8 and 476.9 d, had it on its
  1000 psia limit, producing 2.64% and 0.26% more oil than its 12,000 STB/d target. Both are now on
  target. The largest pressure difference is 0.25 bar, in the first 2,000 d, and 0.0034 bar after that.
  It stops on the same day, with cumulatives within 2e-5.
- **It agrees better with JutulDarcy there.** The worst producer-oil difference was the report at
  471.8 d: 2.00% before, 1.21% now. The worst GOR difference goes from 0.86% to 0.93%.
- **A target that cannot be reached** without crossflow leaves the well on its limit, as before
  (`comp_newton_a_rate_producer_that_cannot_reach_its_target_stays_on_its_limit`). It does not keep
  other wells off their targets
  (`comp_newton_one_unreachable_target_does_not_keep_another_well_off_its_own`), and it is tried again
  after another well moves the state
  (`comp_newton_a_refused_target_is_tried_again_after_another_well_reaches_its_own`).
- **Wells that compete for their targets** are ranked by ID, not by their position in the list
  (`comp_newton_wells_competing_for_their_targets_are_ranked_by_id`). Two identical producers in two
  separate cells at 100 bar can each meet a target of 256,348 mol/day only while the other stays on its
  97.99 bar limit, 0.553% over. Whichever was listed first used to get its target; now A does.
- **After the review of PR #317** (wells tried one by one by ID and again after a success, small targets, separate histories) and with
  #295 merged, the grid, the sweep and both replays give the same numbers as `5d26f79`, and the three
  shut-off surveys print the counts recorded for #291 and #295.

```bash
cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib comp_newton_rate_ -- --ignored --nocapture
```

### C10 / #295 — a well past its shut-off closes instead of reversing (2026-12-29)

**Defect.** The well model took a well's direction from the pressures. An injector below its cell
pressure produced the cell's own fluid, on BHP control or held at a rate limit, with one completion or
several. A rate producer that carried an injection stream injected it when its BHP limit was above the
cell pressure. Ternary cell at 150 bar, `z = [0.2, 0.5, 0.3]`, stream of pure component 1, mol/day into
the cell:

| Well | Before | After |
| --- | ---: | ---: |
| Injector, BHP 160 bar | 16,184,008 / 0 / 0 | the same |
| Injector, BHP 140 bar | −3,233,584 / −9,183,922 / −2,106,956 | 0 |
| Rate injector held at a limit of 140 bar | −3,233,584 / −9,183,922 / −2,106,956 | 0 |
| Rate producer carrying the stream, held at a limit of 160 bar | 16,184,008 / 0 / 0 | 0 |

**Change.** The direction comes from the configuration, and a well past its shut-off has zero rate
([the well design](COMPOSITIONAL_WELL_DESIGN.md#injector)). Newton's stop at a producer's shut-off
(#291) covers injectors too, from their first crossing. After the first stop of a solve, a step stops
at the last injector to open rather than the first. A rate injector without a stream was silently
closed; the configuration check now refuses it, from the start or from a scheduled event on, and the
well model returns `MissingInjectionComposition` whatever the pressures.

**Effect on Newton.** `comp_newton_injector_shut_off_survey` mirrors the #291 survey: injectors fill
cells while the cells' own fluid is withdrawn. The grid is columns of 1, 2 and 4 cells with one
injector: five fluid compositions, 120 to 280 bar, BHP from 5 bar below to 80 bar above that, well
indices 1 to 1e3, 0 to 0.2 cell volumes withdrawn per 30 days, and steps of 0.3, 3 and 30 days. The
other rows are 400 seeded random cases each. Before is `164e54f`, after is `0907187`; each pair is
before → after.

| Injectors | Stream | First attempts that fail | Steps that exhaust the ladder | Newton iterations |
| --- | --- | ---: | ---: | ---: |
| One, one completion (grid of 4,860) | cells' own | 0 → 0 | 0 → 0 | 21,952 → 19,866 |
| Two, one completion each | cells' own | 119 → 90 | 0 → 0 | 5,955 → 5,036 |
| One, two completions | cells' own | 14 → 14 | 0 → 0 | 2,218 → 2,219 |
| One, three completions | cells' own | 7 → 7 | 0 → 0 | 2,162 → 2,162 |
| One, three completions 0.1 bar of head apart | cells' own | 183 → 183 | 0 → 0 | 3,412 → 3,412 |
| Two, two completions each | cells' own | 239 → 219 | 43 → 41 | 7,750 → 7,135 |
| One, one completion (grid of 4,860) | lighter | 18 → 0 | 0 → 0 | 24,795 → 21,037 |
| Two, one completion each | lighter | 286 → 225 | 28 → 28 | 28,470 → 25,160 |
| One, two completions | lighter | 70 → 66 | 0 → 0 | 2,827 → 2,809 |
| One, three completions | lighter | 114 → 113 | 0 → 0 | 3,155 → 3,154 |
| One, three completions 0.1 bar of head apart | lighter | 223 → 222 | 0 → 0 | 4,810 → 4,804 |
| Two, two completions each | lighter | 361 → 345 | **69 → 75** | 33,269 → 32,032 |

"Lighter" is an even mix of the cells' own fluid and the first component.

- **One row exhausts the ladder more often.** Over both streams, ten steps with two injectors of two
  completions now fail at every size and six no longer do. In all ten, the answer before had an
  injector producing. Closed instead, it ends in the `Crossflow` that V1 rejects, because the other
  injector raises one of its two cells past its BHP first
  ([#302](https://github.com/sergeyfarin/ressim/issues/302) covers such rejections at an iterate). One
  of the ten converged at half the step on `6e3a95c`, which always stopped at the first injector.
- **First attempts lost.** None on either grid. With two injectors, 26 that converged now do not: 11
  with one completion each, all of which converge at a shorter step, and 15 with two. In all 26 the
  answer before had an injector producing. In the same rows 152 that failed now converge.
- **The stop is needed.** With injectors closed but no stop, 48 and 153 first attempts fail on the two
  grids. With the producers' rule, which stops from the second crossing on, 31 and 72 fail.
- **Many injectors.** `comp_newton_staggered_injector_survey` puts 2 to 32 injectors in one column,
  one per cell, with BHPs 0.01 to 1 bar apart, so that they open at different points of a step. All
  1,728 first attempts converge, before and after. In the 1,292 where no injector produced before, the
  answers agree within 5e-6 bar. The cost is higher: 6,844 → 9,759 iterations. Three simpler rules are
  worse:

  | Where a step stops | First attempts that fail here | In the two-injector rows above |
  | --- | ---: | --- |
  | Always at the first injector (`6e3a95c`) | 12 of 288 with 16 injectors, 0 with fewer; more not measured | as in the table |
  | Once per solve, then the producers' rule | 131 of 1,728, from 2 injectors up | as in the table, measured in the review of #310 |
  | Always at the last injector | 12 of 1,728, all with 24 or 32 | 194 more fail |
- **Producers are unchanged.** The #291 survey prints the same counts, and the same pressures to the
  last bit.
- **Replays.** SPE3 to 15 years (8,761 values) and SPE5 Case 1 to its shut-in (562,540 values) are
  identical to those before the change, wall time aside. In both, and in the `flowexp_comp` record
  cases, no evaluation finds a well with a stream at or above its connection pressure.
- **With #275.** On `5415582`, which merges it, both replays are identical to those of `5d322bb`, the
  `master` it merges, and the three surveys print what they did on `0907187`.

Reproduce, release build (about three minutes, and under one for the staggered survey):

```bash
cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib comp_newton_injector_shut_off_survey -- --ignored --nocapture
cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib comp_newton_staggered_injector_survey -- --ignored --nocapture
```

For the *before* column, in a scratch worktree, first run
`git checkout 164e54f -- src/lib/ressim/src/compositional/newton.rs src/lib/ressim/src/compositional/wells.rs`
and delete the test `comp_newton_a_well_held_at_its_limit_keeps_its_direction`, which needs the new
code. Machine: 4-core Intel Xeon at 2.30 GHz, rustc 1.97.0.

### C10 / #275 — rate wells start at the BHP that meets their target (2026-12-29)

**Change.** Newton starts a rate-controlled well at the BHP that meets its target at the starting
cells, instead of half way between its limit and the cell pressure. A solve that fails from there is
tried once more from the old guess at the same `dt`. The rule is in
[the well design](COMPOSITIONAL_WELL_DESIGN.md#the-bhp-update-163-175). The converged equations,
tolerance, iteration budget and `dt` cuts are unchanged.

**Effect.** Before is `164e54f`, after is `47ca23b`; release, Linux x86-64.

| | Before | After |
| --- | ---: | ---: |
| SPE5 Case 1 to its shut-in: Newton iterations (1,239 steps, no failed attempt) | 6,228 | 5,065 |
| SPE3, 15 years: Newton iterations (180 steps, no failed attempt) | 1,054 | 702 |
| SPE3, worst relative component balance | 9.7e-11 | 1.9e-10 |
| `comp_newton_rate_producer_sweep`: failures of 1,944 | 4 | 0 |

- **Both starts are needed.** In the sweep the solved start alone fails 10 solves and the old guess
  alone fails 4; none fails from both.
- **Same answers on the two replays.** SPE5 stops on the same day, 6285.34375 d. Over all its reports pressures differ by
  at most 5.8e-6 bar, saturations by 1.6e-8 and cumulative volumes by 4.1e-8 relative. SPE3 pressures
  differ by at most 2.5e-8 bar and surface rates by 3.1e-9 relative.
- **Not the same answer near a BHP limit, until #313.** Inside the 5% switching margin two results satisfy the
  equations: the well on its target, or on its limit delivering up to 5% more. Which one Newton
  reaches depends on where it starts, before this change too. The review of PR #309 solved a one-cell
  producer grid from both starts: of 11,470 cases that converge from both, 15 end on different
  controls. In 13 of them the solved start puts the well on its limit, 0.15% to 4.4% above target; in
  the other 2 it is the reverse. Two were repeated over 20 days of depletion (ternary, PI 1, half the
  cell's moles per day, limit 10% of the initial pressure, 1 d steps; uncommitted probe on `d290c43`
  plus the review fixes):

  | Start | First step from the old guess | First step from the solved start | Cumulative at 20 d |
  | --- | --- | --- | --- |
  | 150 bar, `z = [0.2, 0.5]` | on target, 58.30 bar | on its limit, 54.60 bar, +4.4% | +0.10% |
  | 200 bar, `z = [0.5, 0.2]` | on target, 75.74 bar | on its limit, 71.84 bar, +4.0% | −0.01% |

  Only the first step chose a different control, and the pressures were never further apart than after
  it. At 0.25 d steps no control differed. Since #313 (above) both starts end on the target.
- **A step always moves the cells.** The solved start meets the rate row before the first update, so a
  step that takes less than 1e-8 of each cell's inventory would pass the convergence test as it stands
  while its production is booked. A solve with an active rate row therefore takes at least one update
  (`comp_rollback_a_tiny_rate_controlled_step_leaves_the_cell_what_it_books`).
- **The balance is looser by a factor of two on SPE3**, because fewer iterations run past the 1e-8
  each row is asked for. It is five times inside the replay's 1e-9 bound.
- **It does not get past the month-218 stall** (#116), which does not come from the wells: an
  uncommitted probe on `2be2603` failed from `stall_218.json` at the same residual with either start.

**Older tests.** The regressions for #163, #175 and #291 reproduce defects met on the way from the old
guess, so they ask for it (`from_control_guess`). So do the #116 diagnostics
(`from_control_guess_for_test`), whose recorded numbers are from that start.

```bash
cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib comp_newton_rate_producer_sweep -- --ignored --nocapture
SPE5_SHUT_IN_OUT=spe5.json cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib comp_spe5_shut_in_replay_with_options -- --ignored --nocapture
SPE3_REPLAY_OUT=spe3.json cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib comp_spe3_full_horizon_replay -- --ignored --nocapture
```

### C10 / #291 — Newton stops cycling across a producer's shut-off (2026-12-27)

**Defect.** A producer that drew its cell down to its BHP within one step made Newton alternate
between the flowing side and the shut-off side of the BHP until its 20 iterations ran out. It needed
a large well index or a long step, and with a source it could fail at every step size.

**Change.** A step that would take a well's cell back above its shut-off for the second time in a
solve lands on it instead, and the source there has the flowing side's derivatives. A well with
several completions stops where the last of them reopens. The rule is in
[the well design](COMPOSITIONAL_WELL_DESIGN.md#producer). Tolerance, iteration budget, timestep
ladder and converged equations are unchanged.

**Effect.** `comp_newton_producer_shut_off_survey` solves each step once, then at half the step while
it fails, up to ten attempts. The grid is columns of 1, 2 and 4 cells with one producer: five fluid
compositions, 120 to 280 bar, BHP from 5 bar above to 80 bar below that, well indices 1 to 1e4, 0 to 2
cell volumes injected per 30 days, and steps of 0.3, 3 and 30 days. The other rows are 400 seeded
random cases each. Before is `f82c1b9`, after is `8708417`.

| Producers | Steps | First attempts that fail, before → after | Steps that exhaust the ladder | Newton iterations |
| --- | ---: | ---: | ---: | ---: |
| One, one completion (grid) | 4,860 | 1,492 → 70 | 448 → 0 | 202,742 → 29,751 |
| Two, one completion each | 400 | 96 → 17 | 9 → 0 | 12,745 → 3,638 |
| One, two completions | 400 | 167 → 22 | 27 → 0 | 19,864 → 3,280 |
| One, three completions | 400 | 180 → 34 | 33 → 0 | 20,562 → 3,414 |
| One, three completions 0.1 bar of head apart | 400 | 308 → 243 | 34 → 0 | 21,716 → 6,020 |
| Two, two completions each | 400 | 254 → 214 | 81 → 49 | 13,194 → 6,240 |

- **Same answers.** 4,361 first attempts converge both ways: 4,291 end at bit-identical pressures, and
  the other 70 differ by at most 1.5e-8 bar.
- **Two solves are lost**, both SPE5 oil in two cells that start 5 bar below the BHP. They converge at
  a shorter step.
- **What still fails.** With one completion, solves that run out of iterations; the oil cases that were
  traced flip between liquid and two-phase at the well, a different cycle
  ([#296](https://github.com/sergeyfarin/ressim/issues/296)). With several completions, mostly
  `Crossflow` at an iterate ([#302](https://github.com/sergeyfarin/ressim/issues/302)).
- **Rate wells.** `comp_newton_rate_producer_sweep` fails on 4 of 1,944 solves, 17 before. The 13 that
  now converge are a gated test.
- **Replays.** SPE3 to 15 years (8,761 values) and SPE5 Case 1 to its shut-in (562,540 values) are
  identical to those before the change, wall time aside.

Reproduce, release build (the survey takes under a minute after the change and about three before it):

```bash
cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib comp_newton_producer_shut_off_survey -- --ignored --nocapture
```

For the *before* column, first run
`git checkout f82c1b9 -- src/lib/ressim/src/compositional/newton.rs src/lib/ressim/src/compositional/wells.rs`
in a scratch worktree. `SHUT_OFF_STATES=1` prints the pressures behind *Same answers*. Machine: 4-core
Intel Xeon at 2.30 GHz, rustc 1.97.0.

### C14 / #284 — no second evaluation of the accepted state (2026-12-24)

**What changed.** The run keeps the whole evaluation of the accepted state (flash and derivatives),
not only its flash, and hands it to the first assembly of every attempt, retries included. A new or
restored run makes it once, in its first step. A re-assembly with wells held at their BHP limit
reuses the evaluations of the assembly it repeats. The flash, its tolerances, its cold start and the
checkpoint format did not change.

**Same answer.** Parent `47b6b8a` against `ef35db9`, every recorded value compared exactly except
wall time. The cell flashes were counted with a temporary probe on both sides:

| Replay | Values compared | Differences | Cell flashes before | After |
| --- | ---: | ---: | ---: | ---: |
| SPE5 Case 1 to its shut-in (1,239 attempts) | 562,540 | 0 | 915,516 | 733,383 (−19.9 %) |
| SPE3 Case 1 to 15 years (221 attempts, 21 of them failed) | 8,761 | 0 | 621,108 | 549,504 (−11.5 %) |

The counts fall by exactly one flash per cell per attempt. Neither replay re-assembles for a held
well, so that part of the change saves nothing on them.

**Cost.** One thread, Intel Xeon at 2.10 GHz, rustc 1.97.0, Node 22.24.0. Alternating runs of
`47b6b8a` and `870e84c`, two per side for SPE3 and four for the others, range in brackets:

| | Parent | #284 | Ratio |
| --- | ---: | ---: | ---: |
| SPE5 to 730.5 d (144 steps), native | 9.3 s (8.5–10.2) | 7.0 s (6.8–7.3) | 1.3× |
| SPE5 to 730.5 d, WASM in Node | 12.9 s (11.5–14.2) | 9.8 s (9.4–10.5) | 1.3× |
| SPE3 to 365.25 d (12 steps), native | 44.0 s (43.9–44.2) | 35.4 s (35.2–35.6) | 1.2× |

Both segments gain more than their full runs did at these revisions. The change saves one evaluation
per attempt, and the early steps took fewer iterations per attempt than the rest: 26 % of SPE5's
passes (one flash of every cell) were repeats to 730.5 d against 20 % over the run, and 17.6 % of
SPE3's in its first year against 11.5 % over 15 years.

**With #273 merged.** #273 removed SPE3's 21 failed attempts and cut its Newton work. The replays on
`525c2f0` (master without #284) and `5c88bc0` (with it) have identical recorded values:

| Replay | Cell flashes before | After |
| --- | ---: | ---: |
| SPE3 Case 1 to 15 years (180 attempts, none failed) | 342,468 | 284,148 (−17.0 %) |
| SPE5 Case 1 to its shut-in (1,239 attempts) | 915,663 | 733,530 (−19.9 %) |

The full SPE3 run is **1.17×** faster: 139–143 s before and 118–122 s after, over three pairs run
side by side on separate cores of an Intel Xeon at 2.30 GHz, 1.16–1.20× per pair. Taking the fastest
of five runs for each report also gives 1.17×, and 1.26× for the first year alone. The share of
repeats is now nearly the same in both, 17.0 % and 17.6 %, so it does not explain that difference;
the cause is not established. The full SPE5 run was timed only on busy machines: 1.23–1.24× in two
pairs and 1.16× in a third.

The 144 WASM snapshots are byte-identical to the parent's. The machine is slower than #263's, so
compare ratios with that record, not times.

**Gates.** `comp_rollback_no_attempt_evaluates_the_accepted_state_again` counts the flashes of a new
run, an accepted step, a failed step and a cut step.
`comp_newton_a_rate_producer_on_its_bhp_limit_still_steps` counts them with a well held at its limit.
`comp_newton_starting_evaluations_save_flashes_and_change_nothing` compares a solve with and without
the kept evaluations. `comp_rollback_a_starting_state_that_cannot_be_evaluated_keeps_its_failure`
pins what a run reports when its starting state cannot be flashed or differentiated.

### #218 — phase appearance across a producer-BHP bracket (2026-12-22)

Slice C of the #212 sensitivity audit. **Question:** on a one-cell compositional depletion, does
the second phase appear at the right pressure and time as the producer BHP is moved across the
saturation pressure, natively and through the production worker?

**Answer.** Yes. On all 40 runs the pressure, the time and the trajectory agree with an independent
reference. `flowexp_comp` referees the 31 runs it completes at a Newton tolerance of 1e-10. It aborts
on the other 9 just above the saturation pressure, and JutulDarcy referees those. The component
balance misses its band at every BHP, and at 112 and 109 bar that drift stops the late production totals from refining, so those
rows are *inconclusive* on refinement.

**Revision and environment.** Runs recorded on master `ec3004f`'s engine and again after merging
`47b6b8a` (#263's assembly change): the 40 native and 20 worker records are identical but for wall time.
Rerun on 2026-12-27 at `f82c1b9f`, after #273 and #284 changed code these runs execute: the 40 native
records are bit-identical to those of `a1d0e4f`, the 20 worker runs equal native bit for bit, and every
verdict and number below stands. Node v22.24.0 driving the shipped wasm bundle through
`src/lib/workers/sim.worker.ts`; rustc 1.97.0; `flowexp_comp` and PTFlash from the pinned OPM
2026.04 build; JutulDarcy 0.3.7 on Julia 1.12.7. Commands: [`tools/compositional_phase_appearance`](../tools/compositional_phase_appearance/README.md).

#### The study

The case is `opm/compositional/depletion/bhp/DEPLETION.DATA`: a 10 000 m³ closed cell of liquid at
150 bar and 150 °C, `z = [0.1, 0.3, 0.6]` of CO₂, methane and decane. Only the producer BHP (112, 109,
100, 80 bar) and the timestep vary. The first day is 40 steps of 0.025 d and the next 19 are 1 d each;
levels /1, /2, /4, /8 and /16 split every step that many ways.

Each BHP runs on **two fluids**. `deck` is the deck's own. `pinned` is `pinned-ternary`, the only
ternary the worker accepts, whose critical constants are rounder and match the ones hard-coded in
OPM's `ThreeComponentFluidSystem`. Their saturation pressures differ by 0.23 bar, nearly five times
the 0.05 bar band, so each fluid is judged against its own.

- **Oracle 1, saturation pressure.** Until a second phase appears the cell's composition cannot
  change, so it must appear at the initial mixture's saturation pressure whatever the BHP. OPM's
  PTFlash stability test, bisected to 1e-8 bar, gives **109.5226037 bar** (`deck`) and
  **109.2892306 bar** (`pinned`). ResSim's own stability test gives the same values to 1e-6 bar.
  PTFlash calls a mixture unstable only once its trial sum exceeds 1 + 1e-5, so its *verdict* flips
  0.0018 bar lower; the thermodynamic value is the one used.
- **Oracle 2, trajectory.** `flowexp_comp` on the same deck at the same timesteps. Neither side is
  converged in time, so they are compared level by level and never across levels. A run referees only
  if it completes at a Newton tolerance of 1e-10 with one accepted timestep per step asked for.
- **Oracle 2's fallback.** JutulDarcy, which shares no code with OPM or ResSim, on the same ladder.
  It completes all 40 runs without cutting a step. On the 31 runs `flowexp_comp` completes
  the two agree within 0.00023 bar, 8e-7 in saturation and 4e-7 in composition, with the onset in
  the same step. It judges the other 9. Its surface liquid is PTFlash at
  `STCOND` of what its cell lost, the step `flowexp_comp`'s own production goes through.

#### Verdicts

The owner approved these bands as written on 2026-12-28, after seeing the results. That includes
closure at 1e-8, so those rows stay *contradicted* until #254 is resolved. The five questions are
judged separately because they have different oracles.

| Question | Band |
|---|---|
| Transition | Appears only below `p_sat`, within 0.05 bar or one step's pressure change; reconstructs to 1e-12; fugacity residual ≤ 1e-11 |
| Time | Inside the reference's bracketing step |
| Trajectory | p 0.02 bar, Sg 5e-4, z 1e-4, each component's cumulative and the surface liquid 1% |
| Closure | Each component ≤ 1e-8 of its initial moles, at every step |
| Refinement | Every ResSim observable contracts over /4, /8, /16 (monotone, ratio ≤ 0.8). One that does not has no error estimate, so the row is *inconclusive*: the rule the owner approved for #217, applied here so that #212's table means one thing |

| Fluid | BHP (bar) | Pressure before → at appearance, /16 (bar) | Appears at, ResSim / reference step (d) | Worst p (bar) | Worst Sg | Worst z | Worst cumulative | Closure, /1 → /16 | Transition | Time | Trajectory | Closure | Refinement |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| `deck` | 112 | never | never / never | 0.0002 | 0 | 2.0e-8 | 0.008% | 8.7e-8 → 1.8e-6 | supported | supported | supported | **contradicted** | *inconclusive* |
| `deck` | 109 | 109.5262 → 109.5222 | 0.49531 / (0.49375, 0.49531]† | 0.0003 | 2.2e-7 | 5.8e-8 | 0.003% | 4.8e-8 → 9.0e-7 | supported | supported | supported | **contradicted** | *inconclusive* |
| `deck` | 100 | 109.6434 → 109.5218 | 0.18438 / (0.18281, 0.18438]† | 0.0001 | 9.6e-7 | 1.3e-7 | 0.001% | 1.3e-8 → 1.2e-6 | supported | supported | supported | **contradicted** | supported |
| `deck` | 80 | 109.8811 → 109.5182 | 0.09531 / (0.09375, 0.09531] | 0.0002 | 6.6e-7 | 1.8e-7 | 0.001% | 6.5e-9 → 1.3e-6 | supported | supported | supported | **contradicted** | supported |
| `pinned` | 112 | never | never / never | 0.0002 | 0 | 2.0e-8 | 0.007% | 8.2e-8 → 1.7e-6 | supported | supported | supported | **contradicted** | *inconclusive* |
| `pinned` | 109 | 109.2921 → 109.2891 | 0.56094 / (0.55938, 0.56094]† | 0.0003 | 2.2e-7 | 3.6e-8 | 0.003% | 2.8e-8 → 1.1e-6 | supported | supported | supported | **contradicted** | *inconclusive* |
| `pinned` | 100 | 109.3051 → 109.2770 | 0.18750 / (0.18594, 0.18750] | 0.0001 | 1.0e-6 | 9.6e-8 | 0.001% | 1.3e-8 → 1.2e-6 | supported | supported | supported | **contradicted** | supported |
| `pinned` | 80 | 109.3478 → 109.2517 | 0.09688 / (0.09531, 0.09688] | 0.0002 | 6.7e-7 | 3.2e-7 | 0.001% | 6.2e-9 → 1.3e-6 | supported | supported | supported | **contradicted** | supported |

† JutulDarcy at /16. It also referees `deck` 109 bar /4 and /8, and `pinned` 109 bar /2, /4, /8 and
100 bar /8. "Worst" covers every level and every shared report. The surface liquid,
reported on `deck` only because `pinned-ternary` pins no surface conditions, is compared on all 20
`deck` runs and is never worse than 0.008%. All 40 native runs reached the requested 20 d with no retries. All 20
`pinned` runs completed through the worker **bit for bit equal** to native, so this study adds no
native/WASM difference to [#156](https://github.com/sergeyfarin/ressim/issues/156). The worker does
not accept the `deck` fluid. `p_sat` is Oracle 1's in every row: 109.5226 or 109.2892 bar.

#### Refinement and sensitivity

Transient quantities converge at first order: their contraction ratio is 0.45–0.51 at 1 d on every
row that becomes two-phase. A change between neighbouring BHPs counts as resolved when it exceeds
twice the larger Richardson error.

Each cell is the change ± the larger Richardson error of its two rows; *n/e* is not estimable.

| Fluid | BHP change (bar) | p at 1 d (bar) | Sg at 1 d | Moles by 1 d | Moles by 5 d | Moles by 20 d |
|---|---|---|---|---|---|---|
| `deck` | 112 → 109 | −2.6837 ± 0.0011 | 0.001714 ± 1e-5 | 1.694e5 ± 4e2 | 2.815e5, *n/e* | 2.844e5, *n/e* |
| `deck` | 109 → 100 | −4.6761 ± 0.0070 | 0.040393 ± 6e-5 | 1.709e6 ± 3e3 | 3.272e6 ± 6e3 | 3.364e6, *n/e* |
| `deck` | 100 → 80 | −9.7101 ± 0.0139 | 0.084553 ± 1e-4 | 3.757e6 ± 5e3 | 7.408e6 ± 3e4 | 7.893e6 ± 5e3 |
| `pinned` | 112 → 109 | −2.8161 ± 0.0008 | 0.000855 ± 6e-6 | 1.427e5 ± 2e2 | 2.086e5, *n/e* | 2.103e5, *n/e* |
| `pinned` | 109 → 100 | −4.6666 ± 0.0071 | 0.040418 ± 6e-5 | 1.707e6 ± 3e3 | 3.276e6 ± 6e3 | 3.364e6, *n/e* |
| `pinned` | 100 → 80 | −9.7395 ± 0.0139 | 0.085090 ± 1e-4 | 3.774e6 ± 5e3 | 7.427e6 ± 3e4 | 7.909e6 ± 5e3 |

The reference gives the same change to within 5e-5 of its size at 1 d in every row, and to 3e-4 at
5 d and 20 d. Every change with an estimate is resolved. The time at which the pressure crosses
`p_sat` is resolved everywhere: 0.494, 0.184 and 0.095 d at 109, 100 and 80 bar on `deck`.

The sequences that do not contract:

| BHP (bar) | Observable | ResSim, `deck` / `pinned` | Reference, `deck` / `pinned` |
|---|---|---|---|
| 112 | moles by 5 d | 4.87 / 0.77, not monotone | 0 / 0 (the same at every level) |
| 112 | moles by 20 d | 2.10 / 17.8 | 0 / 0 |
| 109 | moles by 20 d | 4.79 / 2.75 | 0.50 / 0.62 |

The surface liquid by 20 d on `deck` follows the moles: 2.10 at 112 bar and 10.4 at 109 bar. The cause is the
balance drift of finding 1: it grows with the step count while the timestep error shrinks. In the
scratch run of finding 1, at a Newton tolerance of 1e-10, both 109 bar rows contract on everything
(0.38 and 0.55 by 20 d). The 112 bar rows still do not: the reference's totals no longer depend on
the timestep there, so what is left is drift alone, about 1e-6 of the total. The totals
still agree with the reference within 0.008%, and the unestimated changes are at least 1500 times the
drift. `judge.py --markdown` prints every observable with its error and contraction, the first-day
average rate and the end-of-step rate as separate columns, and the solver work.

#### Findings

1. **The component balance drifts by up to Newton's tolerance on every step**
   ([#254](https://github.com/sergeyfarin/ressim/issues/254)). A step is accepted once its residual is
   below 1e-8 of each component's inventory. The well ledger books the whole production, and near
   equilibrium the residual keeps one sign, so more steps mean more drift. Tested in a scratch
   worktree: a tolerance of 1e-10 cuts the drift by 25 to 1300 times (worst 1.8e-6 → 2.4e-8) for 11–16%
   more Newton iterations. No tolerance is changed here.
2. **`flowexp_comp`'s default Newton tolerance is too loose for these bands**
   ([#256](https://github.com/sergeyfarin/ressim/issues/256)). At its default 1e-7 it moves by up to
   0.015 bar and 1.3e-4 in composition from its own answer at 1e-10. The first pass of this study used
   the default and found an apparent composition failure of 1.3e-4 at 80 bar. At 1e-10 the same
   comparison is below 1e-6. A run at the
   default therefore never referees. Two runs complete only there, `pinned` 109 bar /2 and 100 bar /8.
   On the second, ResSim is 0.0074 bar from `flowexp_comp` at the default and 0.00012 bar from JutulDarcy.
   The same error explains the composition drift in C12's committed BHP fixture.
3. **The reference aborts near `p_sat`** on `deck` 109 bar /4, /8, /16 and 100 bar /16, and on
   `pinned` 109 bar /2, /4, /8, /16 and 100 bar /8. Its Newton stops converging just above the
   saturation pressure and gives up after ten step cuts. No tolerance between 1e-10 and the default
   helps: 1e-9 and 1e-8 abort on all nine at the same report as 1e-10, and so do 3e-10, 3e-9, 3e-8 and
   5e-8 on `pinned` 100 bar /8, the only run they were tried on. Loosening to 1e-6 lets most finish but moves the
   pressure by up to 0.08 bar, so it cannot judge a 0.02 bar band. ResSim and JutulDarcy complete all
   of them, and agree within 0.0003 bar.
4. **At its default tolerance `flowexp_comp` places one onset a step late.** On `pinned` 109 bar /2
   ResSim and JutulDarcy appear at 0.5875 d and `flowexp_comp` at 0.6 d, from a single-phase state at
   109.28889 bar: 0.0003 bar *below* its own saturation pressure, inside PTFlash's 1e-5 margin. The
   run aborts at 1e-10, so it does not referee.

**The 1e-10 rule was set after seeing results**, with the owner's agreement (2026-12-23). It replaces a
rule for the late onset alone and a fallback to the default tolerance. It changes no verdict except
that, against `flowexp_comp` at its default, `pinned` 109 bar's *time* would be contradicted.

**What this does not cover:** rate control, water, more than one cell, other mixtures.

### C10 / #273 — rounding in the dependent row (2026-12-24)

**Defect.** `z_(N-1) = 1 - sum(z)` is not stored, so it carries an absolute error of up to
`(N-1) eps` however small it is. A component's row is scaled by its previous inventory, floored at
1e-8 of the cell's moles. For a trace dependent component the 1e-8 tolerance therefore asked for a
balance to 1e-16 of the cell's moles, below that error. Newton stopped improving just above the
tolerance and ran out of iterations.

**The floor grows with throughput.** Measured in a scratch probe (not committed) on a three-cell
column with a trace of 1e-10 and 1e-8, 24 iterations, no convergence test, 12 compositions a row.
Floor in units of `eps` times the cell's hydrocarbon moles, ternary fluid:

| Cell volumes through the cell per step | 0.01 | 1 | 10 | 100 | 1000 |
|---|---:|---:|---:|---:|---:|
| Worst dependent-row residual | 0.9 | 1.6 | 11 | 95 | 1,014 |
| Diagonal `dR/dz` over the cell's moles | 1.03 | 2.03 | 11.1 | 102 | 1,008 |

So the residual cannot settle below about one `eps` times how much the row responds to composition.
An allowance fixed at a few `eps` of the cell's moles, which #273 first proposed, covers SPE3 but
not a step of 100 cell volumes.

**Change.** The convergence test reduces the dependent row, and only that row, by
`(N-1) eps · sum_c max_v |dR_(N-1) / dz_v,c|`, over the cell and each cell coupled to it
(`AssemblyResult::dependent_row_roundoff_moles`). The probe's floors are at most 0.43 of it for the
ternary, 0.14 for SPE3 and 0.20 for SPE5. That leaves out the SPE3 and SPE5 cases (0.01 volumes, and
10 for SPE3) where the probe's solve did not converge for another reason: Newton cycles across the
BHP at which the producer shuts off, with or without the allowance
([#291](https://github.com/sergeyfarin/ressim/issues/291)).

The allowance applies whether or not the dependent component is a trace, but it only matters for a
trace. Its largest value in the SPE3 replay is 1.2e-13 of a cell's moles, where the row responds with
67 times those moles. At SPE3's original C7+3 fraction of 0.0034 that is 0.4 % of what the 1e-8
tolerance already allows. The Jacobian, the row scaling, the update, the tolerance and the timestep
ladder are unchanged.

A residual, or an allowance, that is not finite now counts as unconverged. The norm is a maximum, and
a maximum drops a NaN, so such a row used to count as zero. No case is known to produce one.

**What the replays show.** SPE3 to 15 years: 21 failed attempts become 0, see
[SPE3](SPE3_VALIDATION.md#dependent-row-rounding-273). SPE5 Case 1 to its shut-in keeps its 1,239
steps with no failed attempt and stops on the same day. The first 862 steps are identical. Step 863
then converges one iteration earlier (7 instead of 8), and steps 865 and 866 take 6 instead of 5,
so the total is 6,228 against 6,227 Newton iterations. From there the values differ in the last
digits: pressures by at most 6e-9 bar, saturations by 2e-10 and the watercut by 4e-11.

**Gates.** `comp_newton_a_trace_dependent_component_does_not_hover_at_its_rounding_floor` (1, 10,
100 and 1,000 cell volumes; it fails without the allowance and with a fixed one),
`comp_newton_a_material_imbalance_in_a_trace_dependent_component_is_rejected` (ten times the
allowance, still under 1e-12 of the cell's moles),
`comp_newton_the_rounding_allowance_is_nothing_to_a_present_dependent_component` and
`comp_newton_a_non_finite_row_never_reads_as_converged`.

### C14 / #263 — one flash per cell per assembly (2026-12-23)

**What changed.** Accumulation, every face and every well completion each flashed and differentiated
the cells they touch, so an interior 3-D cell was evaluated at least seven times per assembly at the
same primaries. The accumulation pass now makes one `CellEvaluation` per cell, and `face_flux` and
the wells take it as an argument. The run also keeps the accepted state's flashes from the assembly
that accepted it, for the next step's previous inventory and for `Snapshot`. The flash, its
tolerances and its cold start did not change.

**Same answer.** Parent `2be2603` against `850f47d`, every recorded value compared exactly except
wall time:

| Replay | Values compared | Differences |
| --- | ---: | ---: |
| SPE5 Case 1 to its shut-in (1,239 steps, 6,227 Newton iterations) | 562,540 | 0 |
| SPE3 Case 1 to 15 years (200 steps, 21 failed attempts, 1,494 accepted Newton iterations) | 8,761 | 0 |

On `ca5dfce` the SPE5 run to 730.5 d is also identical to the parent on each target, and native and
WASM still agree with each other.

**Cost.** SPE5 from scratch to 730.5 d on its production interval (144 steps, 557 Newton
iterations), one thread, Intel Xeon at 2.30 GHz, rustc 1.97.0, Node 22.24.0. Two alternating rounds
on an otherwise idle machine, which agreed within 5 %:

| | Parent `2be2603` | `ca5dfce` | Ratio |
| --- | ---: | ---: | ---: |
| Native, whole run | 33.0 s | 6.1 s | 5.4× |
| WASM in Node, whole run | 39.0 and 40.0 s | 8.2 and 8.5 s | 4.7× |
| of which snapshots (144) | 2.6 and 2.7 s | 0.03 and 0.04 s | |

The full run to 6285.34 d (1,239 steps) took 91 s native, inside the `spe5` gate with other work
running, and 98 s in WASM (one run). These are Node measurements of the engine, not the browser
admission run #155 asks for.

```bash
SPE5_LAST_DAY=730.5 SPE5_SHUT_IN_OUT=out.json cargo test --release \
  --manifest-path src/lib/ressim/Cargo.toml --lib \
  comp_spe5_shut_in_replay_with_options -- --ignored --nocapture
```

The WASM figures step the same payload through `CompositionalSimulator`, one `getSnapshot()` per
interval, in a script that is not committed.

**Gates.** `comp_assembly_flashes_each_cell_once` counts the flashes of one assembly on a 3×3×3 grid
with two three-layer wells. `comp_rollback_accepted_flashes_belong_to_the_accepted_state` and
`comp_api_snapshot_does_not_flash_the_accepted_state_again` cover the kept flashes.

### C14 / #48 — rate-controlled wells at BHP-control cost (2026-10-30)

Measured on `2078469f` with `bash scripts/validate-compositional.sh all` (thermo,
fixture and flowexp_comp reference regeneration, wasm compile) and
`bash scripts/validate-solver-coverage.sh all`.

**Design decision.** The rate constraint is an equation in the Newton system with the BHP as its
unknown, eliminated locally by a scalar Schur complement (the OPM `StandardWell` structure). The
alternative the issue allowed — a bisection outside the Jacobian loop — was rejected because it
still freezes the BHP inside a Newton iteration, so the Jacobian omits the well's strongest
feedback and the constraint is only satisfied by an outer fixed point. `COMPOSITIONAL_WELL_DESIGN.md`
records the block derivation and why `J_ww` is scalar/diagonal.

**What changed.**

- `compositional/wells.rs`: `evaluate_well_control` evaluates a well once at the limit (control
  selection) and once at the Newton BHP, returning a `RateConstraint` with `d(rate)/d(u)` and
  `d(rate)/d(bhp)`. Surface-row derivatives are analytic for a single-stage separation (chained
  from `flash_derivatives` at surface conditions) and finite-differenced for a separator train.
- `compositional/assembly.rs`: `WellElimination`, `reduce_well_unknowns` and
  `recover_well_updates`. The linear solve and CPR still see the cell block, unchanged in shape.
- `compositional/newton.rs`: the BHP is carried as a Newton iterate with its own
  fraction-to-boundary bound, and the accepted BHP is reported.
- Control switching uses the black-oil 5% hysteresis margin: a target within 5% of the limit's
  capacity stays BHP-limited, and only outside that band does the rate row take over. Until #208
  the margin was floored at one rate unit, which kept targets below one m³/day or mol/day on
  their limit; #208 removed the floor and refuses a zero target (`COMPOSITIONAL_WELL_DESIGN.md`).

**Cost.** Release, one core, same process and case:

```text
single cell, three 0.25 d report steps   BHP control 0.003 s   rate control 0.004 s   1.23-1.47x
ORAT 7-report-step rate depletion         before 3.5 s          after 0.13 s
```

The single-cell figure is asserted by
`comp_cost_rate_controlled_against_bhp_controlled`; the source-evaluation count is asserted by
`comp_well_rate_control_uses_two_source_evaluations_not_a_bisection` (two evaluations per active
rate well per assembly, one for a BHP well), which is the machine-independent form of the same
claim. The 3.5 s ORAT figure was measured on the same machine before this change with the test
now at 0.13 s; the pressure path moved by 0.0012 bar at its worst point because the control now
holds the target through the Jacobian rather than replacing it with a BHP solve, and the existing
2 bar band still passes. The benchmark records also improved on the same commit: compositional/1D
plain `cum_injection_rel_err` 4.18e-4 -> 3.81e-5 and `worst_pressure_diff` 1.681 -> 0.0166 bar
(`bash scripts/benchmarks.sh check`, re-recorded in the follow-up commit).

**Gates.** `comp_well_rate_constraint_jacobian_matches_finite_differences` checks the rate row for
molar, surface-vapour and surface-total targets. `comp_well_rate_schur_correction_equals_the_full_dense_solve`
checks the local elimination against the full cell-plus-well system.
`comp_well_rate_control_holds_its_target_through_the_newton_system` runs three accepted steps and
checks the accepted rate and BHP. `comp_well_rate_limit_switches_with_hysteresis` checks both sides
of the band. `comp_water_rate_controlled_injector_holds_its_surface_target` does the same for
`SurfacePhase::Water`, closing the water-rate half #46 deferred to #48.
`comp_injection_mixture_rate_control_is_time_stepped_and_holds_opms_flash_rate` is the
acceptance's time-stepped mixture gate: eight 0.25 d steps of the 0.5/0.3/0.2 stream, against
OPM's own STCOND flash (105 024.7 mol/day) rather than `flowexp_comp`'s non-converging trajectory.

**Still not validated end to end against a simulator.** The C12 residual stands: no
rate-controlled `flowexp_comp` fixture converges in the timestep, so the control loop's trajectory
is checked by internal invariants and a closed-form single-cell target, not by an external
trajectory. `docs/COMPOSITIONAL_C12_FORENSICS.md` records the ruled-out mechanisms.

**Follow-up #85 (2026-10-30).** `Snapshot` and `Checkpoint` now carry `well_bhp_bar`, the
accepted flowing pressure per well, serde-defaulted and omitted when empty. The checkpoint schema
string stays `/1` because the field is additive and optional: an old payload restores with an
empty vector, and an old build ignores an unknown field. The restored run shows the last accepted
BHP before it steps, but the solve still does not read it back — reporting only, so a trajectory
cannot move. `compositionalWellState(config, snapshot)` uses it for the 3D well state's
`flowing_bhp`, keeping the configured `bhp` separate.

**Follow-up #88 — checkpoint accounting.** The `/1` checkpoint envelope now also carries
optional `cumulative_source_moles`, `cumulative_well_moles`, `well_surface_rates`,
`cumulative_well_surface_volumes` and `cumulative_well_surface_production_volumes`. Restore
validates finite values and per-well/component dimensions (water last when present), water-phase
presence in the surface fields, and nonnegative gross production. A narrow run setter restores
these reporting fields without feeding the totals into the solve. Fresh cases start with one
zero component row per configured well, including water, and no rows when there are no wells.
The surface rates, net volumes and gross production must be all present or all absent; restore
rejects a partial group so that one integral cannot silently restart alongside preserved totals.

Legacy checkpoints without these fields still restore. Their component totals start from zero
at restore; missing surface history stays unreported until the next accepted step. Their lost
history cannot be reconstructed from the grid. Resaving such a checkpoint is supported and
preserves this accounting without recording when its counters started. The schema stays `/1`
because these optional fields affect accounting rather than the physical model.

`comp_api_checkpoint_roundtrips_and_continues_identically` and
`comp_schedule_checkpoint_carries_position_and_continues_identically` check ledger continuity
before and after accepted steps, including water and scheduled switches. The surface-production
reversal test checkpoints at the production-to-injection boundary and checks that signed net
volumes and gross production both continue identically. Additional `comp_api_*` tests cover
initial dimensions, legacy restore/resave, malformed totals, and source history remaining separate
from solver input. These are restart-accounting contracts, not new external physics evidence.
The WASM shim serializes flattened well controls as plain objects, so JSON export retains the
well configuration. `compositional/checkpoint.test.ts` exercises JSON export and structured-clone
restore through the generated binding, then compares the complete snapshots after another step.

### C15 / V1b — immiscible water (#46, 2026-10-29)

Measured on `0debc26a` with `bash scripts/validate-compositional.sh thermo` (`comp_water_`, 18
tests, all passing); the fixture manifest is regenerated on that clean commit and `--check`
reproduces it.

**Model.** Water is a conserved component in a phase of its own, outside the EOS: no hydrocarbon
dissolves in it and none of it vaporizes. A case opts in with a `water` block and the `stone-ii`
relative permeability, which must come together; without them the engine runs none of the new
code. The layout appends `Sw` as the last column and the water balance as the last row of every
cell block (`CellPrimary::WaterSaturation`, `CellEquation::WaterBalance`), so pressure stays in
column 0 and every hydrocarbon offset is unchanged. Hydrocarbon inventories are the water-free
ones times `(1 - Sw)`; `beta` stays a mole split within the hydrocarbons.

- **Water properties** are ECLIPSE `PVTW` — `b_w = (1 + X + X²/2)/B_w`, `mu_w = mu_ref/(1 + Y + Y²/2)` —
  the law OPM Flow and JutulDarcy (`ConstMuBTable`) both implement. Water is counted in moles via
  the molar mass of H2O, so its row scales like every other; surface volume is exact.
- **Relative permeability** is Stone II over SWOF/SGOF through `relperm::RockFluidPropsThreePhase`,
  the black-oil engine's own functions (`comp_water_stone_two_is_the_black_oil_engines` checks
  value for value). Still required, still no default. A nonzero `pcow`/`pcog` column is rejected,
  not ignored: unequal phase pressures need the convention the plan asks for first.
- **The zero-hydrocarbon limit is rejected**, as the plan allows: an accepted state must have
  `Sw < 1`, and the fraction-to-boundary bound includes `Sw` on both sides. A waterflood stops
  short of it physically, at the gas or oil residual.
- **Wells**: a producer draws water at its own mobility; an injector injects either a hydrocarbon
  composition or water (`InjectedFluid`), at the cell's total mobility including water — the same
  law as C12 and as JutulDarcy. `SurfacePhase::Water` meters surface water.

**Against JutulDarcy** (`opm/compositional/water_injection/`, generated by
`tools/opm_compositional/run-water-injection.sh`, JutulDarcy 0.3.7): water injected at 330 bar into
ten cells of SPE3 gas at 300 bar, `Sw0 = 0.2`, producer at 270 bar, 60 days. Every state of both
simulators stays single-phase vapour, so Stone II's oil curve never enters, and the hydrocarbon
composition drifts by at most 4e-16 in JutulDarcy and under 1e-12 (asserted) in ResSim, as a
single phase must.

- *The oracle converges in time.* Successive refinements Δt = 2 → 1 → 0.5 → 0.25 d differ by
  0.345, 0.213, 0.120 bar and 6.8e-3, 4.4e-3, 2.2e-3 in `Sw` — first order, ratios 0.62/0.56 and
  0.64/0.51. `comp_water_reference_oracle_converges_in_time` fails if a ratio exceeds 0.67.
- *Matched step.* ResSim at Δt = 1 d against JutulDarcy at 1 d: **6.6e-6 bar, 1.7e-7 in Sw**.
  ResSim at 0.25 d against JutulDarcy at 0.25 d (first 15 days): **6.7e-6 bar, 1.7e-7**. Bands
  1e-4 bar and 1e-5. Agreement at two step sizes, five orders below the oracle's own time error,
  is what says the two compute one discrete model and converge to one limit.
- *Wellbore storage was the first mismatch.* JutulDarcy's simple-well node defaults to the hole
  volume (~0.3 m³), starts full of reservoir gas and injects it before any water. That gave
  1.3e-2 bar and 5.5e-4 in `Sw`, independent of Δt; with a 1e-4 m³ node JutulDarcy's day-1
  injector cell moved from 0.254382 to 0.254908 against ResSim's 0.254909. ResSim's wells have no
  wellbore storage by design, so the fixture runs without it, and the script says so.

**Not covered.** Capillary pressure (rejected); aqueous CO2 or brine (out of V1b's scope); a
hydrocarbon liquid phase against an oracle — the fixture deliberately stays above the dew point,
so Stone II's oil curve is checked against `relperm.rs` and by the FD Jacobian, not by a
simulator; multi-well control interactions beyond one water injector (the single-well water
surface-rate contract is `comp_water_rate_controlled_injector_holds_its_surface_target`); the UI,
which does not yet offer a case with water. Gate: `bash scripts/validate-compositional.sh thermo`
(`comp_water_`, 19 tests).

### #50 — compositional well schedules: WAG alternation and shut-in (2026-10-30)

**What landed.** `compositional/api.rs` carries an absolute-time `schedule` of well events, and
`compositional/wells.rs` gained `WellControl::ShutIn`. The event envelope itself is engine-neutral
(`src/lib/ressim/src/schedule.rs`): a time, a well id, and a flattened change. Compositional
changes replace the control, the prescribed injected stream, or both; the black-oil side will fill
the same envelope with its own control type under #17, so the scenario contract is one schedule
rather than two.

**Timing and lifecycle.** `CompositionalCase::step` caps the requested `dt` at the next event and
applies the event only after an accepted step reaches that time. A switch therefore cannot happen
inside an accepted step, and the caller continues on the remainder of its report interval. When the
boundary interval is shorter than the normal minimum timestep (day 1.0000005 after a daily report
step leaves 5e-7 d), the cap lowers the retry floor for that explicitly requested interval so Newton
runs instead of returning `Budget` without an attempt. The same allowance applies to a remainder
that starts at an event boundary: an event at day 0.9999995 leaves 5e-7 d to finish the daily report
step, and that call is not capped by the next event. A caller's own tiny step away from a boundary is
still refused. Events must be in nondecreasing time order
and a well may not have two changes at any one instant — including when another well's event is
listed between them; an ambiguous schedule is refused at the boundary rather than sorted silently.
`t = 0` events are applied when the case is built.

**Schema guard.** A scheduled case uses `ressim-compositional-case/2`; an unscheduled case keeps
`/1`. A build that predates schedules accepts only `/1`, so it refuses a scheduled payload as an
unsupported schema rather than ignoring its events and running a different case. The checkpoint
envelope stays `/1`, but its embedded `config` carries `/2`, so the same guard refuses a scheduled
checkpoint in an older build. A case with a `separator_switch` (#96) uses `/3` for the same reason,
with or without a schedule, and a case with `gas_recycle` (#97) uses `/4`, with or without either;
`docs/SPE3_VALIDATION.md` describes both. `CaseConfig::validate` holds one table of which field
needs which version.

**Restart.** A checkpoint stores `schedule_position`, the number of events applied, and
`schedule_boundary_pending`, whether the next step is the report remainder after an event. The
latter is state, not inferable from the clock: at day 1000 a consumed `5e-7 d` remainder is
indistinguishable from roundoff under any practical clock tolerance, so carrying it keeps the
restored timestep policy identical. A checkpoint from before the field existed is inferred with
`event_at(checkpoint.time, last event)`, whose tolerance is roundoff-scale (`1e-11 * time`, i.e.
`1e-8 d` at day 1000) rather than the old `1e-9 * time` band (`1e-6 d`). The C13 roundtrip test is
extended by `comp_schedule_checkpoint_carries_position_and_continues_identically`, which crosses
three event boundaries after the restore and compares the resulting pressure and composition.

**Gate.** `comp_schedule_wag_cycle_switches_exactly_in_time_and_conserves_mass` runs five cells on
the pinned binary with immiscible water. The injector alternates water → gas → water → gas, shuts in
and reopens on integer days. Every step accepts exactly the scheduled interval with **one attempt**
(no retry is triggered by a switch), the clock lands on each event, and after every switch

```text
inventory(t) - inventory(0) = sum over wells of cumulative_well_moles(t)
```

holds per component to `1e-8` relative, water last. A shut-in injector contributes zero and reports
a flowing BHP of zero; opening it changes no completions and the next interval injects again.
`comp_schedule_short_boundary_interval_is_attempted` and
`comp_schedule_short_remainder_after_event_is_attempted` cover both short-boundary directions;
`comp_schedule_restore_derives_boundary_from_clock_only` checks that restore does not grant the
remainder allowance merely because replay applied a historical event;
`comp_schedule_restore_keeps_consumed_allowance_at_long_clock` covers the day-1000 case, both with
the carried flag and with flag-less inference;
`comp_schedule_a_caller_tiny_step_is_still_refused` keeps the guard from becoming a general bypass.
The validation test covers the non-adjacent same-time conflict and the `/1`-with-events refusal.
Measured on `92aa98f4` in release: the WAG gate **0.11 s**, all ten `comp_schedule_*` tests
**0.18 s** (`cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib comp_schedule_`).
Gate command: `bash scripts/validate-compositional.sh thermo` (`comp_schedule_`, 10 tests, plus the
shared `schedule::tests::` envelope tests). That tree also passed
`bash scripts/validate-solver-coverage.sh all`, `bash scripts/validate-cross-solver.sh`,
`bash scripts/benchmarks.sh check --tier fast` and `pnpm run validate:product`.

**Not covered.** This is an internal timing/conservation contract, not an OPM `SCHEDULE` trajectory
comparison. Black-oil consumption of the envelope is #17; relative-permeability hysteresis is E4;
a deck parser is separate. The WAG fixture runs on BHP controls because the pinned binary and
ternary fluids declare no surface conditions, so surface-rate switching remains #48's separate
surface-rate contract rather than a new oracle claim.

### C10 linear routes — block-sparse Jacobian, sparse LU and CPR (#49, 2026-10-28)

The Jacobian is now assembled into `BlockSparseMatrix` (one `N x N` block per cell and per face
neighbour; a rate-controlled well's BHP unknown is eliminated locally, so the matrix it reaches
still has only cell blocks), and each Newton
iteration solves the row-scaled system on a `LinearRoute`:

| Route | What it is | Role |
| --- | --- | --- |
| `dense-lu` | the previous Gaussian elimination, on the densified matrix | the oracle; small grids only |
| `sparse-lu` | faer sparse LU on the block pattern | default up to 512 rows |
| `fgmres-cpr` | restarted FGMRES, right-preconditioned by a two-stage CPR | default above 512 rows |
| `auto` | the size rule above | `LinearOptions::default()` |

**The CPR is the compositional one the plan asked for, not black-oil's quasi-IMPES.** Restriction
weights are true-IMPES from each cell's own row-scaled accumulation block (`D^T w = e_p`), which for
this mole-balance formulation is the volume balance: partial molar volumes annihilate every `dz`
column because the fluid fills the pore volume for every composition. Wells have no equation of
their own, so they enter the coarse operator `W^T A P` through their cell's diagonal block — the
BHP feedback included, and no separate well policy needed. The coarse pressure system is solved
exactly by sparse LU; the second stage is block-ILU(0) on the full matrix. The derivation is in
`compositional/linear.rs`'s module docs.

**Report contract (§6 item 4) met in the same change.** Every linear solve appends a
`LinearSolveReport` to `NewtonReport::linear_history`: route actually run, RHS norm, the **true**
full-system residual `||b - A x||` recomputed from the returned correction (never the Krylov
recurrence), reduction, iterations and finite-solution status. A CPR solve that misses its
tolerance is `NewtonError::Linear(NotConverged)`, classified as a linear failure by the lifecycle,
never a correction.

**Agreement with the dense oracle.**

- Under test, every sparse-LU solve of at most 300 rows is shadowed by the dense oracle and fails
  above 1e-9 relative (`linear::shadow`). Over the whole compositional gate that is **6,896 systems
  (3 to 144 rows), worst `||x_sparse - x_dense||_inf / ||x_dense||_inf` = 1.7e-12**.
- The whole `validate-compositional.sh thermo` gate passes on each route forced in turn
  (`RESSIM_COMP_LINEAR_ROUTE=dense-lu|sparse-lu|fgmres-cpr`, test builds only), the OPM-referenced
  C12 fixtures and the convergence census included.
- `comp_linear_*`: sparse vs dense on a 144-row SPE5 box at ≤ 1e-10; CPR vs dense ≤ 1e-7 at its
  1e-11 tolerance; Newton on all three routes from one state with both wells, direct routes in
  identical iterations and accepted states equal to 1e-12, CPR to 1e-9.

**Cost.** One linear solve on a box grid with a pressure gradient, gravity on the vertical faces,
a BHP injector and producer (`comp_linear_cost_spe5_and_spe3_size`, `#[ignore]`d). SPE5 size is
7x7x3 at SPE5's six components; SPE3 size is 9x9x4 on the ten-component **timing fluid** of
`cost_tests.rs` (at measurement time SPE3's own fluid was not pinned; #51 subsequently pins a
nine-component fluid, so this remains a ten-component timing case). Measured on `0ab2af3` (clean tree), AMD EPYC 3251, one thread,
release; ranges are over three runs (wasm: three per route).

| System | Rows | Block-sparse J | Dense J would be | Assembly | `sparse-lu` | `fgmres-cpr` (7 its) | `dense-lu` |
| --- | ---: | ---: | ---: | ---: | ---: | ---: | ---: |
| SPE5 size, native | 882 | 0.25 MB | 6.2 MB | 78–83 ms | 9.5–10.3 ms | 1.8 ms | 37.5–43.7 ms |
| SPE5 size, wasm | 882 | | | 112–208 ms | 35.5–45.7 ms | 12.3–14.3 ms | 344–385 ms |
| SPE3 size, native | 3,240 | 1.6 MB | 84 MB | 330–345 ms | 109–134 ms | 8.7–12.1 ms | not run |
| SPE3 size, wasm | 3,240 | | | 431–466 ms | 251–256 ms | 13.6–14.9 ms | not run |

Wasm peak linear memory, one route per fresh instance (it never shrinks, so it is the high-water
mark): SPE5 size 9.9 MB on sparse LU, **3.7 MB on CPR**, 9.5 MB on dense; SPE3 size **66.7 MB on
sparse LU** (fill-in), **7.8 MB on CPR**. Against the browser budget recorded in
`SOLVER_COMPARISON_SUMMARY.md` ("a constrained heap"; no `> ~1500`-cell case without a
memory-budget check), sparse LU's fill-in is the memory risk at SPE3 scale and CPR is not: that,
and CPR's 3x and 18x speed in wasm at the two sizes, is why `auto` switches to it above 512 rows. Where the
crossover sits between 144 and 882 rows was not measured.

What it says: **the linear solve is no longer what limits SPE5 or SPE3 size.** With CPR the solve
is 2–12% of assembly, so the per-cell flash (the #45 cost record) is the cost to work on next.

Reproduce:

```bash
cargo test --release --manifest-path src/lib/ressim/Cargo.toml comp_linear_cost -- --ignored --nocapture
RESSIM_COMP_LINEAR_ROUTE=fgmres-cpr bash scripts/validate-compositional.sh thermo
RESSIM_COMP_LINEAR_SHADOW_LOG=1 cargo test --manifest-path src/lib/ressim/Cargo.toml comp_ -- --nocapture --test-threads=1 | grep comp-linear-shadow
```

The wasm column ran the same test compiled for `wasm32-wasip1` under Node 24's `node:wasi`. The
crate's test target does not build for wasm32 as committed — FIM tests reference the native-only
`trace_sink`, `capture` and `flow_lifecycle` modules — so it was built from a copy with those
module gates lifted and `compositional/` byte-identical; one route per run via
`RESSIM_COMP_LINEAR_COST_ROUTE`.

### #45 — up to ten components and the SPE5 fluid (2026-10-23)

`MAX_COMPONENTS = 10`, the SPE5 fluid pinned from `Spe5FluidSystem.hpp`, temperature per fluid,
and the SPE5 oracle in the C0 fixture: §1 and §3a. Implemented in `f6318a3`.

**Cost of the dense per-cell kernels**, measured on `f6318a3` (clean tree), release, AMD EPYC
3251, one thread:

```bash
cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib comp_cost_ -- --ignored --nocapture
```

| Case | Flash (cold) µs | Flash derivatives µs | Cell accumulation µs | Face flux µs |
| --- | ---: | ---: | ---: | ---: |
| N=2 binary, 100 bar | 117 | 3.4 | 121 | 194 |
| N=3 ternary, 130 bar | 111 | 4.7 | 118 | 207 |
| N=6 SPE5 oil, 130 bar | 76 | 12.7 | 90 | 179 |
| N=10 timing fluid, 130 bar | 128 | 33.8 | 164 | 329 |

All four states are two-phase. Two runs agreed to within 5% except the N=6 accumulation and face
columns (98/223 µs in the first run). The N=10 row uses a timing-only fluid, SPE5 plus four
pseudo-components averaged from neighbours (`compositional/cost_tests.rs`); it is not validated
physics and is not pinned.

What it says: **the flash dominates and scales with its iteration count, not with N.** The cold
flash is a stability test plus substitution, and SPE5 at 130 bar converges in fewer iterations
than the ternary does. The derivatives, which are the dense `N x N` and `N x 2N` part, grow
roughly as N² (3.4 → 33.8 µs from N=2 to N=10), and at N=10 they are still a fifth of the
cell cost. A full N=10 cell accumulation costs 1.4× the ternary's and a face 1.6×. The dense
per-cell Jacobian is therefore not what limits SPE5 or a lumped SPE3; the flash iteration count
and the global linear solve (#49) are.

Until #263 the face kernel flashed both of its cells, and the face column above includes those two
flashes. `comp_cost_per_cell_kernels_by_component_count` now times the face alone.

**Found along the way** (details in §3a): a molar-density test invariant that heavy oils break,
a trace-condensate surface flash ResSim could not converge (fixed by #75),
and a 1e-8 derivative agreement near SPE5's critical region that neither side can be preferred
on.

### Adapter acceptance against the FIM model/solver boundary (2026-09-19)

[`FIM_MODEL_SOLVER_BOUNDARY_2026-09-18.md`](FIM_MODEL_SOLVER_BOUNDARY_2026-09-18.md) publishes a
contract a second fluid model may consume, and explicitly declines to review any adapter built on
it: "that review is owned by the model that introduces it, together with its own validation
evidence." This is that review. **Accepted**, against `ea14fe9`.

**The contract's seven operations are all present and in the required order** in
`compositional::timestep::CompositionalRun::step`: snapshot/initial iterate (the accepted state,
passed by shared reference), assemble (`assemble_at`), apply and validate the trial update
(`apply_step` with `fraction_to_boundary` for domain admissibility), evaluate the accepted
candidate, return an accepted evaluation or a rejected-attempt report, commit, then advance time
and controller memory.

**Rollback is structural, and enforced by the type system rather than by a test.** `solve_newton`
takes the accepted state by *shared* reference and returns an owned candidate, so a failed attempt
cannot mutate accepted state — it never holds a mutable reference to it. This is stronger than the
contract requires, and stronger than the black-oil path, which the boundary document describes as
still constructing `FimState` and writing back directly. Every ledger advance — clock,
`cumulative_source_moles`, `cumulative_well_moles`, accepted evaluations — is inside the single `Ok` arm.

**The two rules the boundary document singles out are tested.** Cached phase state cannot leak
across a commit (the accepted state's evaluations are replaced only together with the state, #263, #284;
`comp_rollback_accepted_flashes_belong_to_the_accepted_state`), and a corrupted commit is refused
(`comp_state_commit_rejects_an_inadmissible_state`).

**One gap was found and closed.** The rejected-attempt no-trace property was asserted for accepted
state, clock and `cumulative_source_moles` but not for `cumulative_well_moles`, and both tests
exercising a non-succeeding step passed an empty well slice — so no rejected attempt was tested
with a well connected. The contract names well state and per-connection unknowns in its snapshot
list. Closed by `ea14fe9`, which adds the assertion and a second test seeding a non-zero ledger
first (a well-less fixture cannot distinguish "not written" from "nothing to write"). Verified by
mutation: a well-ledger bump injected into the `Err` arm fails the new test and passes the old one.

**Reuse is one seam, deliberately.** The adapter consumes exactly one published interface —
`FimLinearBlockLayout`, via `CompositionalLayout::to_linear_block_layout` — and re-derives the
rest, including a dense direct linear solve in place of `solve_linearized_system`. That is the
documented C10 decision, not an oversight, and §6 item 4 carries the deferral together with the
report-contract precondition its landing must satisfy.

**What this acceptance does not cover.** The boundary document's five *admission tests* govern
extracting **black-oil** orchestration behind the contract. That extraction has not happened —
orchestration still constructs `FimState` and invokes black-oil Newton directly — and remains open
as issue #22. A compositional adapter existing does not discharge it, and this record makes no
claim about it.


### C12 — against an independent simulator (COMPLETE; milestone DECLARED)

**`NATIVE-COMPOSITIONAL-READY` is declared, 2026-09-18**, with one residual stated below rather
than hidden.

> **RETRACTED 2026-09-18.** An earlier revision of this record reported a **1.29× producer
> connection-rate defect** on a two-phase cell as C12's largest disagreement. **There is no such
> defect.** It was an artifact of comparing ResSim's *instantaneous* rate against a
> *backward-Euler* step, compounded by comparing ResSim's converged answer against a reference that
> takes one step per report interval and is nowhere near converged. At matched resolution the two
> agree to **0.004 bar**. The investigation, the term-by-term register and the rules that follow
> are in [`COMPOSITIONAL_C12_FORENSICS.md`](COMPOSITIONAL_C12_FORENSICS.md).

**At matched temporal resolution, ResSim and `flowexp_comp` are the same model.** That is the
headline result, and it was hidden for several revisions behind a comparison that was measuring
resolution rather than physics:

| observable | agreement | fixture |
| --- | --- | --- |
| trajectory, twenty days, two-phase throughout | **0.0074 bar** | BHP depletion |
| trajectory over a full displacement | **0.0074 bar** | 1D skin variant |
| cumulative **injection** | **0.0014%** | 1D skin variant |
| cumulative **production**, per component | **0.041%** total, 0.088% worst | BHP depletion |
| overall composition under phase change | **7.5e-5** | BHP depletion |
| surface-rate conversion on a **mixture** | **8e-6** vs OPM's own flash | mixture injection |
| flash along an external trajectory, 140 states | **1.31e-7** saturation, **5.55e-8** composition | 1D displacement |

The plan's 1% cumulative target is met with room to spare on both directions of flow, and the
per-observable bands are frozen in §5.

#### The residual this milestone is declared with

**ResSim's surface-rate control on a mixture is validated as a *conversion* but not end to end
against a simulator.** The conversion is externally validated to 8e-6 — ResSim and OPM's own
PTFlash agree to five figures on how many moles 2000 sm³/day of a 0.5 CO₂ / 0.3 C₁ / 0.2 C₁₀ stream
is. What cannot be checked is the control loop around it, because **no rate-controlled fixture in
`flowexp_comp` converges in the timestep**: the ORAT producer and the mixture injector both fail the
convergence census, and both BHP-controlled fixtures pass it.

*Why declaring anyway is defensible.* The untested remainder is the algebra that turns a validated
conversion into a BHP — a scalar root-find on a monotone function — and it is unit-tested
(`comp_well_surface_rate_*`, `comp_well_molar_rate_control_hits_its_target`,
`comp_well_a_binding_bhp_limit_overrides_the_rate_target`). Both quantities it composes are
externally validated: the conversion to 8e-6, and the connection law to 0.0074 bar on two
independent fixtures. The gap is not an unmeasured physical assumption; it is one untested
composition of two measured pieces.

*What would close it.* A compositional oracle whose rate-controlled wells converge in the timestep.
That is an upstream matter — see [`COMPOSITIONAL_C12_FORENSICS.md`](COMPOSITIONAL_C12_FORENSICS.md)
§5, which records what has been ruled out so the mechanism hunt does not restart from scratch.

*What it does not excuse.* C13 must not treat a surface **rate** as validated end to end when it
reports one, and must name what it means by surface gas rather than inherit Li's pressure-blind
label (`comp_reference_surface_phase_label_is_pressure_blind`).

Everything else C12 asks for is done: the thermodynamic comparison, the transport comparison, the
timestep refinement, the grid refinement against a reference re-solved on each grid, and a second
fixture covering phase appearance and the surface separation.

```text
C-task:                C12
Start / final commit:  f73468d / this commit
Oracle:                OPM flowexp_comp, built from release/2026.04/final (section 3b), running
                       OPM/opm-tests compositional/1D_COMP.DATA - a five-cell 1D CO2 flood in
                       CO2/methane/decane, which is ResSim's own V1 fluid, plus the same deck
                       refined to 10, 20 and 40 cells over the same 300 m
Fixtures:              opm/compositional/1d_comp/reference.json          (the deck's own grid)
                       opm/compositional/1d_comp/refined/n0{10,20,40}/   (the refinement ladder)
                       opm/compositional/1d_comp/skin/reference.json     (skin 60, well-conditioned)
                       opm/compositional/depletion/reference.json        (single-cell, ORAT)
                       opm/compositional/depletion/bhp/reference.json    (single-cell, BHP)
                       opm/compositional/injection/reference.json        (mixture rate control)
                       opm/compositional/reference_convergence.json      (the convergence census)
                       regenerated by run-1d-comp.sh, run-refinement.sh, run-depletion.sh,
                       run-injection.sh and check-reference-convergence.sh; refine_deck.py asserts
                       on every keyword it rewrites, so a change to the source deck fails there
                       rather than quietly producing a different case
Gates:                 bash scripts/validate-compositional.sh records     (trajectory records vs
                                                                           committed fixtures and
                                                                           the shared scorecard;
                                                                           no flowexp_comp)
                       bash scripts/validate-compositional.sh reference   (fixtures reproduce;
                                                                           then the same records)
                       bash scripts/validate-compositional.sh update-scorecard
                                                                          (re-baseline those records,
                                                                           committed tree only)
                       bash scripts/validate-compositional.sh all         (10 comp_reference_*
                                                                           + 3 comp_skin_*
                                                                           + 9 comp_depletion_*
                                                                           + 1 comp_injection_*
                                                                           + 1 comp_matched_*
                                                                           + 3 comp_oracle_*)
                       bash scripts/validate-compositional.sh refinement  (3 comp_refinement_*,
                                                                           release, ~3 min)
Tests created:         10 comp_reference_*, 3 comp_skin_*, 9 comp_depletion_*,
                       1 comp_injection_*, 1 comp_matched_*, 3 comp_oracle_*,
                       3 comp_refinement_*
Milestone:             NATIVE-COMPOSITIONAL-READY, DECLARED 2026-09-18 on this commit, with the
                       residual above stated in the declaration
```

#### What is compared

**Thermodynamics along the reference's own trajectory.** For every cell at every report step, the
reference's `(p, z)` is flashed by ResSim and the phase state, saturation and both phase
compositions are compared. 140 states, from the initial two-phase mixture through breakthrough to
essentially pure CO2. The fluid data was entered independently in the deck, the EOS and flash are a
different implementation in a different language, and nothing was tuned. Phase state agrees on all
140; worst saturation error 1.31e-7, worst composition error 5.55e-8 — both at the reference's
single-precision output resolution, so the two agree to the limit of what the fixture can express.

**ResSim's own trajectory.** ResSim builds the deck's case itself — transmissibility from DX/DY/DZ
and PERM, a Peaceman well index, the SGOF table, both wells with their deck controls — and advances
to the reference's own report times. This exercises upwinding, the well connection law and its
controls, the Newton lifecycle and the timestep controller against a simulator sharing none of that
code.

#### Measured, on the deck's own five-cell grid

```text
final state             0.003 bar   both simulators settled, 20.11 d
developed displacement  3.708 bar   from 2 d on; cell 3 at 14.11 d
startup transient       3.970 bar   cell 0 at 0.35 d
CO2 front               0.1327      in z_CO2, cell 4 at 17.11 d
cumulative injection    1.10%       FGIT at 20.11 d - see "not met" below
Replay: cargo test --manifest-path src/lib/ressim/Cargo.toml --lib -- \
          comp_reference_transport_trajectory_tracks_opm \
          comp_reference_cumulative_injection_tracks_opm --nocapture
```

Both tests print these numbers, so the frozen bands can be rechecked rather than trusted.

**These are ResSim converged against a reference that is not.** The reference takes one
backward-Euler step per report interval (31 timesteps for 28 report steps on this deck), so the
numbers above are a temporal-resolution gap on top of whatever model difference exists. At matched
resolution the same comparison on the skin variant gives **0.0074 bar** and **0.0014%**. See
`comp_matched_1d_trajectory_agrees_with_opm` and the
[forensics](COMPOSITIONAL_C12_FORENSICS.md).

#### Refinement

Timestep first, because a spatial claim is confounded without it. Ten cells, sub-step halved four
times:

```text
sub-step/d   final p/bar   worst p/bar   CO2 in place   cumulative
    0.1000         0.031         4.325         0.014%       2.234%
    0.0500         0.031         4.585         0.014%       2.581%
    0.0250         0.031         4.723         0.014%       2.781%
    0.0125         0.031         4.834         0.014%       2.883%
```

The settled state and the CO2 in place do not move with the sub-step at all. The transient and the
cumulative do, and they converge at first order — successive changes 0.347, 0.200, 0.102 on the
cumulative — which is what backward Euler gives. **0.05 d, the sub-step the comparison uses, is on
the converged part of that curve**, so the disagreement reported above is not the timestep
controller.

Then the grid, each reference re-solved on its own grid, at that sub-step:

```text
cells   final p/bar   worst p/bar   CO2 in place   cumulative
    5         0.003         3.970         0.002%       1.098%
   10         0.031         4.585         0.014%       2.581%
   20         0.028         5.654         0.018%       4.223%
   40         0.024         6.448         0.016%       5.122%
Replay: bash scripts/validate-compositional.sh refinement
```

**The settled pressure field agrees to 0.03 bar and the CO2 the grid holds to 0.02%, at every
resolution, with no drift.** Two independent implementations of compositional transport put the
same material in the same places. The worst pointwise pressure difference grows slightly with
refinement, which is expected: a finer grid resolves a sharper front, and a sharper front turns a
small difference in arrival time into a larger pointwise difference.

#### The cumulative target is not met, and this is why

Cumulative injection compared through `FGIT` disagrees by 1.10% on the deck's own grid and 5.12% at
forty cells, growing monotonically with refinement. The plan's target is 1%. **It is not met.**

The reason is the conditioning of the observable, and it is measured rather than asserted:

```text
cells   drawdown/bar   late p0 agreement/bar   amplified   measured cumulative
    5          2.027                   0.123       6.08%                1.098%
   10          1.563                   0.105       6.71%                2.581%
   20          1.309                   0.099       7.58%                4.223%
   40          1.150                   0.099       8.57%                5.122%
```

Late in this case the injector sits on its 150 bar limit against a cell at about 149 bar, so the
drawdown driving it is around one bar — and it *falls* as the grid is refined, because a smaller
injection cell fills closer to the BHP. An injector on its limit has `q = WI · λ · (BHP − p)`, so a
pressure disagreement of `dp` is a **relative** rate disagreement of `dp / (BHP − p)`. The rate
observable amplifies the pressure observable by about a hundred, and the amplification grows under
refinement.

The injection cell's pressure agrees to about 0.1 bar over the second half of the run, where most
of the cumulative accrues. Divided by the drawdown, that is 6.1% at five cells and 8.6% at forty —
and the measured cumulative disagreement sits below that bound at every resolution while growing in
step with it. The two observables are consistent. Bringing the cumulative under 1% on this case
would need the state to agree to better than 0.01 bar; it already agrees to 0.03 bar on the settled
field and 0.02% on the CO2 the grid holds.

**Two things this is not**, both checked rather than assumed:

* **Not the surface-volume conversion.** `FGIT` is a surface volume, and ResSim's surface flash has
  a known limitation at 1 bar (`comp_reference_surface_phase_label_is_pressure_blind`), so that was
  the first suspect. Checked directly: ResSim's connection law applied to the reference's *own*
  final cell pressure reproduces the reference's `FGIR` to **0.4%**, through that same conversion.
  A fixed conversion error also cannot produce a grid-dependent relative error, which this is.
* **Not the transport.** CO2 held by the grid agrees to better than 0.02% at every resolution,
  conversion-free. After breakthrough the injected CO2 passes straight through, so throughput is
  invisible in the in-place amount — which is why both observables are needed and neither
  substitutes for the other.

**What would make this a meaningful discriminator:** a case whose injector is not near shut-in, so
the cumulative is not a small difference of large numbers. `1D_COMP` is not that case. Until such a
case is run, the plan's cumulative acceptance target is unmet on the only external trajectory
available here, and `NATIVE-COMPOSITIONAL-READY` is not declared.

#### The skin variant: a case that can test the cumulative target

The section above shows the plain deck cannot. `COMPDAT` item 11 is the connection skin, and at 60
the drawdowns become 10 bar on the injector and 34 on the producer instead of 2 and 5. Nothing else
changes — same grid, same fluid, same controls, same report times — so the two cases differ in
exactly one number.

```text
                         plain deck      skin 60
injector drawdown            2.03 bar     10.35 bar
producer drawdown            5.20 bar     33.88 bar
settled pressure field      0.003 bar      2.09 bar
cumulative injection         1.10%         0.858%      <- the plan's target is 1%
CO2 front                    0.133         0.037
Replay: cargo test --manifest-path src/lib/ressim/Cargo.toml --lib -- comp_skin_ --nocapture
```

**The two cases trade one error for the other**, which is what a conditioning argument predicts and
is the reason both are kept. On the plain deck the wells are so much more conductive than the
reservoir that the cell pressures are effectively pinned to the BHPs: the field agrees to 0.003 bar
and the rate is what floats. With the resistance at the well the rate is what the well pins and the
pressure field floats. Neither case is more accurate than the other; they measure different things,
and running only the first is what made the cumulative look like a model failure.

Both wells are BHP-controlled from the first step in the skin variant, so nothing in it depends on
a rate/BHP handover either. `comp_skin_variant_moves_the_drawdown_to_the_well` asserts both of
those premises, so the section cannot quietly stop being about a better-conditioned case.

The conversion is sound here: the injected stream is pure CO2, for which ResSim's surface volume
and OPM's agree to about 0.01%. The 3.8% metering discrepancy recorded below is a **mixture**
finding and does not touch this.

#### The second fixture: a phase-changing single-cell depletion

The plan asks C12 to freeze several matched fixtures, not one. `1D_COMP` is a displacement; nothing
in it takes a cell down through its own saturation pressure, and nothing in it compares a **surface**
quantity against the reference at all. `opm/compositional/depletion/` fills both gaps: one cell,
single-phase liquid at 150 bar, produced at a fixed surface **oil** rate until gas appears. Rate
control is deliberate — with the withdrawal imposed identically on both sides the comparison is of
the pressure path and the phase-appearance point, and it does not inherit the conditioning problem
above.

**The reference run aborts, and that is a finding.** `flowexp_comp` depletes the cell cleanly to
111.55 bar single phase, produces one report step at 109.10 bar with gas just appeared
(`Sg = 0.0036`), and then its own Rachford–Rice stops converging. Every two-phase flash method it
offers — `ssi`, `newton`, `ssi-newton` — fails the same way, and halving the rate only moves where.
ResSim runs the same case past that point without difficulty; its stability test and extended
(negative) Rachford–Rice window exist precisely for near-boundary states. The fixture is therefore
seven report steps, and `run-depletion.sh` checks the step **count** rather than the exit status, so
an expected abort cannot be mistaken for a real failure.

What it establishes:

* **The surface gas/oil ratio agrees to 1.4e-8.** While the cell is single phase its produced stream
  has the deck's exact `z = [0.1, 0.3, 0.6]`, and the reference reports it as `FOPR = 30` sm³/day
  and `FGPR = 2225.39185` sm³/day — a ratio ResSim can be asked for directly. This is the head-to-head
  surface-flash comparison the 1D case could not make.
* **Phase appearance agrees at all seven steps**, including the bracketing pair at 111.55 and
  109.10 bar.

And what it opens — which turned out not to be a ResSim finding at all:

**The oracle's own surface metering is self-inconsistent by 3.8%.** The depletion pressure paths
separate at 0.23 bar/day, and material balance says why: ResSim needs 236 926 mol/day to make the
deck's 30 sm³/day of surface oil, while the reference withdrew 227 437–228 475 mol/day, constant to
0.5% across the run.

The inference needs nothing about how the reference meters anything — while the cell is single
phase its composition cannot change, so its moles are `PV · c(p)`. What matters is not `c` but the
**difference** in `c` between consecutive reported pressures: `Δc` is about 0.4% of `c` here, so
agreeing on `c` at the 0.1% level would still permit a 25% difference in `Δc` and the inference
would be worthless. The `eos_depletion_*` states added to the C0 fixture are OPM's own
`ParameterCache::molarVolume` at each of the reference's own reported pressures, and the test
compares those differences directly: **0.069%**. The accumulation term is not what differs.

So the reference really did withdraw about 227 900 mol/day. **Then ask OPM what 30 sm³/day of
surface oil is.** `ternary_stcond_depletion`, added to the C0 fixture for this, is OPM's own
PTFlash on that exact stream at the deck's `STCOND 15.0 1.0`: two-phase, `L = 0.60666`, liquid
molar volume 2.0902e-4 m³/mol, so a mole of feed yields 1.2681e-4 m³ of surface oil and 30 m³ needs
**236 582 mol**.

```text
30 sm3/day of surface oil is:
   236 926 mol/day by ResSim's surface flash
   236 582 mol/day by OPM's own PTFlash at STCOND        <- 0.15% from ResSim
   227 888 mol/day by flowexp_comp's own trajectory      <- 3.8% from OPM's own flash
Replay: cargo test --manifest-path src/lib/ressim/Cargo.toml --lib -- \
          comp_depletion_reference_withdrawal_disagrees_with_its_own_flash --nocapture
```

Two artefacts of the same simulator disagree with each other, and ResSim agrees with the one that
is a flash — to 0.15%, which is the residue of OPM's hard-coded `ThreeComponentFluidSystem`
carrying rounder critical constants than the deck. Ruled out along the way: the pore volume (`PV`
cancels between consecutive steps and the implied withdrawal is constant to 0.5%), the timestep
(ResSim's path moves 0.001 bar over a 16-fold sub-step change), the **accumulation term** (0.069%
on `Δc`, the quantity that actually matters), and both surface flashes (0.15% on the absolute
volume, 1.4e-8 on the ratio).

**The mechanism has not been found**, and `flowexp_comp`'s source was read looking for it.
`CompWell::updateSurfaceCondition_` flashes the stream at the deck's `STCOND` — SSI at 1e-6, which
is not the cause, since the split is identical to nine digits at 1e-10 — takes the surface
saturations from `L` and the two compressibility factors, and builds the well's component **mass**
rates as `total_rate · density · massFraction`. The connection rates are mass rates too, and the
wellbore storage term is over a hard-coded 0.0216 m³, which is three moles. That chain is
internally consistent and reproduces the reported gas/oil ratio exactly. Where the moles go is
still open.

**What it costs C12:** no surface-metered cumulative on a *mixture* can be held to the plan's 1%
against this oracle. The 1D case is unaffected — its injected stream is pure CO2, for which the two
agree to about 0.01% — so the conditioning explanation above still stands on its own.

The pressure-path test's band is this consequence rather than an independent tolerance, and it is
bounded **below** as well as above, so reconciling the metering fails the test instead of passing
silently.

**Adding the surface states to the C0 fixture cost nothing.** `ternary_stcond_depletion` and
`ternary_stcond_1dcomp` are two orders of magnitude below any other pressure in it — a separation
is a flash at 1 bar and nothing else in the fixture is — and they passed every existing C0/C3/C5
comparison unchanged, with no widened tolerance. The surface flash was simply never checked against
an external reference before.

#### The BHP depletion: model equivalence at matched resolution

The rate-controlled depletion cannot settle a trajectory comparison, because the reference's own
rate control does not converge (below). The same cell against an **80 bar BHP** removes that: the
rate is set by the physics, nothing goes through a surface volume, and the reference runs to
completion instead of aborting one step after gas appears.

**The reference takes one backward-Euler step per report interval** — 20 timesteps for 20 report
steps — over a transient in which the production rate falls by an order of magnitude. Run ResSim at
the same resolution and the two agree to **0.0074 bar over twenty days**, with the gas saturation
to 1.8e-4 and the overall composition to 7.5e-5:

```text
                             day 1      day 2      day 3      day 5
reference (1 step/day)     99.2390    91.7889    87.3751    82.9484
ResSim    (1 step/day)     99.2391    91.7794    87.3694    82.9538
ResSim    (0.05 d)         95.3200    88.3419    84.6855    81.5081   <- converged, and further away
Replay: cargo test --manifest-path src/lib/ressim/Cargo.toml --lib -- comp_depletion_bhp_ --nocapture
```

Refining ResSim moves it **away** from the reference, which is exactly what should happen when one
side is converged and the other is not. Forcing the reference to sub-step confirms it converges to
the same place:

```text
reference at 1.0000 d:  p(1) = 99.2390        ResSim at 0.050000 d:  p(1) = 95.3200
          at 0.0500 d:         95.3159                  at 0.012500 d:         95.0278
          at 0.0100 d:         95.0018                  at 0.003125 d:         94.9493
```

One cell, BHP control, two phase throughout — so the flash, the relative permeability, the
connection law and the accumulation are all live and all agreeing. **This is C12's strongest
model-equivalence result.** The 1D displacement gives the same answer: matched, the skin variant
agrees to 0.0074 bar and 0.0014% on cumulative injection.

The composition carries it too. Once the cell is two phase, gas is produced preferentially, so `z`
moves away from `[0.1, 0.3, 0.6]` — the reference takes methane to 0.29557 and decane to 0.60516
over twenty days, and ResSim follows to 7.5e-5. Nothing else in C12 tests a composition changing
through phase behaviour rather than through a flood.

##### What was retracted here, and why it matters

This section previously reported a **1.29× producer connection-rate defect**. Every term of
`q = WI · Σ_P (kr_P/μ_P) · Δp · c_P` had been checked and each one agreed; the product did not.
**That combination means the comparison is wrong, not the terms**, and it is where the
investigation should have started. It did not, and the finding stood through two commits.

The full account — the two methodological errors, the settled term-by-term register (each row now
from the reference's own code or output rather than a reimplementation), the experiment register
with what each result does *not* rule out, and the rules that follow — is in
[`COMPOSITIONAL_C12_FORENSICS.md`](COMPOSITIONAL_C12_FORENSICS.md). It exists so that the ruled-out
list is not re-tested.

#### The reference's rate control does not converge

The ORAT variant of the same cell is where the remaining blocker lives. Given the deck's 30 sm³/day
of surface oil, the two simulators withdraw different amounts — and the reference's amount depends
on its timestep, without settling:

```text
reference TSTEP   implied withdrawal   vs ResSim's 236 926 mol/day
  1.0000 d             227 888                  ours/theirs 1.0397
  0.0500 d             231 373                              1.0240
  0.0100 d             244 887                              0.9675
  0.0025 d             269 638                              0.8787
```

ResSim's value is timestep-independent and is what **OPM's own PTFlash** says 30 sm³/day of surface
oil is (236 582, a 0.15% difference attributable to the hard-coded `ThreeComponentFluidSystem`'s
rounder critical constants). The reference's simulator agrees with neither, and has no settled value
to calibrate against.

**That mechanism has since been refuted.** Reducing `wellbore_volume_` a millionfold in a local
build changes the trajectory by hundredths of a bar and leaves the divergence intact. Tightening
the wellbore flash from 1e-6 to 1e-9 does not fix it either — the reference aborts partway. The
failure is a **threshold** rather than smooth `1/dt` growth, and it affects rate-controlled wells
in **both** directions while leaving BHP-controlled ones converging. See
[`COMPOSITIONAL_C12_FORENSICS.md`](COMPOSITIONAL_C12_FORENSICS.md) E7 and E8.

This supersedes the "3.8% surface metering" finding recorded earlier, which was this divergence
sampled at the one timestep the committed fixture happens to use.

#### Three defects the comparison found, that no unit test could have

**1. Wells were applied as an explicitly evaluated source.** A BHP well is strong negative feedback
— as a cell pressurizes, injection into it must fall — and a source held fixed over a step has no
feedback at all. Cell 0 reached 238 bar against a 150 bar injector and then oscillated by ±60 bar
between report times. Every well unit test imposes its own source, so every one of them passed.
Wells are now unknowns of the assembly: `assemble` takes them, contributes their residual and
Jacobian, and reports their rates through the Newton and timestep lifecycle.

**2. The injector used the injected stream's own mobility.** OPM's `StandardWell` uses the
perforation **cell's** total mobility, and while that cell is still unswept, pure supercritical CO2
is about four times more mobile than the mixture it is displacing. This is a **code-reading** fact
about `CompWell::calculateSingleConnectionRate`'s injecting branch, and the law change stands on
that. The 27% figure quoted alongside it was measured across mismatched timesteps and should not be
relied on — see the [forensics](COMPOSITIONAL_C12_FORENSICS.md). The connection law was changed
to OPM's; `docs/COMPOSITIONAL_WELL_DESIGN.md` records the old rule, why it was defensible, and why
it is wrong. This was only visible because the refinement study forced a look at where the
cumulative discrepancy accrued in time — at the final state the perforation cell is pure CO2 and
the two laws agree to 0.4%, so a steady-state check would have cleared it.

**3. `COMPDAT` item 9 is a DIAMETER.** The driver read `0.0151` as the wellbore radius. The error
enters through `ln(r_eq / r_w)`, so it does not divide out with cell size: the well index came out
12% high at 10 cells and 15% high at 40, and the discrepancy *grew* under grid refinement. This is
a deck-semantics defect in the C12 driver, not in the engine, but it was indistinguishable from an
engine defect until it was found.

A fourth, smaller one: the reference's `TIME` vector is single precision, so the report time that
should be 0.11 arrives as 0.10999999940. The driver's well-opening tolerance of 1e-12 said the
wells were still shut at the moment they should have opened, and they stayed shut for a whole
sub-step. It showed up as a cumulative error that *grew* as the sub-step was refined — the
signature of a fixed amount of missing time being resolved away rather than of a converging
discretisation.

#### Driver decisions that mattered

```text
* the deck declares its wells AFTER four TSTEPs, so nothing flows for the first 0.11 days.
  Opening them at t = 0 put ResSim a whole displacement ahead before the comparison started
* the injector is SURFACE-RATE limited, not pure BHP. WBHP:INJ reads 135.29 bar at the first
  reported time and only later sits at 150. Pure BHP over-injects early - 22 bar of disagreement
* the surface rate targets SurfacePhase::Total, not Vapour, because Li's labelling is
  pressure-blind and calls surface CO2 a liquid. Asserted by
  comp_reference_surface_phase_label_is_pressure_blind; C13's reporting must name what it means
  by surface gas rather than inherit this label
* Newton tolerance 1e-7 rather than the default 1e-8. Late in the displacement methane and decane
  sit at ~1e-5 of a cell's inventory and C8's per-component scaling divides their balances by
  those tiny inventories; the solve reaches 1.8e-8 and stalls, bounded by the flash's own 1e-11
  equilibrium tolerance. A property of this case, not a default worth changing
* the deck's fluid is NOT the pinned fluid - it carries more precise critical properties than
  OPM's hard-coded ThreeComponentFluidSystem. The specification is built from THE DECK'S numbers,
  and a test asserts the two still differ so the comparison cannot quietly stop being independent
* OIL_DEN, GAS_DEN, OIL_VISC, GAS_VISC, FPR and every block summary vector come back identically
  zero from this simulator. The extractor prints a note for any such vector, so a column of zeros
  is never read as agreement
```

#### Remaining for C12

```text
* ResSim's SURFACE-RATE CONTROL ON A MIXTURE is validated as a CONVERSION (8e-6 against OPM's own
  flash, on opm/compositional/injection/) but not END TO END against a simulator, because no
  rate-controlled fixture in flowexp_comp converges in the timestep - the ORAT producer and the
  mixture injector both fail the convergence census, and both BHP-controlled fixtures pass. The
  untested remainder is the algebra that turns a validated conversion into a BHP, and it is
  unit-tested. Closing it needs a rate-controlled oracle that converges
* a published benchmark. The plan lists this as an optional later expansion (C12 item 4) and it
  is not a blocker, but the five fixtures here share one fluid
```

**No longer blocking:** the plan's cumulative production-total acceptance is met on the **BHP**
depletion at 0.041%, conversion-free and against a converging reference, so the ORAT fixture is a
recorded oracle limitation rather than an acceptance oracle. It keeps its place for what it does
referee: the surface separation, to 1.4e-8, and the phase appearance.

The per-observable bands frozen above are for **this** case at **this** resolution, and the tests
that carry them print their measurements so they can be rechecked rather than trusted.

### #47 — structured grids, gravity and multi-layer completions (2026-10-29)

`CompositionalCase` now accepts a `grid.box_grid` of `nx × ny × nz` with per-layer `dz`, `kx`, `ky`
and `kz`, a top depth and an optional initial pressure gradient. The uniform 1-D column remains the
`box_grid = None` path and is unchanged, byte for byte: the existing 1-D tests and the
`comp_api_the_uniform_column_geometry_is_unchanged` face/volume check still pin it.

What the structured path adds:

```text
* TPFA faces in all three directions. x and y faces are horizontal; z faces use the harmonic mean
  of the two half-cell transmissibilities and carry `Gravity::between` only when gravity is on.
* Per-layer thickness and directional permeability. Layer vectors are empty (use the grid
  fallback) or exactly nz long; they are never broadcast from one value, so a silent kz = kx
  default cannot happen.
* A vertical-equilibrium initialization in the form SPE3's water-free EQUIL reduces to: the
  caller supplies the datum pressure (`initial_pressure_bar` at `top_depth_m`) and the hydrostatic
  gradient. `comp_api_the_initial_pressure_gradient_is_applied_per_layer` pins the per-layer
  depths, and `comp_api_a_hydrostatic_box_column_is_stationary` proves an analytic hydrostatic
  single-phase column steps and moves by less than 1e-8 bar. Contact and water-column logic is not
  part of this model.
* Multi-completion wells were already implemented in `wells.rs` with a shared BHP and a
  `head_offset_bar` per completion; the payload carries the same field. The API-level test
  `comp_api_a_multi_completion_well_carries_its_head_offsets` runs two completions and shows a
  1 bar head offset reducing production, alongside the pre-existing `comp_well_multiperf_*` tests.
```

**The external gate.** `opm/compositional/quarter_five_spot/` is a 5 × 5 × 1 areal CO2 flood run
through `flowexp_comp`, using ResSim's pinned ternary so the reference and the case solve one fluid.
Ten 0.1 d report intervals follow the deck's pre-well output-alignment interval. Compared through
the public `CompositionalCase` payload at the reference's own timesteps:

```text
worst pressure       0.0070 bar
worst gas saturation 2.8e-5
worst overall z      4.2e-5
cumulative injection 5.4e-12 relative
```

The fixture is regenerated and checked by
`bash tools/opm_compositional/run-quarter-five-spot.sh [--check]`, and the test is
`comp_reference_quarter_five_spot_matches_opm` in `reference_tests.rs`.

**Browser budget.** No new measurement was needed: #49's cost record already runs a 7 × 7 × 3
SPE5-size box and a 9 × 9 × 4 SPE3-size box with a pressure gradient, gravity on the vertical
faces and both wells on wasm. It reports 3.7 MB and 7.8 MB peak linear memory on CPR for those
sizes, both well inside the browser budget; the per-cell flash, not the grid payload, is the cost
to work on next. #52 remains blocked by #48 (rate-control cost), #50 (WAGR schedule contract) and
#22 (scorecard), not by #47.

### C11 — compositional wells

Design note written before the implementation, as the plan requires:
[`COMPOSITIONAL_WELL_DESIGN.md`](COMPOSITIONAL_WELL_DESIGN.md).

```text
C-task:                C11 (one completion; multiple completions are a separate commit)
Start / final commit:  d1ea1e4 / this commit
Provenance:            DERIVED FROM FIRST PRINCIPLES plus this repository's Peaceman geometry.
                       C11's named reference - OPM's CompWellModel and CompWellFlash.hpp -
                       lives in opm-simulators/flowexperimental/comp/, which Debian does not
                       package (plan correction 3). No OPM well header was read, so **no
                       claim of agreement with OPM's well model is made or gated**
Geometry reuse:        the geometric part of well_control.rs's productivity index, with total
                       mobility factored back out so one connection can carry two phases at
                       different mobilities. Same Darcy constant, same Peaceman form
Sign convention:       positive source = moles ENTERING the cell, matching C8's residual
Injection rule:        SUPERSEDED BY C12. As implemented here it was the injected stream's own
                       total mobility at connection conditions - a defensible modelling choice
                       that assumes the near-wellbore region is occupied by the injected fluid,
                       and one that avoids the failure the plan names (a phase evaluated at a
                       saturation belonging to a different fluid). C12 measured it against
                       flowexp_comp and it over-injects by about 4x while the perforation cell
                       is still unswept. The rule is now the perforation CELL'S total mobility,
                       which is OPM's law and which also cannot vanish, being a sum over the
                       phases present. See the C12 record and COMPOSITIONAL_WELL_DESIGN.md
Wellbore flash:        NOT required by this formulation, and the design note says why: a
                       single completion with a prescribed injection composition has no mixing
                       to resolve. A multi-completion well does, which is one reason that is a
                       separate commit rather than a loop
Controls:              BHP; total molar rate with a BHP limit; surface volumetric rate through
                       C5's single-stage flash. The last is explicitly NOT a reservoir rate and
                       not a black-oil RESV target
Tests created:         20 comp_well_*
Commands:              bash scripts/validate-compositional.sh all
                       bash scripts/validate-solver-coverage.sh all
Results:               233 comp_ tests pass; compositional gate green; solver coverage 38/38
Out of scope here:     multiple completions, crossflow, wellbore mixing and friction,
                       multisegment wells, separator trains beyond C5's single stage
Completed gate:        C11
Next permitted task:   C12 - which is BLOCKED (section 3b)
```

### C10 — linear solve, Newton and the timestep lifecycle

```text
C-task:                C10 (direct linear path; iterative adapter deferred)
Start / final commit:  095147e / this commit
Component/phase count: N=2 and N=3; two-phase and both single-phase regimes
Linear solve:          dense Gaussian elimination with partial pivoting, on the row-scaled
                       system. This is the plan's step 1 - the correction-quality oracle a
                       component-aware block-ILU/CPR adapter would be measured against. That
                       adapter is NOT implemented: its whole value is the comparison, and
                       building it before the oracle exists would invert the argument
Update policy:         fraction-to-boundary at 0.99, with ONE global scale factor. A per-cell
                       factor would change the Newton direction rather than its length, and
                       the Jacobian was computed for the direction. The bound includes the
                       dependent z_(N-1), whose direction is -sum(dz_k) and which has no
                       column to inspect. Nothing is clamped or renormalized after the step
Zero components:       a positive direction on an empty component is unconstrained, so an
                       absent component can be injected into existence. A materially negative
                       one is a named failure, not a clamp - it means that component's
                       residual was not what it should have been
Changed interfaces:    new `compositional::newton` and `compositional::timestep`.
                       `fluid::derivatives` fixed - see below
Tests created:         20 - comp_newton_* 10, comp_rollback_* 10, plus one C4 regression
Commands:              bash scripts/validate-compositional.sh all
                       bash scripts/validate-solver-coverage.sh all
Results:               203 comp_ tests pass; compositional gate green; solver coverage 38/38
Defect found by C10:   `fluid::derivatives` computed ln K as ln(y_i / x_i), which is 0/0 for an
                       exactly zero component - so a cell with an absent component produced a
                       NaN before any Newton step was taken. Equilibrium ratios now come from
                       the fugacity coefficients, which are the same number wherever both are
                       defined and are defined where the ratio is not. C4 gained a regression
                       test; the C3 flash was already correct, because it skips absent
                       components rather than dividing by them
Completed gate:        C10 (direct path)
Next permitted task:   C11, or C9's gravity subtask, or C10's iterative adapter
```

### C9 — component face flux and global assembly

```text
C-task:                C9 (gravity subtask NOT done - see below)
Start / final commit:  e1f4396 / this commit
Component/phase count: N=2 and N=3, AD instantiations through N=4; two-phase and both
                       single-phase upstream regimes
Source equation:       dphi   = p_i - p_j                                        [bar]
                       q_P    = geom_t (kr_P / mu_P)|upstream dphi               [m3/day]
                       flux_i = sum_P q_P c_P|upstream x_(P,i)|upstream          [mol/day]
                       geom_t is DARCY_METRIC_FACTOR * geometric_transmissibility, the same
                       quantity fim/flux.rs receives - reused, not re-derived
Upwind convention:     branch on the value of dphi, `dphi >= 0` selects the first cell, then
                       frozen for the whole Jacobian evaluation. Identical to fim/flux.rs
Changed interfaces:    new `compositional::flux` and `compositional::assembly`
Tests created:         24 - comp_flux_* 15, comp_assembly_* 9
Commands:              bash scripts/validate-compositional.sh all
                       bash scripts/validate-solver-coverage.sh all
Results:               183 comp_ tests pass; compositional gate green; solver coverage 38/38
Worst errors:          face Jacobian vs FD < 1e-4; assembled Jacobian vs an independent
                       numerical one < 1e-5 column-scaled; internal-face cancellation exact
Modelling assumption:  straight-line hydrocarbon relative permeability. Declared, not sourced.
                       See section 6, item 2 - this needs a decision before C12/C13
Gravity subtask:       DONE, in its own commit as the plan requires, and gated on a
                       single-phase hydrostatic equilibrium before any multiphase case. The
                       oracle is analytic - dp/dz = rho g - not a fixture. Head constant and
                       sign convention are fim/flux.rs::gravity_head_generic's, reproduced, so
                       the two models agree about which way is down. Off by default; V1 starts
                       at zero gravity
Still zero in V1:      hydrocarbon capillary pressure. Unequal phase pressures need a
                       separately derived equilibrium contract and cannot be enabled by
                       passing an old flag
Completed gate:        C9 (non-gravity)
Next permitted task:   C9 gravity subtask, or C10
```

### C8 — cell inventory, accumulation and scaling

```text
C-task:                C8
Start / final commit:  6f22cdb / this commit
Prerequisites:         THERMO-READY (C6), C7, FIM-COMPOSITIONAL-SEAM-READY - all satisfied
Component/phase count: N=2 and N=3, with AD instantiations through N=4; two-phase,
                       single-liquid and single-vapour regimes all covered by the test fixture
Source equation:       n_i = PV(p) (S_L cL x_i + S_V cV y_i)     [mol]
                       R_i = n_i(new) - n_i(previous) - dt source_i
                       PV(p) = PV_ref exp(c_rock (p - p_ref)), the existing sourced relation
Units:                 mol and mol/day throughout; dt in days; the pressure primary is bar, so
                       the Jacobian's pressure column is per bar and the conversion to the
                       EOS's pascals happens once, at the boundary
Changed interfaces:    new `compositional::accumulation`. Nothing existing changed
Tests created:         19 - comp_accumulation_* 12, comp_scaling_* 7
Commands:              bash scripts/validate-compositional.sh all
                       bash scripts/validate-solver-coverage.sh all
Results:               159 comp_ tests pass; compositional gate green; solver coverage 38/38
Worst errors:          inventory identity 1e-12; Jacobian vs FD < 1e-5; a stationary closed
                       cell is exactly zero, not approximately
Equation count:        N component balances against N primaries [p, z_0..z_(N-2)] - the
                       plan's "exactly as many independent equations as primaries", asserted
                       by comp_layout_has_as_many_equations_as_primaries
Scaling:               per-component row scales from the PREVIOUS accepted inventory, with a
                       floor at 1e-8 of the cell's total moles. Per-component rather than
                       cell-wide because a cell-wide scale lets a component holding 1e-4 of
                       the material stall at 20% error while reporting 1e-5; referenced to the
                       previous state because a scale that moved with the iterate would let a
                       step converge by shrinking its own denominator
Completed gate:        C8
Next permitted task:   C9
```

### C7 — component layout, state and the geometry boundary

```text
C-task:                C7
Start / final commit:  26bb4b1 / this commit
Component/phase count: N=2 and N=3 production layouts, plus a layout-only N=4 case
Consumed from F7:      FimLinearBlockLayout (fim/linear/mod.rs) as the shared linear metadata,
                       and fim::layout::CellPrimary::Pressure's local index as the CPR
                       pressure-column convention. Neither is re-derived
Changed interfaces:    new private module `compositional` with `layout` and `state`. The
                       black-oil CELL_BLOCK_SIZE, offsets and layout are untouched, and a test
                       asserts it
Tests created:         30 - comp_layout_* 12, comp_state_* 18
Commands:              bash scripts/validate-compositional.sh all
                       bash scripts/validate-solver-coverage.sh all
Results:               140 comp_ tests pass; compositional gate green; solver coverage 38/38;
                       fmt clean; wasm32 compiles; no new build warnings
Design decisions:      - a cell stores p and z_0..z_(N-2); the dependent component is derived,
                         never stored, so sum z = 1 cannot be broken by an update
                       - accepted state and Newton trial are separate types and the only route
                         between them is commit(), so "a rejected step changed nothing" is a
                         property rather than a claim
                       - the flash cache keys on exact bit patterns plus the state version, so
                         a commit invalidates everything without walking the cache
                       - RockView borrows the pore-volume array and the two rock constants, and
                         nothing else; no ReservoirSimulator reaches the physics
Completed gate:        C7
Next permitted task:   C8 (prerequisites THERMO-READY and FIM-COMPOSITIONAL-SEAM-READY are both
                       satisfied)
```

### C6 — THERMO-READY

**Milestone declared.** The standalone thermodynamics is admitted for the pinned fluids over
10–500 bar at 423.15 K (and 333.15 K, where the fixture samples it). **This is a thermodynamics
milestone and nothing more**: no transport, no wells, no browser exposure, and the compositional
*trajectory* oracle remains blocked (§3b), so nothing here supports a claim about a flow result.

```text
C-task:                C6
Start / final commit:  49d6da0 / this commit
Component/phase count: N=2 and N=3, both phases and both single-phase branches
Gate:                  bash scripts/validate-compositional.sh all
                         thermo  - 110 tests across 10 filters, each with a floor count
                         fixture - regenerates the C0 oracle and diffs it byte for byte
                         wasm    - cargo check --target wasm32-unknown-unknown
Tests:                 110 total. comp_spec_ 19, comp_units_ 9, comp_eos_ 20,
                       comp_stability_ 7, comp_rr_ 6, comp_flash_ 13, comp_derivatives_ 11,
                       comp_transport_ 11, comp_surface_ 10, comp_domain_ 4
Sweep:                 7 620 deterministic samples, 10-600 bar (past the declared envelope on
                       purpose), over both simplices. Every sample classified; zero failures
Worst errors:          z reconstruction 1.1e-14; dx column closure 2.9e-16; trace-component
                       conservation < 1e-8 down to z_i = 1e-10
Conditioning:          min equilibrium-Jacobian pivot 4.8e-4; min |dP/dZ| > 1e-3
Native/WASM:           the crate compiles for wasm32-unknown-unknown. No dependency blocks it
External parity:       flash parity MET against the OPM PTFlash harness (section 3a)
                       trajectory parity BLOCKED - no compositional executable (section 3b)
Defect found by C6:    root selection counted root *multiplicity* rather than *admissibility*.
                       At 500-600 bar and 96-98 mol% methane the cubic has three real roots of
                       which two are negative: one fluid state, and two non-states. Selecting
                       the smallest for the liquid label returned a Z below the covolume and
                       failed the stability test on a perfectly well-defined state. Now the
                       largest and smallest *admissible* roots are selected, and a single
                       admissible root serves both labels
Completed gate:        C6 / THERMO-READY
Next permitted task:   C7
```

### C5 — viscosity, saturations and the surface separation

```text
C-task:                C5
Start / final commit:  ec5c399 / this commit
Component/phase count: N=2 and N=3; both phases, and the single-phase and zero-flow limits
Source equations:      viscositymodels/LBC.hpp - Lohrenz, Bray & Clark, JPT 16.10 (1964), with
                       that header's correction of the paper's -0.40758 typo to -0.040758
                       CompositionalConfig.hpp - standard_temperature 288.71 K,
                       standard_pressure 1 atm; Units.hpp - atm = 101325 Pa
Changed interfaces:    new `fluid::transport`; `fluid::flash` gains the extended
                       (negative-flash) Rachford-Rice window
Tests created:         17 - comp_transport_* and comp_surface_*
Commands:              cargo test --manifest-path src/lib/ressim/Cargo.toml comp_
                       cargo fmt --manifest-path src/lib/ressim/Cargo.toml -- --check
                       cargo check --manifest-path src/lib/ressim/Cargo.toml \
                           --target wasm32-unknown-unknown
                       bash scripts/validate-solver-coverage.sh all
Results:               106/106 comp_ pass; fmt clean; wasm32 compiles; solver coverage 38/38
Worst errors:          LBC 1e-13 vs the fixture at OPM's own density; saturation
                       reconstruction 1e-14; surface component conservation 1e-9
Native/WASM coverage:  both
Open decision closed:  surface conditions (section 6, item 1)
Flash change:          the iteration now runs on Whitson & Michelsen's extended window. A
                       nearly pure n-decane stream with 0.2 mol% light ends at surface
                       conditions is declared unstable by the stability test and has no
                       Rachford-Rice root in [0, 1]; the extended window resolves it as a
                       single-phase liquid, which is a determination rather than a failure
Completed gate:        C5
Next permitted task:   C6
```

### C4 — equilibrium and property derivatives

```text
C-task:                C4
Start / final commit:  eb50726 / this commit
Component/phase count: N=2, 3 and 4 AD instantiations; two-phase and both single-phase branches
Source equations:      PTFlash.hpp::updateDerivatives_ - implicit differentiation of the
                       converged equilibrium, not of the iteration
                       F = [ln K_i - ln phi_i^L + ln phi_i^V ; sum(v_i - x_i)]
                       y = [ln K_0..ln K_(N-1), beta], u = [p_Pa, z_0..z_(N-2)]
                       dy/du = -F_y^{-1} F_u by a pivoted dense solve, never an inverse
Changed interfaces:    new `fluid::derivatives`; `fluid::eos` mixing rule and fugacity
                       coefficients generified over the `Scalar` trait, with the f64 path
                       value-identical (the C2 tests are unchanged and still pass);
                       `crate::fim::ad` moved to `crate::ad` in its own commit
Tests created:         11 comp_derivatives_* in fluid/derivative_tests.rs
Commands:              cargo test --manifest-path src/lib/ressim/Cargo.toml comp_
                       cargo fmt --manifest-path src/lib/ressim/Cargo.toml -- --check
                       cargo check --manifest-path src/lib/ressim/Cargo.toml \
                           --target wasm32-unknown-unknown
                       bash scripts/validate-solver-coverage.sh all
Results:               82/82 comp_ pass; fmt clean; wasm32 compiles; solver coverage 38/38
Worst errors:          dbeta/du and dx,dy/du 8.7e-10 vs OPM; molar density 3.4e-10;
                       composition-column closure 1e-12; dependent-z derivative exact
Native/WASM coverage:  both
Unsupported states:    near-repeated cubic roots (DegenerateRoot) and a singular equilibrium
                       Jacobian (SingularEquilibriumJacobian) are typed errors carrying the
                       offending quantity. No fixture state reaches either
Completed gate:        C4
Next permitted task:   C5
```

### C2 — Peng–Robinson mixture EOS and single-phase properties

```text
C-task:                C2
Start / final commit:  cbf2142 / this commit
Component/phase count: N=2 and N=3; single-phase branches only - no equilibrium is computed
Source equations:      eos/PRParams.hpp        - Omega_A, Omega_B, m1, m2, f(w)
                       eos/CubicEOSParams.hpp  - A_i, B_i, a_ij mixing rule, mixture A and B
                       eos/CubicEOS.hpp        - cubic coefficients, root labelling, ln phi
                       common/PolynomialUtils.hpp - trigonometric/hyperbolic cubic solver
                       all libopm-common-dev 2026.04-1~noble
Changed interfaces:    new `fluid::eos`; fixture schema /1 -> /2 (adds `eos_states`); no
                       existing interface, public API or WASM surface changed
Tests created:         22 comp_eos_* in fluid/eos_tests.rs
Commands:              cargo test --manifest-path src/lib/ressim/Cargo.toml comp_
                       cargo fmt --manifest-path src/lib/ressim/Cargo.toml -- --check
                       cargo check --manifest-path src/lib/ressim/Cargo.toml \
                           --target wasm32-unknown-unknown
                       bash tools/opm_compositional/generate.sh --check
                       bash scripts/validate-solver-coverage.sh shared
Results:               48/48 comp_ pass; fmt clean; wasm32 compiles; fixture reproduces
                       byte-for-byte; shared gate 17/17
Worst errors:          A/B 1e-13, Z 1e-12, phi 1e-11, density 1e-7 after the exact R correction,
                       flash-free states 1e-11. See the acceptance matrix in section 5
Native/WASM coverage:  both
Fixture change:        the original 47 flashed states contain no three-root cubic, so 21
                       flash-free EOS states were added to satisfy C2's multi-root requirement
Deliberate divergence: OPM's phi clamp, mole-fraction clamp and molar-volume floor are NOT
                       reproduced; a test confirms no fixture state approaches any of them
Completed gate:        C2
Next permitted task:   C3
```

### C1 — fluid specification and unit-safe input

```text
C-task:                C1
Start / final commit:  2483fb3 / this commit
Component/phase count: N=2 and N=3 pinned; the type admits N=4 for C7's layout-only test
Source equations:      none - C1 implements no physics. Component data is transcribed from
                       /usr/include/opm/material/components/{C1,C10,SimpleCO2}.hpp and is
                       checked against opm/compositional/ptflash_fixtures.json by a test
Changed interfaces:    new private module `fluid`; no existing interface changed; the crate's
                       public API and the WASM surface are untouched
Tests created:         26 - comp_spec_* (18, fluid/tests.rs) and comp_units_* (8, units.rs)
Commands:              cargo test --manifest-path src/lib/ressim/Cargo.toml comp_
                       cargo fmt --manifest-path src/lib/ressim/Cargo.toml -- --check
                       cargo check --manifest-path src/lib/ressim/Cargo.toml \
                           --target wasm32-unknown-unknown
                       bash scripts/validate-solver-coverage.sh shared
Results:               26/26 comp_ pass; fmt clean; wasm32 target compiles; shared gate 17/17
Worst errors:          n/a - C1 has no numerical output
Native/WASM coverage:  both; the module has no wasm-bindgen or browser dependency
Missing oracle:        surface conditions are unpinned and therefore Optional (section 6)
Completed gate:        C1
Next permitted task:   C2
```

### C0 — fluid, oracle and acceptance contract

```text
C-task:                C0
Start / final commit:  f5838eb / recorded in opm/compositional/manifest.json
Component/phase count: N=2 (C1/C10) and N=3 (CO2/C1/C10); 1 or 2 hydrocarbon phases
Source equations:      PR EOS - /usr/include/opm/material/eos/{PRParams,CubicEOS}.hpp
                       PTFlash - .../constraintsolvers/PTFlash.hpp
                       LBC     - .../viscositymodels/LBC.hpp
                       all from libopm-common-dev 2026.04-1~noble; no git checkout exists
Fluid checksum:        opm/compositional/manifest.json, field "sha256"
Unit convention:       SI in the kernel; see section 2
Changed interfaces:    none - no Rust source was modified by C0
Tests created:         none - C0 creates no Rust tests by design; C1 creates the first
Commands:              bash tools/opm_compositional/generate.sh
                       bash tools/opm_compositional/generate.sh --check
Worst oracle errors:   equilibrium 5.1e-10 (binary_p100); z reconstruction 1.1e-16;
                       normalization 2.2e-16; derivative closure 6.1e-16
Native/WASM coverage:  n/a - C0 produces no shipped code
Missing oracle:        compositional trajectory executable (section 3b). C12 BLOCKED
Completed gate:        C0
Next permitted task:   C1
```
