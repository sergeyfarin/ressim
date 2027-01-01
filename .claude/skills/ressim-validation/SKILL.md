---
name: ressim-validation
description: Choose and run the correct ResSim validation gates for a change (frontend, Rust engine, IMPES, FIM). Use before claiming any change is done, when tests are failing, or when unsure which test suite covers a change. Critical - full cargo test is NOT a valid gate here.
---

# ResSim Validation Workflow

ResSim has several validation surfaces with different costs and different owners. Running the wrong one either wastes an hour or (worse) passes while missing the real regression.

## Hard rules

1. **Never use full `cargo test` as a pass/fail gate.** FIM/SPE1 diagnostic tests can hang or dominate runtime (`docs/FIM_DEFERRED_BACKLOG.md`). Use the targeted buckets below.
2. **Never change benchmark tolerances** (Buckley-Leverett tests, parity gates) without explicit written justification in the same commit.
3. A change is not "done" until its GitHub Issue is updated or closed with the implementing commit
   or pull request, and the relevant gate below is green. If the work has no issue and discovers
   actionable follow-up, open one (`docs/DEVELOPER_WORKFLOW.md` → Tracking).
4. **Separate code validation from hypothesis validation.** Green unit/parity/control tests prove
   their stated contracts only. They do not establish OPM parity or validate an experimental
   verdict unless the measured observable is itself an OPM or backend-neutral oracle.
5. A cross-backend FIM result is not a valid pass/fail gate until both reports contain comparable
   initial/RHS norm, final full-system residual norm, reduction, and finite-solution status. If
   one path reports `n/a`, reduced-system-only data, or a backend-specific failure payload, record
   the experiment as `INCONCLUSIVE` and repair the measurement contract first.

## Two tiers

The vitest suite is not uniform. The test files under `src/lib/catalog/scenarios/` (21 of them)
drive full WASM simulations and dominate its cost; the other ~85 files are quick. Running the scenario
simulations after a chart or store edit buys nothing — a UI change cannot move a simulation
trajectory.

| Tier | Command | Cost | When |
|---|---|---|---|
| 1 — inner loop | `pnpm run validate` | ~60 s | Every iteration on Svelte/TS. Excludes the scenario sims (`test:fast`). |
| 2 — pre-commit | `pnpm run validate:product` | ~4 min | Before commit/push, and for any catalog, worker-payload or Rust change. Full vitest + IMPES bucket. |
| 3 — engine | `pnpm run validate:full` | ~5 min | Rust shared/solver changes. Tier 2 + `validate-solver-coverage.sh all`. |

Re-measured 2026-09-15 on `6be6d08`. The scenario tier is **~116 s**, not the ~440 s recorded
through 2026-08 — the FIM convergence work of 2026-07 (`efde1f4`, Bundle X, the WATER series)
removed the substep fragmentation that dominated it. The full vitest suite is **~115 s**.

Worth knowing before optimizing: the slowest single test then was `dep_pss` at ~72 s CPU, while
that scenario still ran on IMPES (FIM since #250). It was 7 variants x 400 report steps at
~25 ms/step — volume, not solver convergence. Of the eight slowest scenario tests only `wf_capillary` and
`dep_gas_pz` are FIM at all.

`pnpm test` remains the **full** suite. The fast subset is always spelled explicitly
(`pnpm run test:fast`), so a run that skipped the scenario sims is visible at the call site
rather than hidden behind a default.

## Decision table — what changed → what to run

| Change touches | Run |
|---|---|
| Svelte/TS only (UI, charts, stores, workers) — while iterating | `pnpm run validate` (tier 1) |
| Same, before committing | `pnpm run validate:product` (tier 2) |
| Anything shipped to users (frontend + product Rust path) | `pnpm run validate:product` |
| Rust shared code (`relperm.rs`, `pvt.rs`, `mobility.rs`, `capillary.rs`, `well*.rs`, `step.rs`, `reporting.rs`, `frontend.rs`) | `bash scripts/validate-solver-coverage.sh all` + BL benchmarks |
| IMPES only (`src/lib/ressim/src/impes/`) | `bash scripts/validate-solver-coverage.sh impes` then `shared` |
| FIM only (`src/lib/ressim/src/fim/`) | FIM locked baseline (below) + `bash scripts/validate-solver-coverage.sh fim` then `shared`; for solver *behavior* changes also run the wasm control matrix (see `fim-solver-debug` skill) |
| FIM linear-report/oracle code | Focused report-contract tests for every affected backend and well-Schur wrapping + targeted replay of the captured system; then the normal FIM-only gates above |
| Analytical modules (`src/lib/analytical/`) | `pnpm test` (analytical + contract tests) |
| Scenario catalog (`src/lib/catalog/`) | `pnpm test` then `pnpm run typecheck` |
| WASM API surface (`frontend.rs`, `lib.rs`, worker payloads) | `bash scripts/build-wasm.sh` + `pnpm run validate:product` |
| Physics, PVT, wells, either timestep controller, or the small-system linear route — anything that can move an answer | the rows above **plus** `bash scripts/validate-cross-solver.sh` (every solver vs OPM Flow, scorecard ratchet; needs `flow`) **plus** `bash scripts/benchmarks.sh check` (every number on `docs/BENCHMARKS.md`; it includes the ~10 min cross-solver run) |
| Engine payload boundary (`api.rs`, `frontend.rs`) or `crates/ressim-py` | the rows above **plus** `bash scripts/validate-native-binding.sh` (engine-math lint, then native vs browser bindings on a case matrix and every black-oil catalog run, bit-identical since #62; also run it after a catalog or `configureSimulator.ts` change that adds a setter) |
| Compositional engine (`src/lib/ressim/src/compositional/`) | `bash scripts/validate-compositional.sh thermo`; `native` or `all` when OPM headers / `flowexp_comp` are available; `spe5` (~3 min, SPE5 Case 1 vs JutulDarcy bands and scorecard row) when the change can move a compositional answer |
| Styling, Tailwind config, `index.html`, Vite/build config | `pnpm run build` + `pnpm run test:deployed` against `pnpm run preview` — the only check that catches an unstyled page (a Tailwind content-glob miss raises no error anywhere) |

## Command reference

Frontend (from repo root, always pnpm — never npm):

```bash
pnpm run typecheck        # tsc --noEmit                          ~11 s
pnpm run lint             # eslint, no warnings, no unused names   ~15 s
pnpm run check:cycles     # runtime import-cycle gate             ~3 s
pnpm run test:fast        # vitest minus catalog/scenarios/**     ~16 s
pnpm run test:scenarios   # only the WASM scenario simulations    ~116 s
pnpm test                 # vitest run — the full suite           ~115 s
pnpm run validate         # typecheck + lint + cycles + test:fast + build
pnpm run validate:product # same but full vitest + Rust IMPES bucket
pnpm run validate:full    # validate:product + solver coverage `all`
```

Timings are wall-clock on a single-core box; multi-core machines and CI recover some of the
scenario tier through vitest file parallelism.

Rust buckets (grouped, curated, safe to run — no hanging tests):

```bash
bash scripts/validate-solver-coverage.sh shared   # both-solver parity contracts   29 gates
bash scripts/validate-solver-coverage.sh impes    # IMPES-owned tests               6 gates
bash scripts/validate-solver-coverage.sh fim      # FIM-owned fast tests           34 gates
bash scripts/validate-solver-coverage.sh coverage # every running test is gated     ~3 s
bash scripts/validate-solver-coverage.sh all      # coverage + the three buckets   69 gates, ~4.6 min
```

Gate counts are from #193 (2026-12-07). The `all` time is warm-cache wall clock on a single-core
box, excluding the initial `cargo test --no-run` compile: 275 s with the #193 filters against
265 s for the script before them, both on one tree. The ~72 s recorded in 2026-09 for 38 gates no
longer holds, and the per-bucket times were not re-measured. They are still small enough that there is no reason to run a narrower bucket than the
decision table calls for.

How the script counts a gate, why a filter that matches nothing is a failure, and what the FIM
bucket costs are in `rust-gates.md` beside this file. Read it before adding, renaming or removing
a test that a bucket filter selects, and before editing `scripts/validate-solver-coverage.sh`.

FIM locked day-to-day baseline (exact commands from `docs/FIM_STATUS.md`):

```bash
cargo test --manifest-path src/lib/ressim/Cargo.toml drsdt0_base_rs_cap_flashes_excess_dissolved_gas_to_free_gas -- --nocapture
cargo test --manifest-path src/lib/ressim/Cargo.toml spe1_fim_first_steps_converge_without_stall -- --nocapture
cargo test --manifest-path src/lib/ressim/Cargo.toml spe1_fim_gas_injection_creates_free_gas -- --nocapture
```

Black-oil acceptance replays (`#[ignore]`d — run explicitly, always `--release`; criteria and
recorded baselines in `docs/BLACK_OIL_VALIDATION.md`):

```bash
cargo test --release --manifest-path src/lib/ressim/Cargo.toml spe1_full_horizon_matches_published_reference -- --ignored --nocapture
cargo test --release --manifest-path src/lib/ressim/Cargo.toml spe1_areal_refinement_reference_error_replay -- --ignored --nocapture
cargo test --release --manifest-path src/lib/ressim/Cargo.toml physics_depletion_grid_convergence_fim -- --ignored --nocapture
```

The fast counterparts (`spe1_first_year_matches_published_reference`,
`physics_depletion_grid_convergence_impes`) already run inside the `fim` / `impes` buckets above.

Buckley-Leverett physics benchmarks (validated tolerances — the core scientific gate):

```bash
cargo test --manifest-path src/lib/ressim/Cargo.toml benchmark_buckley -- --nocapture
```

Targeted single test (preferred while iterating):

```bash
cargo test --manifest-path src/lib/ressim/Cargo.toml <test_name_substring> -- --nocapture
```

WASM rebuild (required before any `scripts/fim-wasm-diagnostic.mjs` run and before `pnpm run dev` picks up Rust changes):

```bash
bash scripts/build-wasm.sh
```

Cross-solver gate and benchmark records — for any change that can move an answer:

```bash
bash scripts/validate-cross-solver.sh    # every solver vs OPM Flow, scorecard ratchet; needs `flow`
bash scripts/benchmarks.sh check         # every number on docs/BENCHMARKS.md
```

What each one compares, the other modes (`--update`, `--markdown`, `--refine`, `--tier fast`,
`update`, `render --check`), how to add a benchmark and how to read the Signals and Coverage
blocks are in `benchmarks.md` beside this file. Read it before re-baselining anything, before
adding a benchmark record, and when one of the two commands fails.

## Interpreting failures

- **Vitest contract failures after a catalog change** usually mean the scenario metadata violated a real contract (e.g. a sensitivity variant claims `affectsAnalytical: true` but doesn't perturb the analytical result). Fix the metadata, not the test — the test is the spec.
- **`*_on_both_solvers` test failures** mean IMPES and FIM public behavior diverged. Do not weaken the contract; find which solver changed.
- **Bit-parity gate failures in `fim/assembly_ad.rs`** mean the AD assembly and the legacy assembly no longer agree. See the `engine-physics-change` skill — physics helpers often have both a legacy and an AD implementation that must be changed together.
- If a test fails on a clean tree before your change, record that first (it is a pre-existing
  failure, not yours) and open or update the corresponding GitHub Issue.
- AD/legacy/finite-difference agreement means ResSim differentiated its own residual consistently;
  it does **not** prove that the residual, primary variables, bounds, or well formulation match
  OPM. Require a sourced OPM semantic or trajectory comparison for an OPM-parity claim.
- A direct solver is not automatically a truth oracle. Check `||J dx - rhs|| / ||rhs||` on the
  same full system and compare the returned correction before interpreting different
  `converged` flags.

## CI

`.github/workflows/pr-tests.yml` is the source of truth for what a pull request runs. The step
list, why the WASM build is an explicit step, and how the local `pre*` hooks rebuild the bindings
are in `ci.md` beside this file. Read it before editing a workflow or `scripts/build-wasm.sh`.

Not in PR CI — run them yourself when a change touches what they measure:

- The `#[ignore]`d release replays (`spe1_full_horizon_matches_published_reference`,
  `spe1_areal_refinement_reference_error_replay`, `physics_depletion_grid_convergence_fim`).
- The wasm control matrix (`scripts/fim-wasm-diagnostic.mjs`); see the `fim-solver-debug` skill.
- `scripts/validate-cross-solver.sh`: CI has no OPM Flow. It is the gate for any change that can
  move an answer.
- `validate-compositional.sh` modes beyond `thermo` (they need OPM headers or `flowexp_comp`).
