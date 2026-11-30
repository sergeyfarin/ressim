# OPM PTFlash oracle for compositional work

Generates the independent thermodynamic reference fixture that
[`docs/COMPOSITIONAL_VALIDATION.md`](../../docs/COMPOSITIONAL_VALIDATION.md) admits C2–C5 against.
This is task **C0** of
[`docs/COMPOSITIONAL_FLUID_EXECUTION_PLAN_2026-09-14.md`](../../docs/COMPOSITIONAL_FLUID_EXECUTION_PLAN_2026-09-14.md).

This is not the same thing as `tools/opm_flow/`. That tool drives the black-oil **Flow simulator**
to produce trajectory references. This one calls OPM's **thermodynamics** directly and produces
scalar flash states. The compositional trajectory oracle the plan's C12 needs does not exist on
this machine and is not provided here — see *What this is not*.

## Regenerate

```bash
bash tools/opm_compositional/generate.sh
```

To verify the committed fixture still reproduces byte-for-byte:

```bash
bash tools/opm_compositional/generate.sh --check
```

Both build the harness into a temporary directory. `--check` is the form to run in a gate.

## Which OPM: the pinned, self-built 2026.04 (#166)

Every OPM-derived compositional fixture comes from OPM **2026.04**, built from source by

```bash
bash tools/opm_compositional/build-flowexp-comp.sh
```

It clones opm-common, opm-grid and opm-simulators at `release/2026.04/final` and checks the
commits pinned in [`opm-env.sh`](opm-env.sh): opm-common `0ea62974`, opm-grid `d6a1a35c`,
opm-simulators `b82f21db`. It installs opm-common and opm-grid into a private prefix,
`../ressim-opm-build/install-2026.04`, as static libraries, and builds `flowexp_comp` against that
prefix, so no OPM shared library is loaded at run time (`ldd` shows only Dune and other
third-party libraries). It took 17 min 46 s on eight cores, peak 2.2 GB, and leaves about 1 GB
outside the repository. Every script here sources `opm-env.sh`: the
harnesses compile against the prefix's headers, and `flowexp_comp`, `convertECL` and `summary`
come from the prefix, called by absolute path (`FLOWEXP_COMP`, `OPM_CONVERTECL`, `OPM_SUMMARY`),
never by name from `PATH`; a runner refuses to start unless all three load from the prefix. A
relative `OPM_BUILD_DIR` or `FLOWEXP_COMP` means the caller's directory, and every path is
canonicalized (`realpath -m`), so `..` or a symlink in an override reuses the same build trees. The
build refuses a source tree that differs from the pinned commit in any file outside the `build/`
directories, Git-ignored files and index entries flagged assume-unchanged or skip-worktree
included. The one exception is opm-simulators' `CMakeLists.txt`, which must be either the commit's
file, which the build patches, or exactly that scripted patch; any other content is refused before
it is overwritten. The build checks all of this again before writing the stamp. The system's OPM packages are not used. They follow the current OPM release
for black-oil `flow` (2026.10 since 2026-11-29), which is not a compositional reference: OPM
presents 2026.10's compositional simulator as a limited technology preview. Until #166 these
scripts compiled against `/usr/include`, and an apt upgrade broke them. Dune, Boost and fmt still
come from the system.

Evaluating a pinned OPM `master` commit as a future compositional reference is #167.

## Why the harness is one translation unit

OPM's `opm/material/**` is header-only template code, so the harness is an ordinary single
translation unit against the prefix's headers. Only Dune's exception vtable and libfmt are linked.

```bash
source tools/opm_compositional/opm-env.sh
g++ "${OPM_HARNESS_CXXFLAGS[@]}" \
    tools/opm_compositional/ptflash_harness.cpp -o harness -ldunecommon -lfmt
```

`-std=c++20` is **required**, not a preference. `opm/material/Constants.hpp` and
`PolynomialUtils.hpp` use `std::numbers`, and `dune/common/std/algorithm.hh` `#error`s out without
three-way comparison support. C++17 fails to compile.

`-DNDEBUG` is deliberately **not** set. OPM's EOS code asserts on non-finite and non-positive
molar volumes, and an oracle that quietly emits a nonsense reference value is worse than one that
aborts.

## Provenance

| Source | Version | Supplies |
| --- | --- | --- |
| opm-common, self-built | `release/2026.04/final`, `0ea62974` | `eos/`, `constraintsolvers/PTFlash.hpp`, `fluidsystems/`, `viscositymodels/LBC.hpp`, `components/`; `convertECL`, `summary` |
| opm-simulators, self-built | `release/2026.04/final`, `b82f21db` | `flowexp_comp`; `opm/models/ptflash/` (read, not compiled in) |
| `libdune-common-dev:amd64` | `2.11.0-1` | `FieldVector`, `FieldMatrix`, exceptions |

On Ubuntu 26.04 with `g++ (Ubuntu 15.2.0-16ubuntu1) 15.2.0`. The fixture was generated from the
`2026.04-1~resolute` packages before #166 and on 24.04 with g++ 13.3 before 2026-10-29; the
self-built 2026.04 reproduces it byte for byte. What each move changed is recorded in
[`opm/compositional/README.md`](../../opm/compositional/README.md#build-environment).

The header paths quoted below as `/usr/include/opm/...` are where the 2026.04 packages installed
them. The same files are under `../ressim-opm-build/install-2026.04/include/opm/...`, or in the
pinned opm-common checkout.

OPM is GPL-2-or-later. `ptflash_harness.cpp`, `two_component_fluid_system.hh` and
`spe5_fluid_system.hh` are ResSim's own code that includes those headers; the OPM copyright notices remain in the headers themselves. No
OPM source file is vendored into this repository.

## The three fluids

**Ternary — `Opm::ThreeComponentFluidSystem`, used unmodified.** CO2 / C1 / C10, from
`/usr/include/opm/material/fluidsystems/ThreeComponentFluidSystem.hh` (SINTEF, 2022). It supplies
critical temperature, critical pressure, critical volume, acentric factor and molar mass by
delegating to `components/{SimpleCO2,C1,C10}.hpp`, and returns `0.0` from
`interactionCoefficient()` for every pair. The all-zero interaction matrix is that source's
explicit modelling choice, which is what makes it citable; zero BIPs are never a default.

**Binary — `ressim::TwoComponentFluidSystem`.** C1 / C10 only. OPM ships no two-component system,
and the obvious shortcut — run the ternary with `z_CO2 = 0` — does not work (see below). This
class declares OPM's own `C1` and `C10` component classes as a system and delegates every
property to them, reusing OPM's EOS, parameter cache and viscosity model unchanged. It introduces
no fluid data.

**SPE5 — `ressim::Spe5HydrocarbonFluidSystem` (#45).** C1 / C3 / C6 / C10 / C15 / C20, the six
hydrocarbons of `/usr/include/opm/material/fluidsystems/Spe5FluidSystem.hpp`. That class cannot
be flashed as it stands — it has its own parameter cache rather than `PTFlashParameterCache`, a
water component, and no `criticalVolume()` for LBC — so `spe5_fluid_system.hh` declares the six
as a system and delegates every property, the nonzero interaction coefficients included, to the
header with the index offset by one. The only conversion is the critical volume's unit (m³/mol
in the header, m³/kmol for LBC). It is flashed with `PRCORR`, which is the header's `useSpe5`
relation, at 160 °F (Killough & Kossack 1987) and at a flash tolerance of 1e-12; see
`docs/COMPOSITIONAL_VALIDATION.md` §1 and §3a for both choices.

Because the ternary's trace-CO2 state and the binary's matching state must agree, the fixture has
a built-in cross-check: `ternary_trace_co2` (z = [1e-6, 0.6, 0.399999]) returns L = 0.730698 and
`binary_p150` (z = [0.6, 0.4]) returns L = 0.730699.

## Oracle domain limits

Measured, not assumed. These are properties of OPM's PTFlash, and the Rust implementation is
**not** required to share them — but where ResSim supports a state OPM cannot resolve, that state
has no external oracle and needs an independent invariant instead.

1. **An exactly zero component is unsupported.** `checkStability_` forms `z_i/K_i` on its liquid
   branch and `K_i*z_i` on its vapour branch, so a zero mole fraction makes Michelsen's test
   degenerate and every such state throws `Stability test did not converge`. OPM's own source
   carries the matching TODO ("make sure that no mole fraction is smaller than 1e-8?"). This is
   why the binary exists as its own system and why the composition sweeps stop at 0.001 rather
   than 0. **Consequence for C1/C3:** the active-component policy for true zeros cannot be
   validated against this oracle. Pure-component states likewise have no external reference here;
   for those, a single-component PR root is its own analytic oracle, since `A` and `B` reduce to
   closed forms in reduced temperature and pressure.
2. **`K` must be seeded by the caller.** PTFlash never applies its own `wilsonK_`; passing `K = 0`
   fails every state. The harness seeds Wilson explicitly, reproducing `wilsonK_` from the same
   header. A "cold start" in this fixture therefore means Wilson, not zero.
3. **The flash tolerance floor is about 1e-9.** At `--tolerance 1e-11` or tighter, 27 of 53 states
   fail with `Newton composition update did not converge`; at `1e-9`, all resolve. The pinned
   value is `1e-9`. This is a floor on the *reference*, and it is what caps the achievable
   equilibrium residual recorded in `COMPOSITIONAL_VALIDATION.md`.
4. **Some states need the SSI-only path.** The default method chain is `ssi+newton`, falling back
   to `ssi`. Six states resolve only on the fallback. The method that actually succeeded is
   recorded per state in `method_used`, so no fixture value is anonymous about how it was reached.
5. **`Z` must be written to the fluid state before asking for viscosity.** LBC reads
   `compressFactor` and nothing in PTFlash sets it; without that write every viscosity is `NaN`.
6. **`flowexp_comp` cannot follow a cell through its own saturation pressure.** On
   `opm/compositional/depletion/`, it depletes cleanly to 111.55 bar, produces one report step at
   109.10 bar with gas just appeared, and then throws `Rachford-Rice did not converge`. Every
   two-phase method it offers — `ssi`, `newton`, `ssi-newton` — fails the same way, and halving
   the production rate only moves where. **Consequence for C12:** the phase-changing fixture is
   seven report steps, and its runner checks the step count rather than the exit status so an
   expected abort is not confused with a real failure.
7. **`flowexp_comp` writes `OIL_VISC` and `GAS_VISC` as identically zero**, so no trajectory
   comparison can see a viscosity. This harness is the only reference for them, which is why
   `ternary_bhpdep_*` exists: a producer's rate is `WI * (kr/mu) * dp`, and an unverified
   viscosity is an unverified rate.
8. **`flowexp_comp`'s surface metering disagrees with PTFlash by 3.8% on a mixture.** The same
   depletion case reports 30 sm³/day of surface oil for a stream this harness flashes at `STCOND`
   as 1.2681e-4 m³ of oil per mole — 236 582 mol/day — while its own trajectory withdrew 227 888.
   **Consequence:** a surface-metered cumulative on a mixture has no usable oracle here. Pure CO2
   is unaffected (the two agree to ~0.01%). See `comp_depletion_*`.
9. **SPE5's 1e-12 tolerance is out of reach a step from the dew point.** On the injection gas
   with heavy traces of 1e-7 to 1e-3, neither `ssi+newton` nor `ssi` converges 19 of 73 states
   (`spe5_stcond_gas` and 18 of `spe5_dew_sweep`) at 1e-12 on the current build — the count
   moves with the compiler, see the 2026-10-29 re-baseline in
   [`opm/compositional/README.md`](../../opm/compositional/README.md#build-environment); at 1e-9
   all resolve. SPE5 therefore
   flashes on a ladder, 1e-12 then 1e-9, and `flash_tolerance_used` says which rung each state's
   reference came from (#75).
9. **OPM clamps fugacity coefficients** into `[1e-10, 1e10]` in `CubicEOS.hpp`. No fixture state
   reaches that clamp. The Rust port must not copy it — plan rule 6 forbids clamping an invalid
   result — and if a future fixture state ever did clamp, it would have to be excluded rather
   than matched.

## The other oracle: `flowexp_comp`

This harness is the **thermodynamic** oracle. The **trajectory** oracle is a separate executable,
and it is built rather than installed:

```bash
bash tools/opm_compositional/build-flowexp-comp.sh
```

That pins `OPM/opm-simulators` at `release/2026.04/final` (`b82f21d`), matching the installed
headers, and builds the `flowexp_comp` target — **not** `flow_comp`, which is what the plan
guessed the name was. The build tree lands outside the repository because it is about a gigabyte.

The two are separate capabilities and must stay separately cited. A scalar flash oracle cannot
validate a flow trajectory, and this harness must never be quoted as though it had.

It is also not a validation of ResSim. It produces reference numbers. The tests that consume them
live in the Rust crate and are listed in `COMPOSITIONAL_VALIDATION.md`.

## Two kinds of state

`states` are **flashed**: PTFlash decides the phase state and the harness reports the equilibrium.

`eos_states` are **not flashed**. The harness evaluates OPM's cubic EOS directly at a given
`(p, T, x)` and reports both extreme roots, with no stability test and therefore no claim about
which phase is present. They were added after the first fixture revealed that **none of the
flashed states has three real roots** — at 150 °C every one of them is monotonic, so a port could
get the root-labelling rule completely wrong and still reproduce the entire fixture. The plan's C2
requires "at least one state where two algebraic roots must not be treated as two coexisting
stable phases"; these supply it, and they also cover pure components, which PTFlash cannot flash
at all but the EOS evaluates without difficulty.

Both roots come out of OPM unchanged: `PTFlashParameterCache::updateMolarVolume_` calls
`computeMolarVolume` with `isGasPhase=true` for the gas index and `false` for the oil index,
selecting the largest and smallest root of the same cubic. Setting both phase compositions to the
same `x` reads both off one composition. When the cubic has a single real root the two are
identical — itself a contract worth testing.

Seven of the 21 flash-free states are genuinely multi-root: pure n-decane below its vapour
pressure at 423 K (`T_r = 0.685`), and C10-rich binary and ternary mixtures in the same region.
Pure methane (`T_c = 190.6 K`) is supercritical there and gives one root at every pressure, which
is the contrast that makes the test meaningful.

## Output

One JSON object (schema `/4`) with three `systems` entries (binary, ternary, SPE5), each carrying
its EOS type, flash tolerance, component table, interaction matrix, a list of flash-free
`eos_states`, and a list of flashed `states`. Each state records the method (`method_used`) and
the tolerance (`flash_tolerance_used`) its reference was solved with. A fourth block of the same
shape, `spe5_dew_sweep`, holds #75's near-dew-point sweep outside `systems`, so only the tests
written for it read it. Units are SI throughout —
Pa, K, mol, m³, kg, Pa·s — and stated in the `units` field. Critical volume is m³/kmol, matching
how `LBC.hpp` consumes `criticalVolume()` (it divides by 1000).

Two conventions the plan specifically warns about are resolved in the data itself:

- `L_liquid` is OPM's **liquid** mole fraction. `beta_vapour` is `1 - L`, the vapour fraction this
  plan uses. Both are written out so nothing downstream has to infer which is which.
- Derivatives are `d/du` for `u = [p_Pa, z_0 .. z_(N-2)]`, ResSim's own primary variables. The
  dependent `z_(N-1)` is seeded with `dz_(N-1)/dz_k = -1`, so the invariant C4 must verify is
  enforced by the oracle rather than assumed by its consumer.
