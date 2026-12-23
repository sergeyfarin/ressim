# ResSim roadmap

This roadmap owns strategic order. GitHub Issues owns execution state; stable scientific evidence
belongs in the validation documents indexed by `docs/DOCUMENTATION_INDEX.md`.

## Principles

1. Validate existing behavior before expanding the model envelope.
2. Make every scenario claim measurable and every reference explicit about its assumptions.
3. Remove architectural duplication before adding new chart or workflow primitives.
4. Add physics through a named consuming case and an independent oracle, not as an isolated switch.
5. Keep browser release quality—deployment, reproducibility, warnings, privacy, and licensing—part
   of the product definition.

## 0. Limited public release — delivered

[#8](https://github.com/sergeyfarin/ressim/issues/8) is closed: the site is deployed to GitHub Pages
from CI (`publish-dist.yml`) and smoke-tested on the deployed revision (`pnpm run test:deployed`).
The [milestone](https://github.com/sergeyfarin/ressim/milestone/1) has no open issues.

## 1. Scientific validation and closure

Current execution order (reconciled 2026-12-23):

1. [#212 — Audit the numerical robustness of the sensitivity studies](https://github.com/sergeyfarin/ressim/issues/212)
   (P0), a prerequisite for the next public release. Slices A
   ([#216](https://github.com/sergeyfarin/ressim/issues/216), rate-to-BHP switch) and B
   ([#217](https://github.com/sergeyfarin/ressim/issues/217), layered kv/kh) are done; slice C
   ([#218](https://github.com/sergeyfarin/ressim/issues/218), compositional phase appearance)
   is open. The parent then needs its closing table and a release recommendation per workflow.
2. [#52 — Run SPE5, then SPE3](https://github.com/sergeyfarin/ressim/issues/52), in the order of
   §4a. The engine enablers, SPE5's published-stop run and its JutulDarcy bands are done; what
   remains is SPE5's published curves, SPE3's 3-D reference, a browser budget and native/WASM
   parity. C13 ([#29](https://github.com/sergeyfarin/ressim/issues/29))
   is complete: chart sourcing shipped in `1490f34`, per-cell composition views after it.
3. [#56 — Benchmark signals](https://github.com/sergeyfarin/ressim/issues/56): act on what the
   nightly run flags against the re-baselined records in [`docs/BENCHMARKS.md`](docs/BENCHMARKS.md).
   Its tracked same-model gaps are [#104](https://github.com/sergeyfarin/ressim/issues/104)
   (`gas-rate` FGIT above Flow after report-step refinement),
   [#226](https://github.com/sergeyfarin/ressim/issues/226) (SPE1 20x20x3 GOR at breakthrough) and
   [#227](https://github.com/sergeyfarin/ressim/issues/227) (end-of-run rates on four small-direct
   decks).

[#72](https://github.com/sergeyfarin/ressim/issues/72) (the 1.5–1.7× Newton gap to Flow) is
closed: most of it was a counting convention, and the rest a DRSDT0 Rs-cap derivative and the CPR
pressure weights (`3c2686e`). The registry entries are FIM-NEWTON-GAP-001 to 003.

[#15](https://github.com/sergeyfarin/ressim/issues/15) (shipped chart correctness) closed with
`9db0a28`.

[#12](https://github.com/sergeyfarin/ressim/issues/12) now owns only a second SPE-style black-oil case,
blocked on schedules (#17) and multi-well product support (#16); its immediately actionable
validation items are complete. [#22](https://github.com/sergeyfarin/ressim/issues/22) closed on
2026-10-31: compositional cases share the run record and the scorecard
(`docs/OPEN_ITEMS_2026-09-21.md`). The SPE5 and SPE3 scorecard rows are items on #52.

[#58](https://github.com/sergeyfarin/ressim/issues/58) is resolved by replacing the unsupported
coarse-pair and exponential-history assertions with bounded, gated conservation/refinement and
constant-rate Dietz contracts. Evidence and limits: BLACK_OIL_VALIDATION.md §4a.

[#63](https://github.com/sergeyfarin/ressim/issues/63) repairs compressible two-phase IMPES
conservation; independent inventories and matched Flow evidence are in BLACK_OIL_VALIDATION.md
§4b. The combined sweep uses its validated FIM path for interactive runtime.
[#71](https://github.com/sergeyfarin/ressim/issues/71) profiles and reduces conservative IMPES
volume-correction cost by removing scale-dependent LU fallback and redundant closure work.
The [controlled replays](docs/IMPES_VOLUME_CLOSURE_PROFILE.md) retain the conservation and Flow
contracts; the combined-sweep FIM default remains unchanged.

Closed since the 2026-10-08 revision of this list: #72 (Newton gap), #45–#51 (compositional
enablers for #52), #64. Before that: #10 (gravity wells), #11 (FIM/IMPES depletion, an unstable
PVT table), #13 (CI), #21 (Flow oil bias, no solver defect), #36–#39, #42–#44.

Current numbers: [`docs/BENCHMARKS.md`](docs/BENCHMARKS.md). Authoritative evidence:
`docs/BLACK_OIL_VALIDATION.md`, `docs/THREE_PHASE_VALIDATION.md` and
`docs/P4_TWO_PHASE_BENCHMARKS.md`.

## 2. Product and chart architecture

#29 (compositional chart sourcing and per-cell composition views) is closed: run panels are
sourced through `charts/compositionalCurves.ts`, and the 3D view and spatial profile share one
property selector, `visualization/spatialProperty.ts`, which offers one mole fraction per component.

#15 (chart correctness and presentation) and #14 (typed output selection) are closed. The current
design audit is `docs/CHART_ARCHITECTURE_REVIEW_2026-08-02.md`. Preserve the analytical method registry, declared
reference sources, scenario-agnostic routing, and single-property panel contracts while
simplifying orchestration.

## 3. Scenario and workflow enablers

- [#16 — Field permeability and multi-well patterns](https://github.com/sergeyfarin/ressim/issues/16)
- [#17 — Declarative schedules and deferred physics](https://github.com/sergeyfarin/ressim/issues/17)
- [#18 — Ensemble bands and curated pre-run exhibits](https://github.com/sergeyfarin/ressim/issues/18)
- [#67 — Seeded sampled run sets (G5)](https://github.com/sergeyfarin/ressim/issues/67)
- [#68 — Incremental curves against a baseline (G6)](https://github.com/sergeyfarin/ressim/issues/68)
- [#69 — Observation-cell pressure histories (G8)](https://github.com/sergeyfarin/ressim/issues/69)
- [#70 — Comparable per-run solver work metrics (G2)](https://github.com/sergeyfarin/ressim/issues/70)

These capabilities land only with a consuming case and a validation source. Detailed case admission,
Tier 7 IDs, and enabler dependencies remain in `docs/CASE_LIBRARY_ROADMAP.md`.

## 4. Analytical and reference expansion

- [#19 — Assumption-checked analytical cases](https://github.com/sergeyfarin/ressim/issues/19)

#20 (OPM references and artifact provenance) is closed; nineteen parsed artifacts ship. Preferred
order: gravity-modified fractional flow; gravity-capillary equilibrium; Koval; gas-cap blowdown;
then interaction/uncertainty cases after their enablers. Dataset licensing and provenance are
admission requirements, not cleanup after publication.

## 4a. Compositional engine

The native engine is validated against OPM `flowexp_comp` (`docs/COMPOSITIONAL_VALIDATION.md`),
and C13's product integration is complete (#29). Next:

- [#52 — Run SPE5, then SPE3](https://github.com/sergeyfarin/ressim/issues/52). Its first enablers,
  [#45](https://github.com/sergeyfarin/ressim/issues/45)–[#51](https://github.com/sergeyfarin/ressim/issues/51)
  (components, immiscible water, 3-D and gravity, rate control, a sparse linear route, schedules,
  SPE3 characterization) and surface volumes ([#95](https://github.com/sergeyfarin/ressim/issues/95))
  are closed, and both payloads are authored but withheld from the picker.

  **Re-planned 2026-11-29: the month-218 stall is off SPE5's critical path.** The published Case 1
  stops at WOR 5 / GOR 10, which JutulDarcy reaches at month 207. Every ResSim failure measured so
  far is later: monthly steps at month 218, the 5 d cap at month 216, the 0.5 d cap at month 212
  (`docs/SPE5_VALIDATION.md`). Bands use a matched sub-monthly resolution, because at monthly steps
  both simulators are 24–33% from their own 0.5 d runs in oil rate, and at matched caps they agree
  to within 1.0%. SPE5 order from here:
  1. **Done 2026-12-01:** [#154 — Run Case 1 to its shut-in at a sub-monthly interval](https://github.com/sergeyfarin/ressim/issues/154).
     The worker checks the policy after every accepted engine step. The reference is a separate
     sub-monthly JutulDarcy fixture, and each simulator's stop time and reason is compared; both
     stop on water cut at 6285.34 d. It closed
     [#98](https://github.com/sergeyfarin/ressim/issues/98).
  2. **Done 2026-12-06:** [#183 — Acceptance bands and a scorecard row](https://github.com/sergeyfarin/ressim/issues/183)
     against the matched-interval JutulDarcy fixture, through the earlier stop: oil rate, GOR,
     pore-volume-weighted pressure, water cut and the stop, checked by
     `bash scripts/validate-compositional.sh spe5`. Both sides report the pore-volume-weighted
     mean; the product chart's switches with item 3.
  3. Published Killough–Kossack compositional participants' Scenario One curves, digitized and
     banded on the quantities the paper plots: cumulative oil (SPE 16000 Figure 9) and
     pore-volume-weighted average reservoir pressure (Figure 12).
  4. [#155 — Browser runtime budget](https://github.com/sergeyfarin/ressim/issues/155). The final
     case is measured to its stop through the production worker in a named browser, against
     wall-time and peak-memory limits; Node runs are profiling only.
  5. [#156 — Compositional native/WASM execution parity](https://github.com/sergeyfarin/ressim/issues/156).
  6. Remove `comp_spe5_wag` from `WITHHELD_SCENARIOS`.

  [#116](https://github.com/sergeyfarin/ressim/issues/116) (the 20-year no-stop horizon through the
  month-218 crossing) continues as P3 research.

  SPE3 started with [#157 — a full-horizon native replay of the authored payload](https://github.com/sergeyfarin/ressim/issues/157).
  The replay has now been run (`docs/SPE3_VALIDATION.md`, "Full-horizon replay (#157)"). It needed
  [#162](https://github.com/sergeyfarin/ressim/issues/162), a Jacobian fix for multi-completion rate
  wells, the rate-well BHP fix ([#163](https://github.com/sergeyfarin/ressim/issues/163),
  [#175](https://github.com/sergeyfarin/ressim/issues/175)), and the separator stability fix
  ([#164](https://github.com/sergeyfarin/ressim/issues/164)). The fixed-recycle replay completes
  15 years (5478.75 d). Datum pressure stays above 2500 psia through cycling and crosses it
  between 3743.8125 d and 3774.25 d. The payload now follows the published separator rule through
  blowdown ([#96](https://github.com/sergeyfarin/ressim/issues/96),
  [#186](https://github.com/sergeyfarin/ressim/issues/186)): the train switches at 3774.25 d and
  the replay still completes 15 years. The injector now recycles the producer's separator gas
  ([#97](https://github.com/sergeyfarin/ressim/issues/97)), so the payload is no longer the
  modified fixed-recycle case; the replay still completes 15 years, and the crossing moves one
  report later, to 3804.6875 d. The recycle's one-step lag is measured and kept
  ([#195](https://github.com/sergeyfarin/ressim/issues/195)): against a lag-free reference on
  the same steps it moves the datum by at most 0.064 psi and condensate by at most 0.01 %. From
  two steps a month down, the datum gap and each observable's largest gap fall at first order
  under timestep refinement.
  SPE3 next needs its own 3-D JutulDarcy reference, #155's budget
  and #156's parity.

## 4b. Agent interface (after §1)

- [#126 — MCP server: let agents run ResSim experiments](https://github.com/sergeyfarin/ressim/issues/126)

A local stdio MCP server, TypeScript on the wasm engine, outside the app bundle
(`docs/MCP_SERVER_DESIGN_2026-11-08.md`). It adds no physics or reference, so it waits behind the
validation track. P0 (packaging spike) and M0 (a headless black-oil session extracted from the
worker, gated by golden transcripts) are useful on their own.

## 5. FIM research frontier

- [#23 — Parked OPM-parity research backlog](https://github.com/sergeyfarin/ressim/issues/23)

The registry and worklog own experiment detail. Missing backend-neutral diagnostics produce an
`INCONCLUSIVE` verdict; partial OPM ports cannot refute the coupled lifecycle they omit.

## 6. Maintenance

- [#24 — UI-audit and developer-maintenance debt](https://github.com/sergeyfarin/ressim/issues/24)
- [#31 — `scripts/debug-spe1-*.ts` do not run under Node ESM](https://github.com/sergeyfarin/ressim/issues/31)
- [#65 — Saved GridState versioning/compatibility](https://github.com/sergeyfarin/ressim/issues/65)
- [#66 — Explicit workspace package exports](https://github.com/sergeyfarin/ressim/issues/66)

#24 also owns the outstanding built-app 3D verification after dependency updates. Older model-only
test results do not close that visual check.

Maintenance work should remain causally scoped and must not bundle speculative solver or chart
redesigns.

## Delivered capability record

Completed implementation history is not repeated here. Use:

- `.archive/docs/DELIVERED_WORK_2026_Q1.md`
- `.archive/docs/TODO_HISTORY_2026-07-24.md`
- Git history through the tracker migration point `991b19d`
- the validation and architecture documents in `docs/DOCUMENTATION_INDEX.md`
