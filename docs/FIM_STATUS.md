# FIM Status

This is the consolidated current-state summary for the Rust FIM solver.

> **Retired 2026-10-31 (#22).** The wasm-preset convergence tables below are historical. Their
> decks are now written by `opm_small_direct.rs`, and the gated rows are in
> [`small-direct/scorecard.json`](../opm/reference-decks/small-direct/scorecard.json):
> `water-heavy-step1`, `water-pressure-20x20x3`, `water-pressure-22x22x1`,
> `water-pressure-23x23x1` and `gas-rate-10x10x3`. Use that scorecard and
> [`small-direct/README.md`](../opm/reference-decks/small-direct/README.md) for current
> measurements; do not treat the typed tables below as a baseline.

> **2026-12-13: FIM honours the user stability limits (#219, `FIM-TIME-007`).** Every accepted
> FIM step now respects the payload's max saturation change, max pressure change and well-rate
> change fraction. The catalog and the wasm presets set 0.05 and 75 bar, so the FIM counts in
> every table on this page, in [`BENCHMARKS.md` §7](BENCHMARKS.md#7-fim-convergence-wasm) before
> its re-record, and in the small-direct scorecard before its re-record are superseded. The water
> presets take 7–9× the substeps. Against Flow at a 10× finer report step, the new trajectories
> are closer on 14 of 19 small-direct decks. After the PR #224 review, the saturation limit also
> measures oil. A change that barely shrinks with dt is cut on its measured exponent, and a step
> past a limit even at the 1e-6 d minimum raises a solver warning. `spe1_gas_injection` now sets
> 0.01, against time-converged Flow. Evidence and the new control matrix:
> [worklog](FIM_CONVERGENCE_WORKLOG.md#fim-honours-the-user-stability-limits-219-fim-time-007-2026-12-13).

> **2026-09-25: re-measured on `5c29e0e`.** The 2026-09-15 long-horizon table below reproduces on
> the unified linear routing to within one substep (22x22x1: 22 vs 23). gas-pressure 10x10x3 adds
> a row at ratio 1.25, and there are no linear retries anywhere. The current table and replay
> commands are in [`BENCHMARKS.md` §7](BENCHMARKS.md#7-fim-convergence-wasm). Native/wasm
> parity holds at 5.7e-14 (§6), so these counts are no longer wasm-specific. The bubble-point
> fragmentation named as "still open" in the next banner was fixed by FIM-BUBBLE-001 (`3fdefa4`,
> merged): the depletion column now takes 22 substeps against Flow's 22–23 (`bo-1d-10`/`-40` in
> `BENCHMARKS.md` §5). The remaining bubble-point
> item was Newton efficiency only (FIM-KINK-001 J1); FIM-KINK-003 closed it on 2026-10-08 (#35).

> **2026-09-22: small-system fragmentation root-caused and fixed (FIM-DIRECT-001).** Not a
> backend defect: the inactive two-phase gas unknown lost its Jacobian slope at negative roundoff,
> making the Jacobian exactly singular (see
> [cross-target doc §9](FIM_CROSS_TARGET_DIVERGENCE_2026-09-22.md)). Native and wasm now agree to
> ~1e-13 on the parity matrix. The wasm-measured two-phase baselines below may shift natively;
> re-measure before citing them cross-target. **Still open:** bubble-point fragmentation in
> three-phase depletion (~21.8k substeps for one step at nx=10), which is why
> `physics_depletion_grid_convergence_fim` cannot arbitrate backends.

> ## 2026-09-21: these baselines are **wasm** baselines, and the native target differs
>
> Every convergence number below was measured through `scripts/fim-wasm-diagnostic.mjs`, which
> runs the **wasm32** build. A native/wasm parity gate added on 2026-09-21
> (`scripts/validate-native-binding.sh`) shows the two targets do not agree on FIM:
>
> | Target | Substeps for the **first** 1-day step, Buckley case A | Max pressure difference |
> |---|---|---|
> | wasm32 | **4** | — |
> | x86-64 native | **18** | **8.28 bar** |
>
> IMPES agrees to **1e-12** on the same fixture and targets, so this is specific to the implicit
> path. It is present on the first step, so it is not accumulated round-off. Build profile and the
> `wasm` cargo feature were both ruled out by experiment.
>
> **What this means for anything below:** the Rust test suite, including every FIM gate, runs
> *natively*. These baselines do not. Do not treat a native substep count and a number from this
> page as the same measurement until the cause is understood.
>
> **Cause identified 2026-09-22:** an explicit `cfg(target_arch)` split runs different linear
> solver backends in production — `sparse_lu_debug` natively, `dense_lu_debug` on wasm. These
> baselines were measured on the dense/wasm path. See
> [`FIM_CROSS_TARGET_DIVERGENCE_2026-09-22.md`](FIM_CROSS_TARGET_DIVERGENCE_2026-09-22.md). *(The
> routing was unified the same day, and the re-baseline was done on 2026-09-25; see the top
> banner.)*

> ## 2026-09-15 measured baseline (clean tree `6be6d08`) — read this before any convergence work
>
> **There is no FIM convergence stall left on any measured case.** Long-horizon runs (20-24 report
> steps, not the 1-6 the bounded control matrix uses, because short runs can hide fragmentation):
>
> | case | steps | substeps | ratio | retries l/n/o | fim_ms | lin+pc |
> |---|---|---|---|---|---|---|
> | water-pressure 20x20x3 dt .25 | 20 | 20 | **1.00** | 0/0/0 | 2679 | 54% |
> | water-pressure 23x23x1 dt .25 | 20 | 22 | 1.10 | 0/1/0 | 1114 | 50% |
> | gas-rate 10x10x3 dt .25 | 24 | 27 | 1.12 | 0/1/0 | 1170 | — |
> | water-pressure 12x12x3 dt 1 (heavy) | 20 | 23 | 1.15 | 0/0/0 | 929 | — |
> | water-pressure 22x22x1 dt .25 | 20 | 23 | 1.15 | 0/1/0 | 1052 | 50% |
>
> Ratios of 1.00-1.15 are OPM-class. The `linear-bad` singularity backstop the 2026-07-24 banner
> below names as "the remaining default-path convergence gap" **no longer fires** on 22x22x1 or
> 23x23x1 (measured `0/1/0`, i.e. one nonlinear retry and zero linear ones, against the `8` and `4`
> linear-bad retries recorded then).
>
> **The gas-rate stall is closed.** `gas-rate 10x10x3 x6` was 695 substeps against Flow's 6 in the
> Bundle Y frontier. Verified by direct old-vs-new replay on the byte-identical preset: `ab5b497`
> took **888 substeps for report step 1 alone**; `6be6d08` takes **6 substeps for 6 report steps,
> zero retries**, with 27 Newton updates against Flow's 26. Fixed by `efde1f4` / `FIM-FLAVOR-002`
> (2026-07-24): the historical fixed-left GMRES recurrence is invalid with input-dependent CPR and
> reported `1.344e-21` where the true full-system residual was `1.883e-7`.
>
> **Where the time goes now: 50-54% in linear solve + preconditioner build.** (This share left out
> well elimination, which was not timed until #267; `docs/BENCHMARKS.md` §7 has the current share.)
> That is the expected profile for a fully-implicit simulator, not a defect. This **supersedes "Known Open Gaps" item 2
> below**, whose "preconditioner rebuilt every Newton iteration = 89% of wall-clock" predates
> `FIM-LINEAR-011`.
>
> **The slowest user-facing tests are not FIM.** Scenario tier is 116 s wall clock; the slowest
> single test is `dep_pss` at 71.7 s CPU, and that scenario then ran on IMPES (FIM since #250) — 7 variants x
> 400 report steps at ~25 ms/step. Volume, not convergence.
>
> **Consequence for planning: measurement does not currently justify FIM convergence work.** Do not
> implement the `would_widen` / `if !opm_aligned` change the parked Bundle Y frontier proposed —
> its root cause was elsewhere. `FIM-NEWTON-004`/`005` remain correctly reverted. The "Known Open
> Gaps" list below was written 2026-07-05 and predates Bundle X, the WATER series and
> `FIM-FLAVOR-002`; treat every substep number in it as provenance. Replay commands and the full
> evidence are in [GitHub issue #23](https://github.com/sergeyfarin/ressim/issues/23).

> **2026-07-24 convergence re-baseline (clean tree `663e380`).** The full control matrix +
> three-phase + SPE1 rows were re-measured on the committed default (`OpmAligned`); results live in
> `docs/SOLVER_COMPARISON_SUMMARY.md` and **supersede the older substep counts quoted in the
> historical narrative below** (e.g. the water-heavy `12x12x3/dt=1` case is now **4 substeps / 0
> retries** on the default, not `50`; `Legacy` = 24; OPM Flow = 1). Exact gas stays ~2x Flow; SPE1
> runs 1 substep/step uncut. The remaining default-path convergence gap is the `linear-bad`
> singularity backstop on small well-dominated cases — see
> `.archive/docs/FIM_RELPERM_ENDPOINT_SINGULARITY_ANALYSIS.md`. Numbers below this banner predate the
> re-baseline and are kept for provenance.

Current execution status: **WATER-005 validated default-off property replay, no direct-day
promotion 2026-07-22**. Exact gas runs six uncut
steps at roughly 2x Flow. On water-heavy, OPM endpoint-clipped saturation derivatives remove the
first BHP-well trajectory split: injector pressure rises to `390 bar` and evaluation-1 water MB
is `0.313756` versus Flow `0.31375`. The controlled route improves `50 -> 10` substeps and
`4.39 -> 0.78 s`, but a direct one-day solve still exceeds the held 20-update cap and final
outputs are not yet Flow-close. WATER-005 reduces the rounded-SWOF evaluation-1 matrix difference
to `.558%` and controlled FIM work to five substeps, but the fixed direct-day cap still fails.
See
`docs/SOLVER_COMPARISON_SUMMARY.md` and
`docs/FIM_OPM_CONVERGENCE_EXECUTION_PLAN.md`; the historical narrative below is retained for
provenance.

Last full rewrite: 2026-07-05; current decision frontier reconciled 2026-07-13. Older baseline and
gap sections below remain useful history but are superseded for execution by
`docs/FIM_OPM_CONVERGENCE_EXECUTION_PLAN.md`. Bundle N section + gap reprioritization added 2026-07-10; gap #3
updated with the late-window trace diagnostic finding 2026-07-11; gap #3 closed out (Bundle W
evaluated, not promoted) and new gap #4 (reservoir CNV plateau) added 2026-07-11; gap #4 updated
2026-07-12 with the `FIM-DIAG-003` D0-D5 diagnostic verdict (H1 confirmed, H2/H3 refuted,
mechanism located but not yet fixed; `FIM-NEWTON-008` promoted); **gap #4 CLOSED 2026-07-12**
(`FIM-BUNDLE-X` producer-fraction fix, heavy case `18,015 → 16` substeps under
`OpmAligned`+`nested_well_solve`, `52 → 25` under default Legacy — made unconditional 2026-07-12,
no dev flag remains). Post-X, the residual gap to OPM (heavy: `16` substeps vs OPM's `1`;
bounded `OpmAligned` cases `1.5-4x` costlier than Legacy; gas-rate `OpmAligned` `459` substeps)
is tracked in `docs/FIM_OPM_PARITY_PLAN.md`. Later Y1/Y2 evidence refuted the early attribution
of both failures to the linear stack. Y1a-Y1e
(2026-07-12) chased the gas-rate half of G2 to ground: `well_schur`-reduced systems were hitting
a generic CPR/FGMRES accept-check bug (`gmres_block_jacobi.rs:1651` accepting on the
preconditioned residual alone at `iterations == 0`, before any real correction), fixed and
promoted as `FIM-LINEAR-013` — gas-rate `OpmAligned` `459 → 238` substeps, `linear_bad` `337 →
1`. Does not close G2 (gas-rate is still `238` vs Legacy's `2`) and does not touch G1 (heavy-case
oscillation, still open, tracked as Bundle Y's unstarted `Y1c`). Y1h-Y2a then established the
exact Flow oracle (`6` substeps, Newton `7/5/4/3/4/3`, zero cuts), isolated the first-rung failure
to the injector, refuted direct-vs-iterative linear quality as primary, and found a Newton update
at `Sw=Swc` whose predicted saturation movement is discarded by ResSim's hard projection.

**Current decision frontier (updated 2026-07-24, superseded detail in the execution plan):** the complete Y2 tagged primary-variable lifecycle is
validated default-off and reaches the exact Flow gas substep count. Y2d5 proved that ResSim's
historical fixed-left GMRES recurrence had masked that positive result. The corrected flexible
recurrence is now the product default after the shipped oil-depletion case exposed the same false
residual convergence as a 543-substep/398-linear-retry shelf; the exact 160-step case now has one
substep per report step and zero retries. This is a ResSim algorithm-contract correction, not OPM
linear-stack parity. Exact-gas Newton counts remain above Flow and the heavy
case remains seven substeps versus one. Y2d6 has now source-pinned the actual Flow 2026.04 linear
lifecycle. The next bounded slice is Y2d6a capture payload sufficiency, because current artifacts
lack storage derivatives for true-IMPES and conflate a material operator split: Flow factors fine
ILU on reservoir `J_rr`, applies eliminated well effects in the outer operator, and adds well
pressure contributions separately to CPRW; ResSim factors the explicit Schur matrix. See
`docs/FIM_Y2D6_FLOW_LINEAR_LIFECYCLE_DESIGN.md`. Y2d7/Y2d8 then located a separate, sourced
nonlinear mismatch: Flow holds the gas-RESV surface-to-reservoir conversion at its report-step
regional state, while ResSim recomputes `q/Bg` from the current injector cell each Newton
evaluation. The next bounded work is G4a's coherent surface-rate/control/connection/source
lifecycle design, not a source-only freeze. No outer-only BiCGSTAB swap, partial AMG port,
controller tuning, damping change, or acceptance widening is authorized.

**G4b0 update (2026-07-15):** the first implementation slice is complete and intentionally
inert: parsed `RESV` representation plus a native-only, report-step-frozen
hydrocarbon-PV-weighted `B_g,ref` context. It persists across retries, refreshes only after an
accepted substep, and rejects unsupported topology/control/nested-solve requests before Newton
assembly. No residual, source, primary, control row, assembler, or IMPES behavior changed. The
only authorized next change is G4b1's shared AD/f64 local residual contract; it is not yet a live
convergence or parity result.

**G4b1 update (2026-07-15):** the scoped residual contract is now a single generic f64/AD helper
and has two-pressure value, derivative, and central-FD gates. It preserves the decisive split:
current `B_g` determines the connection/source derivative while only frozen `B_g,ref` determines
the control-u derivative. It is still uncalled by production assembly. Next is an atomic-route
readiness audit, not a partial assembly change or a live comparison.

**G4b2 update (2026-07-15):** audit found that RESV would otherwise execute as the old BHP/q
control. The default-off native flag now stops after valid context capture, before Newton; its
fixture proves no time advance. The complete route inventory is
`docs/FIM_G4B2_ATOMIC_ROUTE_READINESS_AUDIT.md`. Next is its atomic-route design, with no live
comparison authorized.

**G4b2a update (2026-07-15):** the atomic route is now specified in
`docs/FIM_G4B2A_ATOMIC_ROUTE_IMPLEMENTATION_DESIGN.md`; no solver behaviour changed. The design
requires a typed selected surface-u primary, explicit construction BHP inversion, one context
resolver, simultaneous AD/legacy source/perforation/control rows, q-relax/nested exclusion,
route-aware scaling/trace, and exact Schur/FD/parity gates. The pre-Newton block remains until
that entire route lands; the next slice is non-live implementation, not a Flow comparison.

**G4b2b0 scaffold (2026-07-15):** context-to-assembler plumbing, selected rows, route-aware
scaling, and focused AD/legacy/u-column tests now exist behind the retained safety block. It is
not a completed atomic route: the surface primary still occupies a q-named state slot and the
legacy derivative is not yet independently analytic. The full source-row FD oracle also needs
isolation from accumulation. No live RESV run is authorized.

Use this file for:

- current implementation state
- current baselines (with exact replay commands)
- current blockers and the recommended next steps
- canonical validation and diagnostic entry points

Do not use this file as a detailed experiment log. Active reproductions and temporary hypotheses
belong in `docs/FIM_CONVERGENCE_WORKLOG.md`. Do not use this file as an experiment index —
promoted/reverted/refuted/open levers belong in `docs/FIM_EXPERIMENT_REGISTRY.md` (search it **by
mechanism name**, not just target case, before proposing any solver change; see the
`FIM-NEWTON-007`→`FIM-DAMP-004` lesson).

## Current State (2026-07-05)

FIM ships in the user path since `b88ee28` (2026-07-24): gas/three-phase scenarios default to FIM,
oil/water scenarios default to IMPES, except `wf_capillary` and `sweep_combined`, which default to
FIM; `wf_numerics` offers IMPES and FIM side by side
(`docs/FIM_DEFERRED_BACKLOG.md` for what remains deferred). The solver is
now substantially OPM-aligned, assembled over Phases 0-11:

- **Assembly**: exact AD Jacobian (`fim/assembly_ad.rs`) is the live path; the legacy
  hand-derivative assembler is kept `#[cfg(test)]` as the bit-parity oracle. Parity gates:
  `cargo test --manifest-path src/lib/ressim/Cargo.toml assembly_ad`.
- **Linear stack** (OPM-shaped but not yet the complete shipped `cprw` lifecycle):
  loose relative tolerance `5e-3` with iteration budget `20` (`FIM-LINEAR-008`), block-ILU0 fine
  smoother on natural 3x3 cell blocks (Step 10.2), quasi-IMPES CPR pressure restriction
  (`FIM-LINEAR-005`), well-BHP/perforation-rate Schur elimination each Newton iteration
  (`FIM-LINEAR-010`, `fim/linear/well_schur.rs` — OPM's `StandardWellEquations` shape).
- **Newton globalization**: OPM-ported oscillation detector + persistent relaxation scalar,
  covering all five equation families including well/perforation (`FIM-NEWTON-001`/`006`);
  Appleyard damping with fw-inflection trust region at `k=1.25` (`FIM-DAMP-004`); site-keyed
  history stabilization kept (measured tighter than the OPM scalar at its sites,
  `FIM-NEWTON-002`).
- **Offline solver lab** (Phase 9): env-gated capture of real failing linear systems
  (`FIM_CAPTURE_DIR`, `fim/linear/capture.rs`, `fim-capture-v2` format) + full-solve comparison
  tests over captured corpora (`fim/linear/solver_lab.rs`, `#[ignore]`d). New linear-solver
  hypotheses get tested here in seconds before any live change — this is mandatory workflow, not
  optional (`fim-solver-debug` skill).

## Bundle N: OPM-shaped nonlinear layer (2026-07-07..10) — built, evaluated, NOT promoted

The full OPM nonlinear layer (CNV/MB acceptance with relaxed tiers, per-cell `dsMax`/`dpMaxRel`
chopping incl. a `dbhp-max-rel` well-BHP chop, `pid+newtoniteration` controller, OPM
linear-failure handling, deletion of the Legacy compensating-mechanism stack) is fully
implemented behind `FimNonlinearFlavor::OpmAligned` — **default `Legacy`, verified bit-identical
no-op on every checkpoint** (`setFimOpmAlignedNonlinear` wasm setter / `--opm-aligned`
diagnostic flag). Design + per-checkpoint evidence: `.archive/docs/FIM_BUNDLE_N_DESIGN.md`; registry row
`FIM-BUNDLE-N` (**REWORK REQUIRED**).

Outcome in one paragraph: the ported mechanisms each did their job in isolation — per-cell
chopping fixed the measured MB-stall (95% of Newton solve attempts now reach a state OPM's full
rules would accept, vs 48% under Legacy damping), and the bounded cases improved checkpoint over
checkpoint once three Legacy leftovers and one real N5 bug were found and fixed via log
forensics. But the §5 end-metric evaluation on the heavy case failed decisively: **18,002
substeps vs the ≤35 gate** (native `--release`, verified twice, not a tracing artifact — trace
overhead isolated separately). The pathology: once the producer pins at its BHP limit near
steady state, a well/perforation residual that does NOT shrink with dt forces `iters=20` every
substep, and the OPM-ported controller compounds `growth=0.4` into a dt collapse
(`min_dt≈1e-7` days). Verified against OPM source: OPM structurally cannot hit this because
well-control switching resolves inside a *nested well iteration*
(`WellInterface::iterateWellEquations`) invisible to the outer count feeding its controller;
ResSim's flat single-level Newton loop (wells Schur-eliminated at the linear level only, Phase
11) has no equivalent. Two follow-up fixes were ruled out honestly: iteration-count decoupling
(no-op by code inspection — N1 already counts reservoir-only convergence) and the verbatim
`dbhp-max-rel` BHP chop (zero effect, bit-identical rerun — BHP is not the oscillating
variable). The actual oscillating quantity is still unidentified; candidates are the
perforation-rate variable and ResSim's own `relax_well_state_toward_local_consistency`
post-processing (no OPM counterpart, never examined).

Two independent investigations now converge on the same conclusion — the old Phase 8/9
"Hypothesis A" (linear-solver angle) and this §5 failure (controller angle): **the deepest
remaining architecture gap to OPM is the missing nested well-equation solve**, not any
mechanism's tuning. Known OpmAligned fidelity gap recorded for that future work: N1 acceptance
currently has no counterpart of OPM's `getWellConvergence` (`tolerance-wells=1e-4`) — OPM gets
away with a light well check because its inner well solve converges wells by construction each
outer iteration.

Current `OpmAligned` numbers for reference (all with Legacy defaults unaffected): `22x22x1` =
12 substeps/1 retry, `23x23x1` = 12/1 (Legacy: 4/2 each — close on attempts, not yet better),
heavy `12x12x3` = 18,002 (Legacy: 32). Wall-clock under `OpmAligned` is additionally dominated
by the per-iteration preconditioner rebuild — the independent 24x factor Bundle P addresses.

## Current Baselines (re-derived 2026-07-05, commit `43c6a1d`; heavy case superseded 2026-07-10, see below)

Heavy target case:

```
node scripts/fim-wasm-diagnostic.mjs --preset water-pressure --grid 12x12x3 --steps 1 --dt 1 --diagnostic summary --no-json
→ substeps=32 accepts=31+4+1764 retries=0/13/0 hotspot_newton_caps=7 retry_dom=nonlinear-bad:water@1215
```

**Superseded 2026-07-10 by `FIM-LINEAR-011`** (coarse-factorization cost lever, `PRESSURE_DIRECT_SOLVE_ROW_THRESHOLD` `512→300`): the heavy case (432 coarse rows) moved from the explicit dense inverse onto the already-production BiCGStab+ILU0 coarse path. This is a linear-solver cost/precision change, not a nonlinear-controller change, so the substep trajectory shifted (this case is known chaos-sensitive to solver precision, cf. the `k`-sweep in Task #37):

```
node scripts/fim-wasm-diagnostic.mjs --preset water-pressure --grid 12x12x3 --steps 1 --dt 1 --diagnostic summary --no-json
→ substeps=52 (new "mixed" retry class), wall-clock 36.9s→6.8s (5.4x faster)
```

Fine-dt FOPT physics gate re-checked under the new config: `3847.59` vs OPM's `3826.12` (+0.56%) — **better** than the currently-accepted bundle's own +1.50% (`3883.47`, `k=1.25`/`FIM-DAMP-004`). Full comparison and gate results: `docs/FIM_CONVERGENCE_WORKLOG.md` "Coarse-factorization cost lever (2026-07-10)"; registry row `FIM-LINEAR-011` (PROMOTED).

Control matrix (must stay bit-identical under any solver change not explicitly about them; reconfirmed bit-identical under `FIM-LINEAR-011` on all 5 non-heavy cases below, including `22x22x1`, whose 484 coarse rows also crossed the new 300-row threshold):

```
water-pressure 20x20x3 dt=0.25 → substeps=8,  retries=0/3/0
water-pressure 22x22x1 dt=0.25 → substeps=4,  retries=0/2/0
water-pressure 23x23x1 dt=0.25 → substeps=4,  retries=0/2/0
gas-rate       20x20x3 dt=0.25 → substeps=2,  retries=0/1/0
gas-rate       10x10x3 dt=0.25 x6 steps → 2 substeps/step steady state
```

Historical heavy-case trajectory for context: `26` (pre-Phase-10, tight-tolerance era) → `59`
(Phase 10 bundle alone) → `160` (+ well elimination alone) → `62` (+ OSC-DETECT widening) → `32`
(+ `k=1.25`). The remaining `32` vs `26` gap is not directly comparable substep-for-substep —
the current bundle does far cheaper linear solves per substep — but no controlled wall-clock
comparison against the pre-Phase-10 configuration has been recorded.

The dominant remaining retry pattern on the heavy case (`water@1215` local-plateau retry ladders,
`DAMPING FAILED — invalid bounded Appleyard candidate`) is **understood and benign**: a genuine
local steady-state region colliding with intentionally-strict entry/zero-move acceptance gates;
the ladder resolves it correctly by dt-halving. Do not "fix" it locally — three attempts all
regressed (`FIM-NEWTON-007`), root cause is the single-global-scalar damping architecture.

## Known Open Gaps (priority order)

1. **`k=1.25`'s ~1.5% fine-dt FOPT drift vs. OPM is accepted, not pursued further (user decision,
   2026-07-06).** Measured 2026-07-06: current-bundle `k=1.25` fine-dt FOPT is `3883.47` vs. OPM's
   converged reference `3826.12` (+1.50%), vs. April's validated `3826.36` (+0.01%); isolated via a
   same-bundle `k=1.2` rerun (`3845.38`, +0.50%) into a ~0.5pp bundle-level cost (Phase 10/11
   tolerance/budget/block-ILU0/well-elim, never fine-dt-checked when promoted) plus a further
   ~1.0pp from `k=1.25` itself. User call: 1% is not material given the current overall gap to OPM
   Flow (~2.5 Newton iters/step, zero cuts — ResSim is far from that regardless of this ~1%); do
   not spend further sessions fine-tuning `k` or chasing this specific drift. `k=1.25` stays live.
   See `docs/FIM_CONVERGENCE_WORKLOG.md` "Task #38 (continued)" for full numbers. **Do not reopen
   this gap without new evidence that the drift has grown or that it's blocking something else** —
   prioritize the larger architectural gaps below instead.
2. **The 738x wall-clock gap to OPM Flow: measured (Task #41), partially addressed, partially blocked.**
   The ~30x nonlinear factor was attacked by Bundle N (section above): mechanisms validated,
   end-to-end promotion blocked by the flat well/reservoir coupling. The ~24x per-iteration
   factor (preconditioner rebuilt every Newton iteration = 89% of wall-clock) split into two
   independent sub-levers: **reuse** (`FIM-BUNDLE-P`, REFUTED at P0 2026-07-10 — no fixed
   reuse interval is failure-free, not even `k=1`) and **cheaper fresh build**
   (`FIM-LINEAR-011`, PROMOTED 2026-07-10 — the coarse block's explicit dense inverse, not its
   ILU0 setup, was the dominant cost; BiCGStab+ILU0, already production code above the old
   512-row threshold, is 100-170x cheaper with zero convergence failures on 599 captured
   systems; threshold lowered `512→300`). Systems below that threshold kept the dense inverse
   until `FIM-LINEAR-016` (2026-12-23, #264) gave them a sparse LU. Net effect of `FIM-LINEAR-011`: heavy-case wall-clock `36.9s→6.8s`
   (5.4x), independent of and stacking with whatever Bundle N eventually resolves on the
   nonlinear side. Remaining unaddressed cost within the ~24x factor: nothing further scoped;
   the reuse half of the lever is closed unless a materially different invalidation scheme is
   proposed (see `FIM-BUNDLE-P`'s retry condition).
3. **Nested well-equation solve ("Bundle W") — COMPLETE, mechanism validated, NOT PROMOTED.**
   Phase 8/9's "Hypothesis A" and Bundle N's §5 failure independently converged on ResSim's flat
   well/reservoir Newton coupling as a root blocker; `FIM-DIAG-002` (2026-07-11) diagnosed the
   exact mechanism (a persistent per-iteration disagreement between the raw Newton correction and
   `relax_well_state_toward_local_consistency`'s independently-derived rate, not a classical
   oscillation); `.archive/docs/FIM_BUNDLE_W_PLAN.md` (W0-W5, all complete 2026-07-11) built and evaluated
   the fix. **Result**: the diagnosed standoff is genuinely fixed — a windowed trace on the real
   heavy-case trajectory confirms the well residual converges to machine epsilon within one
   iteration (was floored at a non-vanishing ~5e-5). **But the heavy-case `≤35`-substep gate
   still fails** (`18,015` substeps, essentially unchanged from the `17,990` pre-fix baseline):
   fixing the well side exposed a *second, previously-masked* reservoir-side CNV/MB entry-
   criterion plateau (gap #4 below) that now drives the identical `iters=20`/dt-collapse pattern
   for a different reason. `nested_well_solve` stays in the tree, default off, fully validated —
   the disposition mirrors Bundle N's own (real mechanism, insufficient alone). Full result:
   `.archive/docs/FIM_BUNDLE_W_PLAN.md` §6 W4/W5; `docs/FIM_CONVERGENCE_WORKLOG.md` "Bundle W checkpoint
   W0-W5"; registry `FIM-BUNDLE-W`.
4. **Reservoir-side CNV/MB entry-criterion plateau under `OpmAligned` (new, `FIM-DIAG-003`,
   first observed 2026-07-11).** Exposed by closing gap #3: once wells stopped being the
   bottleneck, a heavy-case substep's `cnv`/`mb` values (`≈6.1e-5`/`≈1.4e-7`) were found frozen
   —unchanged past the 4th significant digit — across ~19 Newton iterations, only accepted via
   the final-iteration relaxed tier. Consistent with (not proven identical to) the already-
   documented "benign" Legacy `water@1215` plateau below — a genuine near-steady-state region
   colliding with strict acceptance criteria, but manifesting through the `OpmAligned` CNV entry
   criterion rather than Legacy's Appleyard-damping retry ladder. Sharpened by the 2026-07-11
   week retrospective (worklog): **MB alone binds** (CNV passes by 160x; MB fails strict by
   1.41x, frozen = an invariant point of the iteration map), tiers verified identical to OPM's
   pinned source — so OPM's MB genuinely converges below `1e-7` here where ours cannot.
   **Diagnostic complete (`.archive/docs/FIM_DIAG_003_PLAN.md` D0-D5, closed 2026-07-12), verdict
   unanimous: H1 (displaced standoff into well-cell MB rows) CONFIRMED, H2 (linear-precision
   floor) and H3 (MB formula fidelity) REFUTED.** D1's binding-cell trace: 100% of the frozen-MB
   iterations bind at the producer's own perforation cell (91%) or its immediate neighbor (9%),
   unaffected by forcing exact linear solves. D2's line-by-line audit of the MB/CNV formula
   against the pinned OPM source found no fidelity bug (independently found and fixed a small,
   orthogonal off-by-one, `FIM-NEWTON-008`: `OPM_NEWTON_MIN_ITERATION_INDEX` `1→2`). D3's OPM
   Flow oracle run (new tracked deck `opm/reference-decks/water-heavy-step1/`): solves the whole
   interval in one 11-iteration Newton solve, its own MB trajectory transits the exact magnitude
   ResSim is frozen at with one clean further iteration (2-3 order-of-magnitude drop) — proving
   the zone is not an inherent numerical floor. D4 averted a false "win" (Legacy+
   `nested_well_solve` on the heavy case looks better on the raw substep ledger but is a genuine
   regression once `real_accepted_substeps` is read correctly) and retracted the stale
   "`22x22x1` regression" claim (does not reproduce at current HEAD).

   **GAP CLOSED (`.archive/docs/FIM_BUNDLE_X_PLAN.md`, `FIM-BUNDLE-X`, PROMOTED 2026-07-12).** `FIM-BUNDLE-X`'s
   own X0 checkpoint measured (not assumed) where first-order consistency actually breaks, and
   found a *different* root cause than the well-update-ordering hypothesis H1's framing implied:
   `perforation_control_cells` (`fim/wells.rs:822`) fed a producer's phase-fraction calculation a
   **3x3 areal-neighborhood mobility window** instead of the perforated cell's own mobility
   (injectors already got single-cell treatment) — a pre-FIM, pre-OPM-alignment design (`git log
   -S "producer_control_state"` → `d824f4f`) mirrored unexamined into the FIM/AD layer. OPM's
   `WellInterface::getMobility` uses only the single connected cell for every well, confirmed by
   source read. Near a pre-breakthrough producer (the heavy case's exact scenario — corner
   producer, `sw` pinned at the connate floor with `krw=0` there, but its 3x3 neighborhood
   included cells that had started to see the front), the neighborhood-blended fraction
   manufactured a small water withdrawal debited entirely against a cell whose only effective
   lever (`dsw`) was legitimately clamped — the actual invariant-point generator; the well-update
   override the original H1 framing suspected was real but secondary, not primary (confirmed by
   testing the fix with and without `nested_well_solve`: identical result either way).

   **Fix** (`perforation_control_cells`'s producer branch restricted to the single perforated
   cell, matching the injector branch and OPM exactly — **unconditional**, no dev flag, per
   user decision 2026-07-12): heavy case (Legacy, the default flavor) **`52 → 25` substeps**;
   under `OpmAligned`+`nested_well_solve` (X1's own measurement behind the now-deleted flag)
   **`18,015 → 16`** (~1126x, `1235.5s → ~3s`) — the fix is flavor-independent, a physics-formula
   correction, not a Newton-loop-specific patch. Deleting the flag surfaced and fixed a *second*,
   independent duplicate of the same bug in `producer_control_state` (feeds the legacy assembler
   and `reporting.rs`'s water-cut reporting) — caught immediately by the `assembly_ad`/legacy
   parity gate failing on the first post-removal rebuild, fixed in lockstep. Full gate green
   throughout (control matrix — every non-heavy case's substep count bit-identical to the
   pre-fix baseline, only 4th-sig-fig production-number drift — parity 10/10, locked smoke 3/3,
   `validate-solver-coverage.sh fim` 9/9 + `shared` 14/14, BL benchmarks 3/3); D3 oracle
   re-comparison shows the fixed trajectory reaching the same `dt≈0.185`-`0.259`-class steps OPM
   holds, now in single-digit iteration counts. A second, independently-discovered case
   (`water-medium-6step`) with the identical pathology also resolves cleanly. Full writeup:
   `docs/FIM_CONVERGENCE_WORKLOG.md` "Bundle X checkpoint X0"/"X1"/"X3"/"X4".

   **One thing this does NOT close, tracked separately**: the bounded-case cost tradeoff
   (`OpmAligned` still costs more retries than Legacy on the already-easy cases — pre-existing,
   confirmed unrelated/unchanged by this fix, never `FIM-BUNDLE-X`'s scope) still blocks
   `OpmAligned`+`nested_well_solve` from becoming the *default* flavor. `min_strict_mb_iter`
   remains out of scope regardless — it was never the fix.
5. **AMG coarse solver for CPR ("Bundle C", `FIM-LINEAR-006`)** — still deferred, and the Task
   #41 traces confirm the deferral: coarse-stage per-application quality is already ~1e-7 at
   current sizes. AMG is a scale-up item, not part of closing the current measured gap.
6. **Variable substitution** (regime switching inside Newton; `.archive/docs/FIM_OPM_GAP_ANALYSIS_SPE1.md`
   gap #5) — deliberately excluded from Bundle N; candidate follow-on after the well-coupling
   question settles.

## Canonical Sources

- Experiment registry / anti-repeat ledger (**check first, by mechanism name**):
  `docs/FIM_EXPERIMENT_REGISTRY.md`
- Active investigation log (Phase 9 onward): `docs/FIM_CONVERGENCE_WORKLOG.md`
- Strategy: `docs/FIM_OPM_ALIGNMENT_STRATEGY_2026-04-26.md` (95%-track-OPM policy, Bundle A/B/C
  sequencing + 2026-07-05 status), `.archive/docs/FIM_OPM_GAP_ANALYSIS_SPE1.md` (gap decomposition +
  2026-07-05 triage)
- Archives: `.archive/docs/FIM_CONVERGENCE_ARCHIVE_2026-04-08_to_2026-07-03.md` (shelf investigations,
  AD cutover, Phases 5-8), `.archive/docs/FIM_CONVERGENCE_ARCHIVE_2026-03_to_2026-04-06.md`,
  `.archive/docs/FIM_HISTORY_2026-03.md`
- CPR/AMG design skeleton: `.archive/docs/FIM_CPR_IMPROVEMENT_PLAN.md`
- Workflow: `.claude/skills/fim-solver-debug/SKILL.md` (control matrix, promotion discipline,
  known-reverted lever classes)

## Locked Day-to-Day Baseline

Fast smoke set (run before committing any FIM change):

- `cargo test --manifest-path src/lib/ressim/Cargo.toml drsdt0_base_rs_cap_flashes_excess_dissolved_gas_to_free_gas -- --nocapture`
- `cargo test --manifest-path src/lib/ressim/Cargo.toml spe1_fim_first_steps_converge_without_stall -- --nocapture`
- `cargo test --manifest-path src/lib/ressim/Cargo.toml spe1_fim_gas_injection_creates_free_gas -- --nocapture`

Deeper convergence work: rebuild wasm first (`bash scripts/build-wasm.sh`), then use
`scripts/fim-wasm-diagnostic.mjs` (`--diagnostic summary|outer|step`). Full command set and
reading guide: `fim-solver-debug` skill. Offline linear-solver hypotheses: capture a corpus with
`FIM_CAPTURE_DIR=<dir> cargo test --release --lib -- --ignored repro_water_pressure_12x12x3`,
then run the `solver_lab_*` tests against it.

## Current Working Rules

- Search `docs/FIM_EXPERIMENT_REGISTRY.md` **by mechanism name and by file** before proposing any
  convergence change; respect each row's `Retry only if` condition.
- Offline lab before live change for anything in `fim/linear/`; full control matrix + locked
  smoke before promoting anything.
- One registry row per lever, honest verdict either way; negative results are recorded, not
  discarded.
- Keep GitHub Issues scoped to outcomes and acceptance criteria; long experiment narratives go to
  the registry/worklog. `TODO.md` is only the stable issue-dashboard landing page.
- Systemic steer (user, standing): track OPM's overall approach consistently rather than fixing
  mechanisms piecemeal — individually-correct local fixes on an OPM-inconsistent base have
  repeatedly regressed (`FIM-NEWTON-005`/`007`, `FIM-LINEAR-001`/`009`).
