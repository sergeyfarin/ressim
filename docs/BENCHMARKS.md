# Benchmarks

The current benchmark scorecard: every external or analytical reference ResSim is graded against,
the acceptance band, and the error measured on a committed revision. **Owning documents** hold the
case definitions, methodology and history; this page holds only the current numbers and how to
replay them.

**Every number in a table here is generated** (#54). The tests and scripts behind each section
write records; `scripts/benchmarks.sh update` collects them into
[`benchmarks/benchmarks.json`](benchmarks/benchmarks.json), stamps each section with the commit it
was measured on, and rewrites the blocks between `GENERATED` markers. Never edit a generated
block by hand; `bash scripts/benchmarks.sh render --check` fails when the page and the records
disagree.

```bash
bash scripts/benchmarks.sh check            # measure everything, compare with the records (~2-3 min)
bash scripts/benchmarks.sh update           # re-measure and re-record, on a committed tree only
bash scripts/benchmarks.sh check --tier fast   # without OPM Flow or flowexp_comp
bash scripts/benchmarks.sh update --only spe1  # one section
```

`check` fails when a banded error grows by more than a tenth of its band or leaves it, or when a
recorded measurement is no longer produced. Any other change is listed, to be recorded
deliberately with `update` in the commit that caused it. A section run without a reference
simulator it needs (Flow, `flowexp_comp`) keeps its previous records and stamp.

Tolerances are acceptance criteria with deliberate headroom over the measured error. They live in
the tests, and the records carry them from there. They are not tuned to the build and are not to
be widened to make a change pass. A regression that breaks one is a physics or solver finding.

## Summary

Per section, the banded criterion closest to its band and how much of the band it uses, and the
largest gap to a reference that solves the same discrete model. That gap is usually unbanded, so
it is never the tightest criterion, and it can be the larger error (see Signals for all of them).

<!-- GENERATED:summary -->
| Area | Reference | Tightest criterion | Band | Band used | Largest same-model gap | Measured on |
|---|---|---|---|---|---|---|
| 1D waterflood breakthrough | Buckley-Leverett + Welge | BL-Case-A nx=24: breakthrough_rel_err 9.54 % | 15.0 % | 64% | — | `b8195f49` |
| SPE1 Case 1, 10 years | Published SPE1 / Flow | 10x10x3: gor_rel_err 2.13 % | 12.0 % | 18% | 20x20x3: vs_flow.WGOR_rel_err -6.46 % (tracked) | `b8195f49` |
| Three-phase gas drive and injection | OPM Flow | gas_drive: gor_rel_err 0.85 % | 1.0 % | 85% | gas_drive: vs_jutul.FOPR_rel_err +3.76 % (explained) | `b8195f49` |
| Black-oil depletion column | Grid self-convergence, Flow | IMPES: sat_gas_finest_pair_gap 1.20 % | 1.5 % | 80% | — | `b8195f49` |
| Generated decks, three solvers | OPM Flow, generated decks | no banded criterion | — | — | water-heavy-step1: sparse.cum.FWPT 99.34 % (explained) | `3d333024` |
| Native vs wasm bindings | Each other | buckley-impes (IMPES): cells_max_abs_diff 0 abs | 1e-09 abs | 0% | — | `b8195f49` |
| FIM convergence, long horizons | Substeps per report step | no banded criterion | — | — | — | `20f0f06c` |
| Compositional, matched timestep | OPM flowexp_comp | depletion BHP: worst_pressure_diff 0.00951 bar | 0.02 bar | 48% | depletion BHP: cum_production_worst_component_rel_err +0.09 % | `b8195f49` |
| Second simulator on the same decks | JutulDarcy vs Flow and FIM | no banded criterion | — | — | sweep-areal: fim_vs_jutul.final_FOPR_rel_err -4.85 % (explained) | `b8195f49` |
<!-- /GENERATED:summary -->

## Signals

What should change priorities, computed from the committed records and
[`benchmarks/explained.json`](benchmarks/explained.json). An entry there marks a signal as
`explained` (the mechanism and evidence are written up where `ref` points) or `tracked` (an open
issue owns it). An unexplained, untracked gap needs an issue. Staleness depends on the current
commit, so it is not on this page: `python3 tools/benchmarks/benchmarks.py signals` prints it
together with everything below, and `benchmarks.sh check` warns about it.

**Nightly signals.** On the development machine, a user crontab entry runs
`scripts/benchmarks-nightly.sh` from the main checkout. The script runs the full tier on canonical
`master` in its own worktree (`~/.cache/ressim-nightly`), then the SPE5 Case 1 gate
(`validate-compositional.sh spe5`), and publishes the drift check, the SPE5 result and the signals to
the pinned issue [#56, "Benchmark signals (nightly)"](https://github.com/sergeyfarin/ressim/issues/56).
On a state change, it posts a comment before recording the new state. A failed comment leaves the
published state available for comparison on the next run. A failed edit after a successful comment
can lead to a repeat notification.
`NIGHTLY_DRY_RUN=1` prints the issue body without posting it.

The script exits with an error if #56 is missing, closed, or renamed, or if a GitHub command fails.
Cron sends these errors only to `~/.cache/ressim-nightly/cron.log`. The issue's **Last run** field
shows when its report was last refreshed.

<!-- GENERATED:signals -->
**Same-model gaps** — the reference solves the same discrete model, so a difference over 1 % (or 0.5 bar) is a finding until explained. 0 unexplained and untracked, 10 tracked, 45 explained.

`cross_solver` cumulative rows are absolute relative differences (`abs(a-b)/abs(b)` in `compare_small_direct.py`) and do not assert a direction.

| Section | Case | Metric | Value | Where | Status |
|---|---|---|---|---|---|
| spe1 | 20x20x3 | vs_flow.WGOR_rel_err | -6.46 % | t=720 d | tracked: #226; docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | gas-rate-10x10x3 | sparse.cum.FGIT | 7.64 % |  | tracked: #104; FIM_G4_INJECTOR_RESV_LIFECYCLE_DESIGN.md §1–2 |
| cross_solver | gas-rate-10x10x3 | dense.cum.FGIT | 7.64 % |  | tracked: #104; FIM_G4_INJECTOR_RESV_LIFECYCLE_DESIGN.md §1–2 |
| jutul | ow-1d-96 | fim_vs_jutul.final_FOPR_rel_err | -4.50 % |  | tracked: #227; docs/FIM_CONVERGENCE_WORKLOG.md, "JutulDarcy final rates against time-refined Flow" (#219) |
| jutul | ow-1d-96 | fim_vs_jutul.final_FWPR_rel_err | +1.35 % |  | tracked: #227; docs/FIM_CONVERGENCE_WORKLOG.md, "JutulDarcy final rates against time-refined Flow" (#219) |
| jutul | ow-2d-12x12 | fim_vs_jutul.final_FOPR_rel_err | -3.31 % |  | tracked: #227; docs/FIM_CONVERGENCE_WORKLOG.md, "JutulDarcy final rates against time-refined Flow" (#219) |
| jutul | ow-2d-12x12 | fim_vs_jutul.final_FWIR_rel_err | +1.13 % |  | tracked: #227; docs/FIM_CONVERGENCE_WORKLOG.md, "JutulDarcy final rates against time-refined Flow" (#219) |
| jutul | ow-2d-12x12 | fim_vs_jutul.final_FWPR_rel_err | +3.00 % |  | tracked: #227; docs/FIM_CONVERGENCE_WORKLOG.md, "JutulDarcy final rates against time-refined Flow" (#219) |
| jutul | sweep-crossflow | fim_vs_jutul.final_FOPR_rel_err | -3.48 % |  | tracked: #227; docs/FIM_CONVERGENCE_WORKLOG.md, "JutulDarcy final rates against time-refined Flow" (#219) |
| jutul | wf-gravity-stability | fim_vs_jutul.final_FOPR_rel_err | -4.31 % |  | tracked: #227; docs/FIM_CONVERGENCE_WORKLOG.md, "JutulDarcy final rates against time-refined Flow" (#219) |
| spe1 | 10x10x3 | vs_flow.WGOR_rel_err | -1.14 % | t=720 d | explained: BLACK_OIL_VALIDATION.md §1 (#57) |
| three_phase | gas_drive | oil_rate_rel_err | +3.19 % | t=20 d | explained: THREE_PHASE_VALIDATION.md §2 (#55) |
| three_phase | gas_drive | vs_jutul.FOPR_rel_err | +3.76 % | t=20 d | explained: THREE_PHASE_VALIDATION.md §2 (#55) |
| three_phase | gas_drive | jutul_vs_flow.FOPR_rel_err | -2.10 % | t=10 d | explained: THREE_PHASE_VALIDATION.md §2 (#55) |
| cross_solver | ow-1d-96 | sparse.cum.FWPT | 3.40 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | ow-1d-96 | sparse.cum.FWIT | 1.87 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | ow-1d-96 | dense.cum.FWPT | 3.40 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | ow-1d-96 | dense.cum.FWIT | 1.87 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | ow-2d-12x12 | sparse.cum.FOPT | 1.16 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | ow-2d-12x12 | sparse.cum.FWPT | 4.36 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | ow-2d-12x12 | sparse.cum.FWIT | 1.73 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | ow-2d-12x12 | dense.cum.FOPT | 1.16 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | ow-2d-12x12 | dense.cum.FWPT | 4.36 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | ow-2d-12x12 | dense.cum.FWIT | 1.73 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | sweep-areal | sparse.cum.FWPT | 2.58 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | sweep-areal | sparse.cum.FWIT | 1.86 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | sweep-areal | dense.cum.FWPT | 2.58 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | sweep-areal | dense.cum.FWIT | 1.86 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | sweep-combined | sparse.cum.FWPT | 1.23 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | sweep-combined | sparse.cum.FWIT | 1.09 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | sweep-combined | dense.cum.FWPT | 1.23 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | sweep-combined | dense.cum.FWIT | 1.09 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "FIM honours the user stability limits" (#219) |
| cross_solver | water-heavy-step1 | sparse.cum.FOPT | 47.38 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-heavy-step1 | sparse.cum.FWPT | 99.34 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-heavy-step1 | sparse.cum.FWIT | 30.00 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-heavy-step1 | dense.cum.FOPT | 47.38 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-heavy-step1 | dense.cum.FWPT | 99.34 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-heavy-step1 | dense.cum.FWIT | 30.00 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-pressure-20x20x3 | sparse.cum.FOPT | 6.54 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-pressure-20x20x3 | sparse.cum.FWIT | 7.25 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-pressure-20x20x3 | dense.cum.FOPT | 6.54 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-pressure-20x20x3 | dense.cum.FWIT | 7.25 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-pressure-22x22x1 | sparse.cum.FOPT | 4.44 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-pressure-22x22x1 | sparse.cum.FWIT | 4.69 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-pressure-22x22x1 | dense.cum.FOPT | 4.44 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-pressure-22x22x1 | dense.cum.FWIT | 4.69 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-pressure-23x23x1 | sparse.cum.FOPT | 4.36 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-pressure-23x23x1 | sparse.cum.FWIT | 4.64 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-pressure-23x23x1 | dense.cum.FOPT | 4.36 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| cross_solver | water-pressure-23x23x1 | dense.cum.FWIT | 4.64 % |  | explained: opm/reference-decks/small-direct/README.md, "Generated wasm-preset cumulatives are report-step error" (#56) |
| jutul | dep-pvt-lab-report | jutul_vs_flow.final_FGPR_rel_err | -1.31 % |  | explained: opm/reference-decks/small-direct/README.md, "Saturation tables: nodes above S_gc, and a table's own knots" (#55); OPEN_ITEMS_2026-09-21.md §11 |
| jutul | dep-pvt-lab-report | fim_vs_jutul.final_FGPR_rel_err | +1.31 % |  | explained: opm/reference-decks/small-direct/README.md, "Saturation tables: nodes above S_gc, and a table's own knots" (#55); OPEN_ITEMS_2026-09-21.md §11 |
| jutul | sweep-areal | fim_vs_jutul.final_FOPR_rel_err | -4.85 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "JutulDarcy final rates against time-refined Flow" (#219) |
| jutul | sweep-areal | fim_vs_jutul.final_FWPR_rel_err | +1.02 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "JutulDarcy final rates against time-refined Flow" (#219) |
| jutul | sweep-vertical | fim_vs_jutul.final_FWPR_rel_err | +1.01 % |  | explained: docs/FIM_CONVERGENCE_WORKLOG.md, "JutulDarcy final rates against time-refined Flow" (#219) |

**Near the band** — more than 70% of an acceptance band used, so one modest regression from failing:

| Section | Case | Metric | Value | Band | Used | Status |
|---|---|---|---|---|---|---|
| three_phase | gas_drive | gor_rel_err | +0.85 % | 1.0 % | 85% | explained: THREE_PHASE_VALIDATION.md §2 (#55) |
| depletion | IMPES | sat_gas_finest_pair_gap | +1.20 % | 1.5 % | 80% | explained: depletion_grid_convergence.rs, FINEST_PAIR_TOLERANCE_SAT_GAS (#11) |
| depletion | FIM | sat_gas_finest_pair_gap | +1.20 % | 1.5 % | 80% | explained: depletion_grid_convergence.rs, FINEST_PAIR_TOLERANCE_SAT_GAS (#11) |

**Loose bands** — criteria using less than 33% of their band would not notice a threefold regression. Tighten one only with a written justification in the same commit.

| Section | Loose, open | Loose, explained | Loosest | Used | Status |
|---|---|---|---|---|---|
| buckley | 2 of 4 | — | BL-Case-A-dt0.50: report_interval_spread | 3.7% | — |
| spe1 | 6 of 6 | — | 10x10x3: plateau_rel_err | < 0.1 % | — |
| three_phase | 5 of 9 | 2 | gas_drive: mb_drift_oil | < 0.1 % | — |
| depletion | 2 of 8 | — | FIM: pressure_finest_pair_gap | 15.5% | — |
| parity | 0 of 18 | 18 | buckley-impes (IMPES): cells_max_abs_diff | < 0.1 % | explained: crates/ressim-py/parity/compare_native.py, TOL |
| compositional | 4 of 8 | 1 | 1D plain: cum_injection_rel_err | 1.9% | — |
<!-- /GENERATED:signals -->

## 1. Buckley–Leverett breakthrough (analytical)

Owning document: [`P4_TWO_PHASE_BENCHMARKS.md`](P4_TWO_PHASE_BENCHMARKS.md). IMPES, 24 cells,
BHP-controlled wells, breakthrough at 1 % water cut, compared with the Welge shock
`PV_BT = 1 / f_w'(S_w,shock)`. The error is signed: negative is early, as expected for first-order
upstream smearing, and refining the grid brings it closer to the reference.

<!-- GENERATED:buckley -->
*Measured on `b8195f49` (clean tree), 2026-12-15.*

| Case | PV_BT sim | PV_BT ref | Rel. error | Band |
|---|---|---|---|---|
| A | 0.5301 | 0.586 | -9.5 % | 15 % |
| B | 0.4647 | 0.5074 | -8.4 % | 15 % |

Grid refinement (breakthrough error; nx = 96 and 192 from `benchmark_buckley_leverett_grid_sweep_replay`):

| Case | nx = 24 | 48 | 96 | 192 |
|---|---|---|---|---|
| A | -9.5 % | -5.5 % | -3.1 % | -1.8 % |
| B | -8.4 % | -4.6 % | -2.6 % | -1.5 % |

Report interval 0.5 → 0.25 d moves breakthrough by A 0.04 %, B 0.18 % (band 1 %).
<!-- /GENERATED:buckley -->

IMPES picks its own substeps, so `dt` is only the report interval, and changing it must not move
breakthrough (`benchmark_buckley_leverett_breakthrough_is_independent_of_report_interval`).
`benchmark_buckley_leverett_grid_refinement_improves_alignment` asserts nx = 24 → 48, and
`benchmark_buckley_leverett_grid_sweep_replay` continues to 192. `wf_numerics` shows the same
convergence in the app over a 40× cell-size range.

```bash
cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib benchmark_buckley -- --include-ignored --nocapture
```

## 2. SPE1 comparative solution

Owning document: [`BLACK_OIL_VALIDATION.md`](BLACK_OIL_VALIDATION.md) §1. Odeh (1981) Case 1,
10×10×3, FIM, 30-day report steps, against the published/Flow series embedded in
`tests/spe1_acceptance.rs`. No solver warnings are allowed at any step.

<!-- GENERATED:spe1 -->
*Measured on `b8195f49` (clean tree), 2026-12-15, flow `flow 2026.10`.*

Against the published series:

| Criterion | Band | Worst measured |
|---|---|---|
| Field average pressure, yearly to 3650 d | 3.0 % | 0.077 % (t=3650 d) |
| Producer oil rate, yearly to 3650 d | 8.0 % | 0.377 % (t=2190 d) |
| Producing GOR, yearly to 3650 d | 12.0 % | 2.130 % (t=730 d) |
| Oil-rate plateau while the reference is on plateau (≤ 730 d) | 0.5 % | 1.4e-07 % (t=730 d) |
| Oil material-balance drift | 1.0 % | 1.6e-04 % (t=3285 d) |
| Gas material-balance drift | 1.0 % | 1.3e-04 % (t=2920 d) |

Characterization against the published 10×10×3 series (no band):

| Grid | p | q_o | GOR |
|---|---|---|---|
| 10x10x3 | 0.09 % | 0.38 % | 2.16 % |
| 20x20x3 | 1.03 % | 6.71 % | 17.04 % |

Against OPM Flow run on the same grid (`tools/opm_flow/spe1_refinement_oracle.py`, 90-day checkpoints, worst signed ResSim − Flow):

| Grid | p | q_o | GOR |
|---|---|---|---|
| 10x10x3 | +0.13 % | -0.35 % | -1.14 % |
| 20x20x3 | +0.44 % | +0.55 % | -6.46 % |
<!-- /GENERATED:spe1 -->

Areal refinement (20×20×3) is a characterization, not a criterion: against the 10×10×3 published
series the refined front breaks through earlier and sharper. Flow shows the same thing when it is
run on the same refined grid, which is why the "vs Flow" columns matter more than the "vs
published" ones there (`BLACK_OIL_VALIDATION.md` §1). The Flow deck is hand-mapped from the
engine setup, not generated from it (unlike §5), so a gap in those columns is either a mapping
difference or a model difference, and is not yet explained.

```bash
cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib spe1_full_horizon_matches_published_reference -- --ignored --nocapture
cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib spe1_areal_refinement_reference_error_replay -- --ignored --nocapture
python3 tools/opm_flow/spe1_refinement_oracle.py --out /tmp/spe1-refinement
```

## 3. Three-phase: solution gas drive and gas injection

Owning document: [`THREE_PHASE_VALIDATION.md`](THREE_PHASE_VALIDATION.md). Both cases share their
PVT table, SCAL, grid and wells with the Flow deck by construction: both Flow decks
(`small-direct/gas-drive-20` and the gas-injection twin `small-direct/go-1d-50`) are written by the
simulator itself (§5). Errors are signed (ResSim − Flow), so a one-sided bias reads as one. The
gas-drive oil-rate and cumulative-oil worsts sit in the first transient and are time
discretization: matched refinement of both simulators to 1-day reports closes them
(`THREE_PHASE_VALIDATION.md` §2, "Where the remaining error sits"). The cumulative-oil bias once
recorded here came from the hand-written deck that `gas-drive-20` replaced (#55).

<!-- GENERATED:three_phase -->
*Measured on `b8195f49` (clean tree), 2026-12-15.*

**Solution gas drive** (`gas_drive`, 20 cells, FIM, 60 × 10 d; signed ResSim − Flow):

| Criterion | Band | Worst measured |
|---|---|---|
| Field average pressure, 11 checkpoints | 1.0 % | +0.238 % (t=20 d) |
| Producing GOR | 1.0 % | +0.854 % (t=50 d) |
| Cumulative surface oil | 3.0 % | -0.925 % (t=20 d) |
| Producer oil rate while reference ≥ 10 Sm³/d | 8.0 % | +3.190 % (t=20 d) |
| Oil material-balance drift | 1.0 % | +3.4e-06 % (t=500 d) |
| Gas material-balance drift | 1.0 % | +1.7e-05 % (t=600 d) |

Against JutulDarcy on the same deck (worst signed difference over the 11 checkpoints; JutulDarcy ignores `STONE2`):

| Pair | p | q_o | GOR |
|---|---|---|---|
| ResSim − JutulDarcy | +0.30 % | +3.76 % | +0.48 % |
| JutulDarcy − Flow | -0.10 % | -2.10 % | +0.37 % |

**1D gas injection** (`gas_injection`'s Flow twin, `small-direct/go-1d-50`; signed):

| Criterion | Band | Worst measured |
|---|---|---|
| Cumulative oil | 0.2 % | +0.003 % (t=300 d) |
| Cumulative gas injected | 0.2 % | -0.040 % (t=200 d) |
| Cumulative gas produced, after breakthrough | 1.5 % | -0.215 % (t=200 d) |

**Gas-front behavior** (20-cell gas flood): breakthrough at 4 d with dt = 1.0 and 4 d with dt = 0.5.
<!-- /GENERATED:three_phase -->

The gas-front bands (breakthrough 2–8 d, ≤ 1.5 d movement when dt is halved, saturation monotone
in space and non-decreasing in time) are asserted by `physics::gas_flood`.

```bash
cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib three_phase_acceptance_error_replay -- --ignored --nocapture
cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib three_phase_gas -- --nocapture
```

## 4. Black-oil depletion grid convergence

Owning document: [`BLACK_OIL_VALIDATION.md`](BLACK_OIL_VALIDATION.md) §2. A 1D column depleted
below its bubble point, 20 × 5 d, at 5, 10, 20 and 40 cells. Pore-volume-weighted pressure [bar]
and free-gas saturation at 100 d. The Flow column is the final report of the small-direct
`bo-1d-10` and `bo-1d-40` decks (§5), which are the same column.

<!-- GENERATED:depletion -->
*Measured on `b8195f49` (clean tree), 2026-12-15, flow `flow 2026.10`.*

| nx | IMPES p / Sg | FIM p / Sg | Flow p / Sg |
|---|---|---|---|
| 5 | 129.0729 / 0.024344 | 129.1347 / 0.024281 |  |
| 10 | 129.7695 / 0.023406 | 129.8382 / 0.023331 | 129.8389 / 0.023330 |
| 20 | 130.1506 / 0.022895 | 130.2193 / 0.022819 |  |
| 40 | 130.3538 / 0.022623 | 130.4212 / 0.022548 | 130.4151 / 0.022556 |

| Solver | Quantity | Worst contraction ratio | Finest-pair gap |
|---|---|---|---|
| IMPES | pressure | 0.547 (≤ 0.8) | 0.16 % (≤ 1.0 %) |
| IMPES | sat_gas | 0.545 (≤ 0.8) | 1.20 % (≤ 1.5 %) |
| FIM | pressure | 0.542 (≤ 0.8) | 0.15 % (≤ 1.0 %) |
| FIM | sat_gas | 0.539 (≤ 0.8) | 1.20 % (≤ 1.5 %) |
<!-- /GENERATED:depletion -->

Both solvers must contract monotonically in every quantity. Agreement with Flow at the same 5-day
step is not accuracy: FIM and Flow share an implicit scheme and its time error (the owning
document compares both against a time-refined Flow run).

```bash
cargo test --release --manifest-path src/lib/ressim/Cargo.toml --lib physics_depletion_ -- --nocapture --test-threads=1
```

## 5. Cross-solver scorecard (small-direct decks)

Owning documents: [`opm/reference-decks/small-direct/README.md`](../opm/reference-decks/small-direct/README.md)
and the committed `scorecard.json`, the regression ratchet for this table (its own bands, its own
`--update`). Every deck under `opm/reference-decks/small-direct/`, plus the five generated wasm
presets (`opm/reference-decks/{gas-rate,water-*}`), all written by the simulator itself, run through
FIM (sparse and dense LU), IMPES and Flow. The wasm presets' large cumulative gaps at their native
report steps are report-step error, except `gas-rate-10x10x3` FGIT, which is tracked in #104 (see
Signals).

<!-- GENERATED:cross_solver -->
*Measured on `3d333024` (clean tree), 2027-01-01, flow `flow 2026.10`.*

| Case | Simulator | Substeps | Newton | Retries / cuts | Wall ms | max \|Δp\| bar | max \|ΔSw\| | max \|ΔSg\| | Cumulatives vs Flow |
|---|---|---|---|---|---|---|---|---|---|
| bo-1d-10 | Flow | 22 | 51 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 23 | 54 | 0 | 7 | 0.0836 | 2.3e-08 | 8.4e-05 | FOPT 2.2e-03 %, FGPT 0.02 % |
|  | ResSim FIM dense | 23 | 54 | 0 | 4 | 0.0836 | 2.3e-08 | 8.4e-05 | FOPT 2.2e-03 %, FGPT 0.02 % |
|  | ResSim IMPES | 25 | — | — | 3 | 0.432 | 1.3e-07 | 0.00049 | FOPT 0.30 %, FGPT 2.56 % |
| bo-1d-20 | Flow | 22 | 52 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 23 | 55 | 0 | 11 | 0.194 | 6e-08 | 7.7e-05 | FOPT 0.01 %, FGPT 0.04 % |
|  | ResSim FIM dense | 23 | 55 | 0 | 9 | 0.194 | 6e-08 | 7.7e-05 | FOPT 0.01 %, FGPT 0.04 % |
|  | ResSim IMPES | 26 | — | — | 7 | 0.429 | 1.3e-07 | 0.00048 | FOPT 0.32 %, FGPT 2.46 % |
| bo-1d-40 | Flow | 23 | 54 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 23 | 57 | 0 | 22 | 0.248 | 7.2e-08 | 0.0003 | FOPT 0.04 %, FGPT 0.07 % |
|  | ResSim FIM dense | 23 | 57 | 0 | 29 | 0.248 | 7.2e-08 | 0.0003 | FOPT 0.04 %, FGPT 0.07 % |
|  | ResSim IMPES | 27 | — | — | 16 | 0.516 | 1.5e-07 | 0.00045 | FOPT 0.27 %, FGPT 2.27 % |
| dep-pvt-al-marhoun | Flow | 480 | 969 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 481 | 971 | 0 | 569 | 0.179 | 4.6e-06 | 3.4e-05 | FOPT 6.2e-09 %, FGPT 0.04 % |
|  | ResSim FIM dense | 481 | 971 | 0 | 861 | 0.179 | 4.6e-06 | 3.4e-05 | FOPT 6.2e-09 %, FGPT 0.04 % |
|  | ResSim IMPES | 536 | — | — | 388 | 1.17 | 1.7e-06 | 0.002 | FOPT 0.00 %, FGPT 1.37 % |
| dep-pvt-correlation | Flow | 480 | 968 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 481 | 969 | 0 | 663 | 0.179 | 4.3e-06 | 3.2e-05 | FOPT 4.2e-09 %, FGPT 0.04 % |
|  | ResSim FIM dense | 481 | 969 | 0 | 862 | 0.179 | 4.3e-06 | 3.2e-05 | FOPT 4.2e-09 %, FGPT 0.04 % |
|  | ResSim IMPES | 540 | — | — | 385 | 0.909 | 9.9e-07 | 0.0016 | FOPT 0.00 %, FGPT 1.21 % |
| dep-pvt-lab-report | Flow | 480 | 970 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 481 | 972 | 0 | 573 | 0.154 | 3.2e-06 | 0.00011 | FOPT 1.8e-09 %, FGPT 0.02 % |
|  | ResSim FIM dense | 481 | 972 | 0 | 860 | 0.154 | 3.2e-06 | 0.00011 | FOPT 1.8e-09 %, FGPT 0.02 % |
|  | ResSim IMPES | 495 | — | — | 337 | 0.572 | 1.2e-06 | 0.00087 | FOPT 0.00 %, FGPT 1.11 % |
| dep-pvt-petrosky-farshad | Flow | 480 | 967 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 481 | 969 | 0 | 581 | 0.179 | 4e-06 | 2.3e-05 | FOPT 3.8e-09 %, FGPT 0.04 % |
|  | ResSim FIM dense | 481 | 969 | 0 | 856 | 0.179 | 4e-06 | 2.3e-05 | FOPT 3.8e-09 %, FGPT 0.04 % |
|  | ResSim IMPES | 539 | — | — | 405 | 0.647 | 9.8e-07 | 0.0008 | FOPT 0.00 %, FGPT 0.88 % |
| gas-drive-20 | Flow | 64 | 139 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 64 | 139 | 0 | 32 | 0.972 | 7.5e-07 | 0.0015 | FOPT 0.36 %, FGPT 0.02 % |
|  | ResSim FIM dense | 64 | 139 | 0 | 27 | 0.972 | 7.5e-07 | 0.0015 | FOPT 0.36 %, FGPT 0.02 % |
|  | ResSim IMPES | 111 | — | — | 98 | 2.22 | 1.8e-06 | 0.0055 | FOPT 4.63 %, FGPT 0.24 % |
| gas-rate-10x10x3 | Flow | 6 | 25 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 19 | 52 | 0 | 346 | 9.1 | 0.00012 | 0.076 | FOPT 0.11 %, FGPT 0.11 %, FGIT 7.64 % |
|  | ResSim FIM dense | 19 | 52 | 0 | 360 | 9.1 | 0.00012 | 0.076 | FOPT 0.11 %, FGPT 0.11 %, FGIT 7.64 % |
|  | ResSim IMPES | 27 | — | — | 671 | 8.44 | 0.00011 | 0.1 | FOPT 0.02 %, FGPT 0.02 %, FGIT 7.03 % |
| go-1d-50 | Flow | 151 | 337 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 159 | 349 | 0 | 126 | 2.14 | 3e-06 | 0.0033 | FOPT 3.1e-03 %, FGPT 0.05 %, FGIT 0.03 % |
|  | ResSim FIM dense | 159 | 349 | 0 | 240 | 2.14 | 3e-06 | 0.0033 | FOPT 3.1e-03 %, FGPT 0.05 %, FGIT 0.03 % |
|  | ResSim IMPES | 213 | — | — | 82 | 12.4 | 8.3e-06 | 0.072 | FOPT 0.81 %, FGPT 0.55 %, FGIT 0.65 % |
| layered-kvkh-0.1 | Flow | 301 | 604 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 393 | 786 | 0 | 2450 | 8.85 | 0.022 | 0 | FOPT 0.03 %, FWPT 0.10 %, FWIT 0.01 % |
|  | ResSim FIM dense | 393 | 786 | 0 | 2407 | 8.85 | 0.022 | 0 | FOPT 0.03 %, FWPT 0.10 %, FWIT 0.01 % |
|  | ResSim IMPES | 516 | — | — | 1279 | 8.69 | 0.099 | 0 | FOPT 0.04 %, FWPT 0.05 %, FWIT 0.01 % |
| layered-kvkh-1 | Flow | 301 | 604 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 355 | 710 | 0 | 2096 | 8.57 | 0.02 | 0 | FOPT 0.03 %, FWPT 0.12 %, FWIT 0.02 % |
|  | ResSim FIM dense | 355 | 710 | 0 | 2043 | 8.57 | 0.02 | 0 | FOPT 0.03 %, FWPT 0.12 %, FWIT 0.02 % |
|  | ResSim IMPES | 520 | — | — | 1307 | 8.36 | 0.084 | 0 | FOPT 0.04 %, FWPT 0.04 %, FWIT 0.01 % |
| ow-1d-50-adverse | Flow | 13 | 33 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 25 | 53 | 0 | 19 | 6.71 | 0.0091 | 0 | FOPT 0.01 %, FWIT 0.01 % |
|  | ResSim FIM dense | 25 | 53 | 0 | 46 | 6.71 | 0.0091 | 0 | FOPT 0.01 %, FWIT 0.01 % |
|  | ResSim IMPES | 28 | — | — | 8 | 6.03 | 0.04 | 0 | FOPT 0.27 %, FWIT 0.28 % |
| ow-1d-96 | Flow | 121 | 259 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 405 | 813 | 0 | 562 | 5.07 | 0.13 | 0 | FOPT 0.52 %, FWPT 3.40 %, FWIT 1.87 % |
|  | ResSim FIM dense | 405 | 813 | 0 | 4115 | 5.07 | 0.13 | 0 | FOPT 0.52 %, FWPT 3.40 %, FWIT 1.87 % |
|  | ResSim IMPES | 632 | — | — | 322 | 7.66 | 0.19 | 0 | FOPT 0.85 %, FWPT 4.78 %, FWIT 2.70 % |
| ow-2d-12x12 | Flow | 40 | 114 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 127 | 259 | 0 | 553 | 21 | 0.13 | 0 | FOPT 1.16 %, FWPT 4.36 %, FWIT 1.73 % |
|  | ResSim FIM dense | 127 | 259 | 0 | 4248 | 21 | 0.13 | 0 | FOPT 1.16 %, FWPT 4.36 %, FWIT 1.73 % |
|  | ResSim IMPES | 227 | — | — | 409 | 24.3 | 0.15 | 0 | FOPT 2.46 %, FWPT 5.95 %, FWIT 3.08 % |
| spe1-10x10x3 | Flow | 124 | 306 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 140 | 345 | 0 | 2177 | 2.36 | 2.6e-05 | 0.039 | FOPT 0.05 %, FGPT 3.8e-03 %, FGIT 6.2e-07 % |
|  | ResSim FIM dense | 140 | 345 | 0 | 2077 | 2.36 | 2.6e-05 | 0.039 | FOPT 0.05 %, FGPT 3.8e-03 %, FGIT 6.2e-07 % |
|  | ResSim IMPES | 202 | — | — | 4727 | 24.1 | 0.00026 | 0.11 | FOPT 3.2e-03 %, FGPT 0.13 %, FGIT 0.27 % |
| spe1-10x10x3-dt10 | Flow | 362 | 752 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 371 | 771 | 0 | 5151 | 3.04 | 3.3e-05 | 0.019 | FOPT 0.04 %, FGPT 0.01 %, FGIT 8.7e-07 % |
|  | ResSim FIM dense | 371 | 771 | 0 | 4276 | 3.04 | 3.3e-05 | 0.019 | FOPT 0.04 %, FGPT 0.01 %, FGIT 8.7e-07 % |
|  | ResSim IMPES | 378 | — | — | 5907 | 14 | 0.00015 | 0.059 | FOPT 0.04 %, FGPT 0.11 %, FGIT 0.10 % |
| spe1-case2-10x10x3 | Flow | 123 | 337 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 199 | 484 | 0 | 3738 | 12.1 | 0.00013 | 0.045 | FOPT 0.24 %, FGPT 0.09 %, FGIT 2.1e-06 % |
|  | ResSim FIM dense | 199 | 484 | 0 | 3348 | 12.1 | 0.00013 | 0.045 | FOPT 0.24 %, FGPT 0.09 %, FGIT 2.1e-06 % |
|  | ResSim IMPES | 374 | — | — | 10791 | 21.6 | 0.00023 | 0.065 | FOPT 0.04 %, FGPT 0.41 %, FGIT 0.30 % |
| spe1-case2-10x10x3-dt10 | Flow | 362 | 751 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 385 | 798 | 0 | 5075 | 3.74 | 4e-05 | 0.03 | FOPT 0.10 %, FGPT 0.04 %, FGIT 4.6e-07 % |
|  | ResSim FIM dense | 385 | 798 | 0 | 4452 | 3.74 | 4e-05 | 0.03 | FOPT 0.10 %, FGPT 0.04 %, FGIT 4.6e-07 % |
|  | ResSim IMPES | 494 | — | — | 8890 | 21.3 | 0.00023 | 0.058 | FOPT 0.08 %, FGPT 0.11 %, FGIT 0.10 % |
| sweep-areal | Flow | 82 | 205 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 962 | 1924 | 0 | 8829 | 19 | 0.16 | 0 | FOPT 0.56 %, FWPT 2.58 %, FWIT 1.86 % |
|  | ResSim FIM dense | 962 | 1924 | 0 | 8411 | 19 | 0.16 | 0 | FOPT 0.56 %, FWPT 2.58 %, FWIT 1.86 % |
|  | ResSim IMPES | 1797 | — | — | 15508 | 20.2 | 0.17 | 0 | FOPT 0.73 %, FWPT 2.60 %, FWIT 1.93 % |
| sweep-combined | Flow | 81 | 275 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 522 | 1044 | 0 | 51753 | 26.7 | 0.22 | 0 | FOPT 0.43 %, FWPT 1.23 %, FWIT 1.09 % |
|  | ResSim FIM dense | 522 | 1044 | 0 | 50301 | 26.7 | 0.22 | 0 | FOPT 0.43 %, FWPT 1.23 %, FWIT 1.09 % |
|  | ResSim IMPES | 2134 | — | — | 167589 | 28 | 0.23 | 0 | FOPT 0.57 %, FWPT 1.35 %, FWIT 1.21 % |
| sweep-crossflow | Flow | 311 | 664 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 598 | 1196 | 0 | 4697 | 2.6 | 0.086 | 0 | FOPT 0.16 %, FWPT 0.91 %, FWIT 0.48 % |
|  | ResSim FIM dense | 598 | 1196 | 0 | 3711 | 2.6 | 0.086 | 0 | FOPT 0.16 %, FWPT 0.91 %, FWIT 0.48 % |
|  | ResSim IMPES | 707 | — | — | 1296 | 4.42 | 0.11 | 0 | FOPT 0.34 %, FWPT 1.60 %, FWIT 0.87 % |
| sweep-vertical | Flow | 301 | 615 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 419 | 838 | 0 | 2549 | 3.95 | 0.044 | 0 | FOPT 0.07 %, FWPT 0.60 %, FWIT 0.38 % |
|  | ResSim FIM dense | 419 | 838 | 0 | 2495 | 3.95 | 0.044 | 0 | FOPT 0.07 %, FWPT 0.60 %, FWIT 0.38 % |
|  | ResSim IMPES | 541 | — | — | 984 | 4.4 | 0.1 | 0 | FOPT 0.38 %, FWPT 1.51 %, FWIT 1.03 % |
| water-heavy-step1 | Flow | 1 | 20 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 103 | 210 | 0 | 1215 | 18.6 | 0.22 | 0 | FOPT 47.38 %, FWPT 99.34 %, FWIT 30.00 % |
|  | ResSim FIM dense | 103 | 210 | 0 | 1191 | 18.6 | 0.22 | 0 | FOPT 47.38 %, FWPT 99.34 %, FWIT 30.00 % |
|  | ResSim IMPES | 132 | — | — | 7270 | 7.58 | 0.23 | 0 | FOPT 49.04 %, FWPT 100.00 %, FWIT 31.35 % |
| water-pressure-20x20x3 | Flow | 1 | 12 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 54 | 108 | 1 | 2227 | 26.2 | 0.17 | 0 | FOPT 6.54 %, FWIT 7.25 % |
|  | ResSim FIM dense | 54 | 108 | 1 | 2119 | 26.2 | 0.17 | 0 | FOPT 6.54 %, FWIT 7.25 % |
|  | ResSim IMPES | 61 | — | — | 5709 | 27.6 | 0.19 | 0 | FOPT 7.18 %, FWIT 7.93 % |
| water-pressure-22x22x1 | Flow | 3 | 17 | 1 |  |  |  |  |  |
|  | ResSim FIM sparse | 52 | 104 | 0 | 599 | 11.5 | 0.085 | 0 | FOPT 4.44 %, FWIT 4.69 % |
|  | ResSim FIM dense | 52 | 104 | 0 | 594 | 11.5 | 0.085 | 0 | FOPT 4.44 %, FWIT 4.69 % |
|  | ResSim IMPES | 71 | — | — | 1869 | 13.6 | 0.12 | 0 | FOPT 5.22 %, FWIT 5.52 % |
| water-pressure-23x23x1 | Flow | 3 | 17 | 1 |  |  |  |  |  |
|  | ResSim FIM sparse | 52 | 104 | 0 | 648 | 11.5 | 0.087 | 0 | FOPT 4.36 %, FWIT 4.64 % |
|  | ResSim FIM dense | 52 | 104 | 0 | 686 | 11.5 | 0.087 | 0 | FOPT 4.36 %, FWIT 4.64 % |
|  | ResSim IMPES | 69 | — | — | 1542 | 13.4 | 0.12 | 0 | FOPT 5.13 %, FWIT 5.46 % |
| wf-capillary | Flow | 201 | 429 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 240 | 493 | 0 | 269 | 0.191 | 0.02 | 0 | FOPT 0.05 %, FWPT 0.31 %, FWIT 0.23 % |
|  | ResSim FIM dense | 240 | 493 | 0 | 1959 | 0.191 | 0.02 | 0 | FOPT 0.05 %, FWPT 0.31 %, FWIT 0.23 % |
|  | ResSim IMPES | 764 | — | — | 357 | 0.479 | 0.051 | 0 | FOPT 0.33 %, FWPT 1.68 %, FWIT 1.27 % |
| wf-gravity-stability | Flow | 135 | 367 | 0 |  |  |  |  |  |
|  | ResSim FIM sparse | 470 | 942 | 0 | 425 | 1.05 | 0.22 | 0 | FOPT 0.18 %, FWPT 0.26 %, FWIT 0.03 % |
|  | ResSim FIM dense | 470 | 942 | 0 | 1323 | 1.05 | 0.22 | 0 | FOPT 0.18 %, FWPT 0.26 %, FWIT 0.03 % |
|  | ResSim IMPES | 532 | — | — | 211 | 1.67 | 0.3 | 0 | FOPT 0.33 %, FWPT 0.43 %, FWIT 0.03 % |
<!-- /GENERATED:cross_solver -->

How to read it: FIM should track Flow's substep count closely and take somewhat more Newton
iterations. IMPES is further from Flow on the waterfloods because it takes explicit steps on a
different scheme, not because it is wrong; the owning README compares all three against
time-refined runs. Wall times are single native runs.

```bash
bash scripts/validate-cross-solver.sh --markdown   # needs flow and its opm.io Python package
```

## 6. Native/wasm parity

`crates/ressim-py` (native, PyO3) against the browser's wasm build on the committed Buckley
fixture: worst absolute difference in cell fields, rate history and grid state. Checkpoint
restore must be bit-identical. Runs in PR CI.

<!-- GENERATED:parity -->
*Measured on `b8195f49` (clean tree), 2026-12-15.*

| Case | Cells | Rates | Grid state | Band |
|---|---|---|---|---|
| buckley-impes (IMPES) | 0 | 0 | 0 | 1e-09 |
| buckley-fim (FIM) | 0 | 0 | 0 | 1e-09 |
| favorable-mobility (IMPES) | 0 | 0 | 0 | 1e-09 |
| adverse-mobility-fim (FIM) | 0 | 0 | 0 | 1e-09 |
| large-impes (IMPES) | 0 | 0 | 0 | 1e-09 |
| coarse-grid (IMPES) | 0 | 0 | 0 | 1e-09 |
<!-- /GENERATED:parity -->

```bash
bash scripts/validate-native-binding.sh
```

## 7. FIM convergence (wasm)

Owning document: [`FIM_STATUS.md`](FIM_STATUS.md). Long horizons, because short runs can hide
fragmentation. Measured through the wasm build with the default nonlinear flavor. Newton counts
accepted substeps; iterations spent in retried attempts are counted separately. Wall times are
single runs, so treat differences under 100 ms as noise; they are never checked for drift. The
linear share covers the whole linear solve, with well elimination and the preconditioner build;
nearly all of the rest is assembly (#267). Since
FIM-DIRECT-001 the linear routing is the same on every target, so these counts are not
wasm-specific (§6).

<!-- GENERATED:fim_wasm -->
*Measured on `20f0f06c` (clean tree), 2026-12-27, node `v24.22.1`.*

| Case | Report steps | Substeps | Ratio | Newton | Retries lin/nonlin/mixed | Newton in retries | FIM ms | Linear + precond. |
|---|---|---|---|---|---|---|---|---|
| water-pressure 20x20x3 dt 0.25 | 20 | 180 | 9.00 | 544 | 0/1/0 | 187 | 12678 | 57% |
| water-pressure 22x22x1 dt 0.25 | 20 | 178 | 8.90 | 544 | 0/0/0 | 180 | 3662 | 56% |
| water-pressure 23x23x1 dt 0.25 | 20 | 185 | 9.25 | 563 | 0/0/0 | 192 | 4220 | 56% |
| water-pressure 12x12x3 dt 1 (heavy) | 20 | 140 | 7.00 | 434 | 0/0/0 | 62 | 2845 | 54% |
| gas-rate 10x10x3 dt 0.25 | 24 | 37 | 1.54 | 152 | 0/0/0 | 36 | 1509 | 30% |
| gas-pressure 10x10x3 dt 0.25 | 20 | 78 | 3.90 | 327 | 0/3/0 | 266 | 4780 | 31% |
| sweep-areal 21x21x1 dt 0.25 | 20 | 184 | 9.20 | 552 | 0/0/0 | 94 | 2462 | 50% |
<!-- /GENERATED:fim_wasm -->

```bash
bash scripts/build-wasm.sh
node scripts/fim-wasm-diagnostic.mjs --preset water-pressure --grid 12x12x3 --dt 1 --steps 20 --diagnostic quiet --json
```

## 8. Compositional engine

Owning document: [`COMPOSITIONAL_VALIDATION.md`](COMPOSITIONAL_VALIDATION.md) §8, C12, declared
2026-09-18. ResSim against OPM `flowexp_comp` on the CO₂/C₁/C₁₀ cases at matched temporal
resolution, from the committed fixtures. The full tier also re-derives those fixtures from a
locally built `flowexp_comp` and checks they still reproduce. The plain 1D deck's band is loose on
purpose: its sub-day `TSTEP`s are where the reference cut extra steps, so matching is approximate
there. In the app the compositional engine runs as `comp_co2_1d`, which plots its own
compositional quantities (#29).

<!-- GENERATED:compositional -->
*Measured on `b8195f49` (clean tree), 2026-12-15.*

| Case | Metric | Measured | Band | Where |
|---|---|---|---|---|
| depletion BHP | worst_pressure_diff | 0.0095 bar | 0.02 bar | t = 2.0 d: 91.7794 vs 91.7889 bar |
| depletion BHP | worst_sg_diff | 0.0181 % | 0.05 % |  |
| depletion BHP | cum_production_rel_err | 0.0407 % | 1.00 % |  |
| depletion BHP | cum_production_worst_component_rel_err | 0.0879 % | 1.00 % | component 2 |
| 1D skin 60 | worst_pressure_diff | 0.0074 bar | 0.02 bar | t = 5.11 d, cell 3: 97.2283 vs 97.2357 bar |
| 1D skin 60 | cum_injection_rel_err | 0.0014 % | 0.05 % |  |
| 1D plain | worst_pressure_diff | 0.0166 bar | 2 bar | t = 19.11 d, cell 2: 109.0926 vs 109.0761 bar |
| 1D plain | cum_injection_rel_err | 0.0038 % | 0.20 % |  |
<!-- /GENERATED:compositional -->

```bash
bash scripts/validate-compositional.sh records     # fast tier: records vs committed fixtures + scorecard
bash scripts/validate-compositional.sh reference   # local: re-derive fixtures, then the same records
```

## 9. Second simulator: JutulDarcy

[JutulDarcy](https://github.com/sintefmath/JutulDarcy.jl), an independent implementation in Julia,
runs the same decks as Flow: every small-direct deck and `gas_drive`. When two independent
codes agree and ResSim does not, the difference is ResSim's; when ResSim sits between them, the
reference itself is uncertain. The pinned project is `tools/jutul` (JutulDarcy 0.3.7 on Julia
1.12; it fails on 1.13). What it can and cannot referee:

- **State and rates only.** JutulDarcy's summary cumulatives are the end-of-step rate times the
  report interval, not an integral over its internal substeps, so they are wrong wherever rates
  change within a report step. Compared: cell pressure and saturation fields at every report
  step, end-of-run rates, and for `gas_drive` the FPR/FOPR/FGOR series (§3).
- **Not SPE1.** It ignores `DRSDT`, so it cannot run Case 1; it would run Case 2 physics. The
  bo-1d decks also set `DRSDT` and are shown, but not flagged as same-model gaps.
- **`STONE2` is ignored.** Every deck that sets it has water at connate saturation, where
  three-phase oil relative permeability reduces to the gas-oil table either way.
- A one-line shim in `run_decks.jl` works around a 0.3.7 bug that fails any live-oil deck
  starting with free gas (`gas_drive`); it changes no physics.

<!-- GENERATED:jutul -->
*Measured on `b8195f49` (clean tree), 2026-12-15, flow `flow 2026.10`, jutuldarcy `0.3.7`, julia `julia version 1.12.7`.*

| Deck | JutulDarcy ignores | Jutul − Flow: max \|Δp\| bar | max \|ΔS\| | final rates | FIM − Jutul: max \|Δp\| bar | final rates |
|---|---|---|---|---|---|---|
| bo-1d-10 | STONE2, DRSDT | 0.283 | 0.00035 | FGPR -0.08 %, FOPR -0.09 % | 0.286 | FGPR +0.07 %, FOPR +0.08 % |
| bo-1d-20 | STONE2, DRSDT | 0.278 | 0.00034 | FGPR -0.09 %, FOPR -0.10 % | 0.26 | FGPR +0.06 %, FOPR +0.08 % |
| bo-1d-40 | STONE2, DRSDT | 0.00617 | 6.1e-06 | FGPR +0.01 %, FOPR -3.0e-03 % | 0.248 | FGPR +0.06 %, FOPR +0.07 % |
| dep-pvt-al-marhoun | STONE2 | 1.11 | 0.0014 | FGPR -0.46 % | 1.07 | FGPR +0.45 % |
| dep-pvt-correlation | STONE2 | 0.938 | 0.0013 | FGPR -0.57 % | 0.907 | FGPR +0.57 % |
| dep-pvt-lab-report | STONE2 | 0.706 | 0.0012 | FGPR -1.31 %, FOPR +0.00 % | 0.699 | FGPR +1.31 %, FOPR +6.7e-09 % |
| dep-pvt-petrosky-farshad | STONE2 | 0.762 | 0.001 | FGPR -0.23 %, FOPR +0.00 % | 0.734 | FGPR +0.22 %, FOPR +3.3e-09 % |
| gas-drive-20 | STONE2 | 0.766 | 0.0015 | FGPR -0.25 % | 1.24 | FGPR +0.59 % |
| go-1d-50 | STONE2 | 1.05 | 0.0052 | FGIR -0.07 %, FGPR -0.09 %, FOPR +0.05 % | 2.11 | FGIR +0.05 %, FGPR +0.08 %, FOPR -0.10 % |
| layered-kvkh-0.1 | — | 1 | 0.033 | FOPR +0.20 %, FWIR +1.3e-06 %, FWPR -0.06 % | 8.85 | FOPR -0.23 %, FWIR +1.3e-03 %, FWPR +0.07 % |
| layered-kvkh-1 | — | 0.972 | 0.033 | FOPR +0.23 %, FWIR +1.3e-06 %, FWPR -0.07 % | 8.57 | FOPR -0.21 %, FWIR +0.01 %, FWPR +0.07 % |
| ow-1d-50-adverse | — | 1.26 | 0.016 | FOPR -0.20 %, FWIR -0.20 % | 7.32 | FOPR +0.20 %, FWIR +0.20 % |
| ow-1d-96 | — | 1.04 | 0.038 | FOPR -0.08 %, FWIR +0.03 %, FWPR +0.04 % | 4.93 | FOPR -4.50 %, FWIR +0.91 %, FWPR +1.35 % |
| ow-2d-12x12 | — | 4.4 | 0.032 | FOPR -0.27 %, FWIR +0.12 %, FWPR +0.28 % | 21.2 | FOPR -3.31 %, FWIR +1.13 %, FWPR +3.00 % |
| spe1-10x10x3 | STONE2, DRSDT | 136 | 0.36 | FGIR +0.00 %, FGPR +6.38 % | 136 | FGIR +0.00 %, FGPR -6.01 % |
| spe1-case2-10x10x3 | STONE2 | 6.05 | 0.034 | FGIR +0.00 %, FGPR -0.20 % | 6.01 | FGIR -3.5e-09 %, FGPR +0.17 % |
| sweep-areal | — | 4.55 | 0.05 | FOPR -0.56 %, FWIR +0.10 %, FWPR +0.13 % | 19.5 | FOPR -4.85 %, FWIR +0.75 %, FWPR +1.02 % |
| sweep-combined | — | 4.06 | 0.051 | FOPR -0.14 %, FWIR +0.02 %, FWPR +0.03 % | 27.8 | FOPR -0.98 %, FWIR +0.22 %, FWPR +0.29 % |
| sweep-crossflow | — | 2.37 | 0.044 | FOPR +0.45 %, FWIR -0.27 %, FWPR -0.32 % | 3.37 | FOPR -3.48 %, FWIR +0.44 %, FWPR +0.67 % |
| sweep-vertical | — | 2.36 | 0.048 | FOPR -0.47 %, FWIR -0.78 %, FWPR -0.81 % | 4.67 | FOPR +0.21 %, FWIR +0.93 %, FWPR +1.01 % |
| wf-capillary | — | 0.14 | 0.011 | FOPR -0.07 %, FWIR +0.02 %, FWPR +0.02 % | 0.135 | FOPR -0.58 %, FWIR +0.07 %, FWPR +0.09 % |
| wf-gravity-stability | — | 0.00301 | 0.032 | FOPR +0.16 %, FWIR +0.00 %, FWPR -0.01 % | 1.05 | FOPR -4.31 %, FWIR -0.03 %, FWPR +0.17 % |
<!-- /GENERATED:jutul -->

```bash
juliaup add 1.12   # once
julia +1.12 --project=tools/jutul tools/jutul/run_decks.jl /tmp/jutul bo-1d-10=opm/reference-decks/small-direct/bo-1d-10/CASE.DATA
```

## Scenario-level references

Most scenarios grade their own analytical or Flow reference in
`src/lib/catalog/scenarios/<key>.test.ts`, run by `pnpm run test:scenarios` (part of
`validate:product`); the Coverage grid below lists the ones that have only the catalog-wide
contract tests. Those tests assert each case's claim, for example that `dep_pss` recovers the
Dietz shape factor within 3 % or that `wf_numerics` converges at first order. The bands are
documented in each test. They are not restated here, because the test is the record.

## Coverage

Every scenario in the catalog, generated from `src/lib/catalog/scenarios/` and the committed OPM
Flow artifacts in `src/lib/catalog/opm-flow-results/` (one per case in
`tools/opm_flow/opm_flow_tool/cases.py`). "Engine benchmark" is a section of this
page that grades the scenario's physics; a scenario is mapped to one in `SCENARIO_SECTIONS`
(`tools/benchmarks/benchmarks.py`). A refinement dimension is a sensitivity that varies grid or
time step, which is where discretization error shows. The last column counts a scenario test only
when the file names the scenario in executable code and declares at least one active test; a
correctly named file whose tests are skipped or `.todo`, or that exercises something else, does
not count.

<!-- GENERATED:coverage -->
| Scenario | Analytical | OPM Flow artifact | Engine benchmark | Refinement dimension | Second simulator | Own `<key>.test.ts` |
|---|---|---|---|---|---|---|
| `comp_co2_1d` | — | — | §8 | grid_refinement, timestep | — | yes |
| `comp_spe3_gas_cycling` (withheld) | — | — | — | — | — | yes |
| `comp_spe5_wag` (withheld) | — | — | — | — | — | yes |
| `dep_arps` | depletion | — | — | — | — | yes |
| `dep_decline` | depletion | — | — | timestep, grid_refinement | — | yes |
| `dep_gas_pz` | gas-material-balance | yes | — | — | — | yes |
| `dep_pss` | well-test | — | — | — | — | yes |
| `dep_pvt` | — | yes | §5, §9 | — | JutulDarcy | yes |
| `dep_welltest` | well-test | — | — | — | — | yes |
| `gas_drive` | — | yes | §3, §5, §9 | — | JutulDarcy | yes |
| `gas_injection` | gas-oil-bl | yes | §3, §5, §9 | grid | JutulDarcy | yes |
| `spe1_gas_injection` | digitized-reference | yes | §2, §5 | — | — | yes |
| `sweep_areal` | sweep | yes | §5, §9 | grid_resolution | JutulDarcy | yes |
| `sweep_combined` | sweep | yes | §5, §9 | — | JutulDarcy | yes |
| `sweep_crossflow` | sweep | yes | §5, §9 | — | JutulDarcy | yes |
| `sweep_vertical` | sweep | yes | §5, §9 | — | JutulDarcy | yes |
| `wf_bl1d` | buckley-leverett | yes | §1 | — | — | yes |
| `wf_capillary` | buckley-leverett | yes | §5, §9 | — | JutulDarcy | yes |
| `wf_gravity` | buckley-leverett | yes | — | — | — | yes |
| `wf_gravity_stability` | buckley-leverett | yes | §5, §9 | resolution | JutulDarcy | yes |
| `wf_numerics` | buckley-leverett | yes | — | grid_refinement, time_truncation | — | yes |

**6 scenario(s) have no numerical reference** (neither a Flow artifact nor an engine benchmark), only an analytical one or none: `comp_spe3_gas_cycling`, `comp_spe5_wag`, `dep_arps`, `dep_decline`, `dep_pss`, `dep_welltest`. 9 scenario(s) are graded against a second independent simulator. 0 scenario(s) have no active test of their own that names and exercises the scenario, only the catalog-wide contract tests: none.
<!-- /GENERATED:coverage -->

## Not benchmarked

- No three-phase analytical reference. Three-phase grading is numerical (Flow, SPE1).
- No SPE case beyond SPE1 (SPE3, SPE5 and SPE9 are not run; the compositional roadmap is #52).
- JutulDarcy (§9) is the second simulator for the small-direct decks and `gas_drive` only: not
  SPE1 (it ignores `DRSDT`), not compositional, and not for cumulatives.
- The large wasm presets (`opm/reference-decks/{gas-rate,water-*}`) are on the cross-solver
  scorecard (§5) with generated decks, but only over their short preset horizons (one to six
  0.25 d reports, or one 1 d step). Their longer-horizon solver history is in
  `SOLVER_COMPARISON_SUMMARY.md`.

## Superseded baselines

Kept only so an older number can be traced. Do not cite these as current.

| Where | Old baseline | Why superseded |
|---|---|---|
| This page, before #54 | Hand-copied tables, baseline `5c29e0e` (§1 `92a57ec`); §8 quoted, not re-run | Replaced by tables generated from `docs/benchmarks/benchmarks.json`. The hand-copied figures had drifted from their sources in five places (#54) |
| `P4_TWO_PHASE_BENCHMARKS.md` | 2026-02-15: BL errors 4.0 % / 9.0 %; "refined" 3.1 % / 2.5 % | Engine changes since; the refined-discretization test no longer exists (now the grid sweep in §1) |
| §1 of this page | `5c29e0e`: BL +4.1 % / +9.7 %; dt sweep A 4.1 → 2.1 %, B 40.1 → 9.7 % | Harness artifact. `step` records one rate point per IMPES substep, and the harness integrated only the last one over the whole outer step and checked water cut only at step ends. Breakthrough falls inside the first 2–5 outer steps (17–74 substeps each), so the result tracked the report interval, not the physics. Fixed in `92a57ec` (#53) |
| `BLACK_OIL_VALIDATION.md` §1 | `0cfead9` + tests, 2026-07-24: SPE1 worst 1.73 / 3.33 / 4.39 % | Provisional (tests uncommitted at the time); re-run here |
| `THREE_PHASE_VALIDATION.md` §5 | `a651c02` + tests, 2026-07-25 | Provisional; re-run here. Errors unchanged to 3 decimals; oil/gas balance drift now ~0 after #37 and #42 |
| `SOLVER_COMPARISON_SUMMARY.md` | `663e380`, 2026-07-24, 1-step control matrix | Linear retries it records no longer fire; long-horizon table in §7 |
| `FIM_STATUS.md` | `6be6d08`, 2026-09-15, wasm | Reproduced here to within one substep, on the unified linear routing |
