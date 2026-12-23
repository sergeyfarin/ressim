---
name: engine-physics-change
description: Safely modify the Rust/WASM reservoir simulation core (relperm, PVT, capillary, wells, IMPES/FIM solvers, the compositional engine and its EOS/flash, grid, reporting). Use when adding or changing physics, editing anything under src/lib/ressim/src/, or exposing new simulator API to the frontend.
---

# Changing the Rust Engine Safely

The engine's value is that its physics is *validated*. Every change must preserve that. This skill covers conventions, ownership boundaries, and the dual-implementation trap.

## Unit system (memorize before touching any formula)

Consistent metric-oilfield units everywhere (`docs/UNIT_SYSTEM.md`, `docs/UNIT_REFERENCE.md`):

| Quantity | Unit |
|---|---|
| Pressure | bar |
| Length | m |
| Time | day |
| Volume / rate | m³, m³/day |
| Permeability | mD |
| Viscosity | cP |
| Compressibility | 1/bar |

Transmissibility: `T = 8.5269888e-3 × k[mD] × A[m²] × λ[1/cP] / L[m]` in m³/day/bar — the constant is `DARCY_METRIC_FACTOR`, repeated in each module that needs it. Where, and the derivation: `docs/TRANSMISSIBILITY_FACTOR.md`. Any `0.001127`-style field-unit constant you see referenced in old text is stale — do not reintroduce it.

## Module map

- Shared physics (used by BOTH solvers): `relperm.rs`, `pvt.rs`, `mobility.rs`, `capillary.rs`, `well.rs`, `well_control.rs`, `grid.rs`, `reporting.rs`.
- `step.rs` — thin dispatcher (IMPES vs FIM) + shared gas-split helpers. Keep it thin.
- `impes/` — IMPES solver: `pressure.rs` (PCG), `transport.rs` (explicit saturation), `closure.rs` (component flash), `timestep.rs`.
- `fim/` — fully implicit solver; ships in the gas, black-oil and capillary scenarios (read the `fim-solver-debug` skill before touching).
- `compositional/` + `fluid/` — separate Peng–Robinson compositional engine and its thermodynamics; gated by `scripts/validate-compositional.sh`. **Read `compositional.md` beside this file before changing either, or `tools/jutul/`.**
- `ad.rs` (dual numbers for the AD assembly), `math.rs` (the only place engine code gets `pow`/`exp`/`ln`/trig), `solvers/` (sparse LU, BiCGSTAB), `schedule.rs` (well-event envelope shared by both engines), `timing.rs`.
- `api.rs` — the payload boundary: plain Rust types a consumer reads and supplies, over serde. **No target types** (`JsValue`, `PyObject`) here or anywhere else in the engine.
- `frontend.rs` — wasm-bindgen shim converting `api.rs` types to `JsValue`, consumed by `src/lib/workers/sim.worker.ts`. `crates/ressim-py` is the Python shim over the same API. Neither shim holds a decision (`docs/ENGINE_PAYLOAD_BOUNDARY_DESIGN_2026-09-21.md`).

## The dual-implementation trap (most important)

Two places where one physical formula lives in **two implementations that must agree**:

1. **Legacy vs AD assembly in FIM.** The live FIM assembly is `fim/assembly_ad.rs` (AD-based); `fim/assembly.rs` is the legacy reference. Shared physics helpers (`relperm.rs`, `pvt.rs`, `mobility.rs`, `capillary.rs`) have AD twins (generic or `*_ad` functions). If you change a formula, change both and run the bit-parity gates:
   ```bash
   cargo test --manifest-path src/lib/ressim/Cargo.toml assembly_ad -- --nocapture
   ```
2. **IMPES vs FIM public behavior.** Shared contracts are enforced by `*_on_both_solvers` tests in `src/lib/ressim/src/tests/`. A physics change that moves one solver but not the other will fail these — that is the test doing its job.

**Engine math goes through `crate::math`** (`src/lib/ressim/src/math.rs`), never `f64::powf`,
`exp`, `ln`, trig or `hypot`: those call the platform libm, which differs between glibc and the
browser's wasm in the last bit, and FIM amplifies an ulp into a different Newton path (#62).
`clippy.toml` disallows the `f64` methods in library code; `validate-native-binding.sh` runs the
lint. `sqrt`, `powi` and `mul_add` are fine.

Also duplicated across languages: the undersaturated `c_o = 1e-5 /bar` assumption exists in both `src/lib/physics/pvt.ts` and `src/lib/analytical/materialBalance.ts` (known gap, no regression guard yet). TS-side analytical formulas mirror Rust physics — check both sides when changing fractional-flow or PVT behavior.

## Test placement rules (from `src/lib/ressim/src/tests/README.md`)

| Test kind | Location |
|---|---|
| Physics outcomes, API contracts, stable-across-refactors behavior | `src/tests/` (`physics/`, `runtime_api.rs`, `geometry_api.rs`, …) |
| FIM-internal / Newton / FIM smoke | `src/fim/tests/` |
| IMPES-internal pressure/transport/timestep | `src/impes/tests/` |
| White-box private-helper invariants (exact Jacobian entries, etc.) | module-adjacent `*_tests.rs` (e.g. `fim/assembly_tests.rs`) |

Naming: cross-solver contracts are `*_on_both_solvers`; physics regressions are `physics_<family>_*`.

## Non-negotiables

- **Do not weaken benchmark tolerances** (`benchmark_buckley_*` in `src/tests/buckley.rs`, methodology in `docs/P4_TWO_PHASE_BENCHMARKS.md`) without written justification.
- No `unwrap()` in library code; explicit error handling.
- `///` doc comments on public API; `cargo fmt` before committing.
- New physics needs an oracle: an analytical solution, a conservation/invariant check, or a finite-difference Jacobian check — not just "runs without crashing". Existing patterns: FD Jacobian acceptance tests in `fim/assembly_tests.rs`, Peaceman connection-law oracle in `tests/physics/wells_sources.rs`, closed-system inventory checks.
- Both IMPES modes transport surface water and oil and flash their pressure-dependent volumes (#63); three-phase also transports gas (#37). FIM solves component equations. Check independent final inventory plus accepted-substep production minus injection, not just the engine's own material-balance report. The cross-solver gate enforces this for every IMPES deck.

## Exposing new API to the frontend

1. Add the type to `api.rs` and its conversion in `frontend.rs` (and `crates/ressim-py` if Python needs it); keep logic out of the shims.
2. Rebuild: `bash scripts/build-wasm.sh` (regenerates `src/lib/ressim/pkg/`, which is generated
   output and **not** committed — #30). The `pretypecheck` / `pretest*` / `prebuild` hooks do this
   for you; run it by hand when you want the failure on its own.
3. Wire through `src/lib/workers/sim.worker.ts` — worker messages must be **structured-cloneable** (plain objects/arrays only, no functions or class instances).
4. Update `src/lib/simulator-types.ts` / `buildCreatePayload.ts` as needed; `pnpm run typecheck`.
5. Run `bash scripts/validate-native-binding.sh` — the native and browser bindings must still agree.

## Validation

Follow the `ressim-validation` skill decision table. Minimum for shared-physics changes: `bash scripts/validate-solver-coverage.sh all` + `cargo test --manifest-path src/lib/ressim/Cargo.toml benchmark_buckley` + parity gates. Never gate on full `cargo test`.
