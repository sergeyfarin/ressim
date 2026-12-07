/**
 * The fluid-model discriminator on a create payload, and how a compositional case is built.
 *
 * The plan's rule, and the reason this is a guard rather than a cast: **an absent discriminator is
 * black-oil.** Every payload serialized before the compositional model existed lacks the field, and
 * reading those as compositional would silently reinterpret every stored scenario. The guard
 * therefore requires the discriminator *and* a config to be present; either alone is not enough.
 */

import type { SimulatorCreatePayload } from '../simulator-types';
import {
  COMPOSITIONAL_CASE_SCHEMA,
  COMPOSITIONAL_SCHEDULE_CASE_SCHEMA,
  COMPOSITIONAL_SEPARATOR_SWITCH_CASE_SCHEMA,
  COMPOSITIONAL_GAS_RECYCLE_CASE_SCHEMA,
  type CompositionalBoxGridConfig,
  type CompositionalCaseSchema,
  type CompositionalCaseConfig,
  type CompositionalFluidChoice,
  type CompositionalGasRecycleConfig,
  type CompositionalInjectionConfig,
  type CompositionalRelPermConfig,
  type CompositionalSeparatorSwitchConfig,
  type CompositionalWaterConfig,
  type CompositionalWellConfig,
  type CompositionalWellEvent,
} from './types';

/** Every case schema this build reads, oldest first. */
const SUPPORTED_CASE_SCHEMAS: readonly CompositionalCaseSchema[] = [
  COMPOSITIONAL_CASE_SCHEMA,
  COMPOSITIONAL_SCHEDULE_CASE_SCHEMA,
  COMPOSITIONAL_SEPARATOR_SWITCH_CASE_SCHEMA,
  COMPOSITIONAL_GAS_RECYCLE_CASE_SCHEMA,
];

/** Which engine a payload is asking for. */
export type FluidModelKind = 'black-oil' | 'compositional';

/** A create payload that carries a compositional case. */
export interface CompositionalCreatePayload {
  fluidModel: 'compositional';
  compositional: CompositionalCaseConfig;
}

/**
 * True when this payload asks for the compositional engine.
 *
 * Both the discriminator and the config must be present. A payload with `fluidModel:
 * 'compositional'` and nothing to run is a caller bug, and failing the guard turns it into a
 * black-oil create that will complain about missing fields — which is a worse error than the one
 * `assertCompositionalPayload` gives.
 */
export function isCompositionalCreate(
  payload: unknown,
): payload is SimulatorCreatePayload & CompositionalCreatePayload {
  if (typeof payload !== 'object' || payload === null) {
    return false;
  }
  const candidate = payload as Partial<CompositionalCreatePayload>;
  return (
    candidate.fluidModel === 'compositional' &&
    typeof candidate.compositional === 'object' &&
    candidate.compositional !== null
  );
}

/** The engine a payload will run on. Absent discriminator means black-oil, by design. */
export function fluidModelOf(payload: unknown): FluidModelKind {
  return isCompositionalCreate(payload) ? 'compositional' : 'black-oil';
}

/**
 * Explain why a payload that claims to be compositional is not usable.
 *
 * Returns `null` when it is fine. This catches the shape errors worth catching on this side — a
 * missing config, a schema from another version — and leaves the physical validation to the
 * engine, which owns it and reports the field.
 */
export function assertCompositionalPayload(payload: unknown): string | null {
  if (typeof payload !== 'object' || payload === null) {
    return 'The create payload is not an object.';
  }
  const candidate = payload as Partial<CompositionalCreatePayload>;
  if (candidate.fluidModel !== 'compositional') {
    return null;
  }
  if (typeof candidate.compositional !== 'object' || candidate.compositional === null) {
    return 'This scenario asks for the compositional model but carries no compositional case.';
  }
  const schema = (candidate.compositional as { schema?: unknown }).schema;
  if (!(SUPPORTED_CASE_SCHEMAS as readonly unknown[]).includes(schema)) {
    return `This compositional case was written for ${String(schema) || 'no version'}; this build reads ${SUPPORTED_CASE_SCHEMAS.join(', ')}.`;
  }
  return null;
}

/**
 * The oldest schema that can carry what this case declares, so an older build still reads every
 * case it can run: `/4` for gas recycling, `/3` for a separator switch, `/2` for a schedule, `/1`
 * otherwise.
 */
function caseSchemaFor(input: CompositionalCaseInput): CompositionalCaseSchema {
  if (input.gasRecycle?.length) {
    return COMPOSITIONAL_GAS_RECYCLE_CASE_SCHEMA;
  }
  if (input.separatorSwitch) {
    return COMPOSITIONAL_SEPARATOR_SWITCH_CASE_SCHEMA;
  }
  return input.schedule?.length ? COMPOSITIONAL_SCHEDULE_CASE_SCHEMA : COMPOSITIONAL_CASE_SCHEMA;
}

/** What a caller has to supply to describe a 1D compositional column. */
export interface CompositionalCaseInput {
  fluid: CompositionalFluidChoice;
  cells: number;
  cellDxM: number;
  cellDyM: number;
  cellDzM: number;
  porosity: number;
  permeabilityMd: number;
  initialPressureBar: number;
  initialComposition: number[];
  relperm: CompositionalRelPermConfig;
  wells: CompositionalWellConfig[];
  /** Absolute-time well changes (#50). Base well controls apply until the first event. */
  schedule?: CompositionalWellEvent[];
  /** The immiscible water phase, when the case runs one (#46). Requires `stone-ii` relperm. */
  water?: CompositionalWaterConfig;
  /** Rock compressibility; both default to the incompressible rock the validated cases use. */
  rockReferencePressureBar?: number;
  rockCompressibilityPerBar?: number;
  gravityEnabled?: boolean;
  /** Structured `nx x ny x nz` geometry (#47). Absent keeps the uniform 1D column. */
  boxGrid?: CompositionalBoxGridConfig;
  /** Initial pressure gradient [bar/m], positive downward. Needs `boxGrid`. */
  initialPressureGradientBarPerM?: number;
  /** A one-way separator-train change on a datum-pressure limit (#96). Needs `boxGrid`. */
  separatorSwitch?: CompositionalSeparatorSwitchConfig;
  /** Injectors that re-inject a producer's separator gas (#97). Each needs a seed composition. */
  gasRecycle?: CompositionalGasRecycleConfig[];
}

/** Copy an injected stream without sharing arrays with the caller's params object. */
function copyInjection(injection: CompositionalInjectionConfig): CompositionalInjectionConfig {
  return injection.injection === 'hydrocarbon'
    ? { injection: 'hydrocarbon', composition: [...injection.composition] }
    : { ...injection };
}

/** Copy one scheduled event, including whatever nested payload it carries. */
function copyEvent(event: CompositionalWellEvent): CompositionalWellEvent {
  return {
    ...event,
    ...(event.control ? { control: { ...event.control } } : {}),
    ...(event.injection ? { injection: copyInjection(event.injection) } : {}),
  };
}

/**
 * Build a case config.
 *
 * This only assembles the payload — it does not validate the physics. The engine does that, before
 * it allocates anything, and it names the field; duplicating those checks here would create a
 * second place for the rules to live and drift.
 */
export function buildCompositionalCase(input: CompositionalCaseInput): CompositionalCaseConfig {
  return {
    schema: caseSchemaFor(input),
    fluid: input.fluid,
    grid: {
      cells: input.cells,
      dx_m: input.cellDxM,
      dy_m: input.cellDyM,
      dz_m: input.cellDzM,
      porosity: input.porosity,
      permeability_md: input.permeabilityMd,
      rock_reference_pressure_bar: input.rockReferencePressureBar ?? 1.0,
      rock_compressibility_per_bar: input.rockCompressibilityPerBar ?? 0,
      ...(input.boxGrid
        ? {
            box_grid: {
              ...input.boxGrid,
              ...(input.boxGrid.layer_dz_m
                ? { layer_dz_m: [...input.boxGrid.layer_dz_m] }
                : {}),
              ...(input.boxGrid.layer_kx_md
                ? { layer_kx_md: [...input.boxGrid.layer_kx_md] }
                : {}),
              ...(input.boxGrid.layer_ky_md
                ? { layer_ky_md: [...input.boxGrid.layer_ky_md] }
                : {}),
              ...(input.boxGrid.layer_kz_md
                ? { layer_kz_md: [...input.boxGrid.layer_kz_md] }
                : {}),
            },
          }
        : {}),
    },
    relperm: input.relperm,
    initial_pressure_bar: input.initialPressureBar,
    initial_composition: [...input.initialComposition],
    wells: input.wells.map((well) => ({
      ...well,
      completions: well.completions.map((completion) => ({ ...completion })),
      ...(well.injection_composition
        ? { injection_composition: [...well.injection_composition] }
        : {}),
    })),
    ...(input.schedule?.length
      ? { schedule: input.schedule.map(copyEvent) }
      : {}),
    ...(input.water
      ? { water: { ...input.water } }
      : {}),
    gravity_enabled: input.gravityEnabled ?? false,
    ...(input.initialPressureGradientBarPerM !== undefined
      ? { initial_pressure_gradient_bar_per_m: input.initialPressureGradientBarPerM }
      : {}),
    ...(input.separatorSwitch
      ? {
          separator_switch: {
            ...input.separatorSwitch,
            stages: input.separatorSwitch.stages.map((stage) => ({ ...stage })),
          },
        }
      : {}),
    ...(input.gasRecycle?.length
      ? { gas_recycle: input.gasRecycle.map((recycle) => ({ ...recycle })) }
      : {}),
  };
}

/**
 * Peaceman's geometric well index for a vertical well in an isotropic rectangular cell, in
 * `m³·cP/(day·bar)`.
 *
 * The same expression the black-oil path uses, with the same Darcy constant. Exposed here because a
 * compositional payload carries the well index rather than the completion geometry: the engine's
 * connection law takes `WI` and factors mobility out of it, so the geometry has to be turned into a
 * number somewhere, and doing it here keeps the engine free of well-completion conventions.
 *
 * `wellRadiusM` is a **radius**. `COMPDAT` item 9 is a diameter, and reading one as the other cost
 * C12 a 12–15% error in the well index that grew under grid refinement — see
 * `docs/COMPOSITIONAL_C12_FORENSICS.md`.
 */
export function peacemanWellIndex(options: {
  permeabilityMd: number;
  dxM: number;
  dyM: number;
  dzM: number;
  wellRadiusM: number;
  skin?: number;
}): number {
  const DARCY_METRIC_FACTOR = 8.5269888e-3;
  const { permeabilityMd, dxM, dyM, dzM, wellRadiusM } = options;
  const equivalentRadius = (0.28 * Math.sqrt(dxM * dxM + dyM * dyM)) / 2;
  const denominator = Math.log(equivalentRadius / wellRadiusM) + (options.skin ?? 0);
  return (DARCY_METRIC_FACTOR * 2 * Math.PI * permeabilityMd * dzM) / denominator;
}
