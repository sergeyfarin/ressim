# Architecture Notes

This document tracks active architectural decisions that are still relevant. Historical implementation detail and delivered work have been moved out to `.archive/docs/DELIVERED_WORK_2026_Q1.md`.

## Current Architecture Snapshot

- `src/lib/catalog/scenarios.ts` is the primary scenario registry.
- There are 21 scenario definitions under `src/lib/catalog/scenarios/`. The picker offers 19;
  `comp_spe5_wag` and `comp_spe3_gas_cycling` are withheld (`WITHHELD_SCENARIOS`).
  `comp_co2_1d` runs on the compositional engine; its results carry a `CompositionalRunRecord`
  and the chart stack sources them through `charts/compositionalCurves.ts`, never through the
  black-oil `DerivedRunSeries`. Its per-cell state reaches the 3D view and spatial profile as a
  `GridState` with an optional `composition`; `visualization/spatialProperty.ts` is the one
  property selector both views share, and offers one mole fraction per component.
- `ScenarioCapabilities` is the main routing contract for analytical behavior, chart defaults, injector presence, sweep geometry, and three-phase gating.
- Custom Mode was removed from the production UI in 2026-07 (`.archive/README.md`).
- The legacy benchmark-family layer is a stub: `benchmarkCases.ts` returns no families, and
  `ReferenceExecutionCard` is not mounted. The files remain only as compatibility surfaces.

## Active Architecture Priorities

### 1. Per-scenario overrides instead of mode switching

Best direction:

- Keep the user inside the selected scenario.
- Track overrides per field with reset behavior and provenance.
- Recompute analytical outputs only when the overridden parameter actually affects the active analytical method.

Why:

- The scenario system is now the clearest mental model in the app. Full custom mode should be an escape hatch, not the normal extension path.

### 2. Output-selection view model extraction — done (#14)

Delivered by `2a7141a` ("one typed output source feeds every single-run result consumer"). Kept
here as the rationale. The outcome was:

- One typed helper that resolves the active runtime or comparison payload for charts, 3D view, and analytical helpers.

Why it was needed:

- `App.svelte` owned too much branching and too many parallel derived values.
- Runtime charts, comparison charts, and spatial output should not each infer active result state independently.

### 3. Finish the benchmark-to-scenario consolidation

Needed outcome:

- Remove the remaining stubs (`benchmarkCases.ts`, `caseCatalog.ts`, `ReferenceExecutionCard`)
  and their null-checking consumers.
- Move shared reference-run contracts into a clearer module that is owned by the scenario architecture instead of by the older benchmark layer.

Why:

- The current split is still the largest source of conceptual duplication in the frontend.

### 4. Strengthen analytical contracts

Needed outcome:

- One analytical-method contract that governs output types, valid primary curves, x-axis behavior, disclosure metadata, and comparison behavior.

Why:

- The project already fixed one analytical-contract drift bug. The next step is to make similar drifts structurally harder to introduce.

## Architecture Constraints

- Svelte 5 runes only.
- Tailwind-first styling.
- Three.js pinned to the exact version in `package.json`.
- Worker communication must remain structured-clone-safe.
- No unnecessary new dependencies.
