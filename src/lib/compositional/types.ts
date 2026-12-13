/**
 * The compositional engine boundary, as TypeScript.
 *
 * These types mirror `src/lib/ressim/src/compositional/api.rs` exactly, including its `snake_case`
 * field names. That is deliberate: this is a **wire format**, not an idiomatic TS interface, and a
 * renaming layer between the two would be one more place for the two sides to drift apart. The
 * Rust side owns the schema; this file follows it.
 *
 * `CompositionalSimulator`'s generated bindings type every payload as `any`, because they cross as
 * `JsValue`. These declarations are what gives the frontend its types back.
 */

/** The case schema for a payload with **no** schedule. Must match `api::CASE_SCHEMA`. */
export const COMPOSITIONAL_CASE_SCHEMA = 'ressim-compositional-case/1';
/**
 * The case schema for a payload that carries a schedule (#50). Must match
 * `api::SCHEDULE_CASE_SCHEMA`.
 *
 * A schedule must use `/2` so a build that predates schedules refuses the payload rather than
 * ignoring its events and running a different physical case.
 */
export const COMPOSITIONAL_SCHEDULE_CASE_SCHEMA = 'ressim-compositional-case/2';
/**
 * The case schema for a payload that carries a `separator_switch` (#96), with or without a
 * schedule. Must match `api::SEPARATOR_SWITCH_CASE_SCHEMA`.
 *
 * The same guard as `/2`: a build without separator switches refuses the payload rather than
 * metering the whole run through the fluid's initial train.
 */
export const COMPOSITIONAL_SEPARATOR_SWITCH_CASE_SCHEMA = 'ressim-compositional-case/3';
/**
 * The case schema for a payload that recycles produced gas (`gas_recycle`, #97), with or without
 * a schedule or a separator switch. Must match `api::GAS_RECYCLE_CASE_SCHEMA`.
 */
export const COMPOSITIONAL_GAS_RECYCLE_CASE_SCHEMA = 'ressim-compositional-case/4';
/** The only checkpoint schema this build accepts. Must match `api::CHECKPOINT_SCHEMA`. */
export const COMPOSITIONAL_CHECKPOINT_SCHEMA = 'ressim-compositional-checkpoint/1';

/**
 * The case schema discriminator: unscheduled `/1`, scheduled `/2`, separator switch `/3`, gas
 * recycle `/4`.
 */
export type CompositionalCaseSchema =
  | typeof COMPOSITIONAL_CASE_SCHEMA
  | typeof COMPOSITIONAL_SCHEDULE_CASE_SCHEMA
  | typeof COMPOSITIONAL_SEPARATOR_SWITCH_CASE_SCHEMA
  | typeof COMPOSITIONAL_GAS_RECYCLE_CASE_SCHEMA;

/**
 * The fluid, chosen by name.
 *
 * A payload cannot describe an equation of state field by field, and that is a deliberate
 * restriction rather than an unfinished one: C0 pinned these specifications against an external
 * oracle and C6 measured the pressure and composition range they are valid over. A scenario that
 * could supply its own critical properties could leave that range without anything noticing.
 */
export type CompositionalFluidChoice =
  | 'pinned-ternary'
  | 'pinned-binary'
  | 'pinned-spe5'
  | 'pinned-spe3';

/**
 * A structured `nx x ny x nz` box with per-layer thickness and directional permeability (#47).
 *
 * Layer vectors are either absent (use the grid fallback) or exactly `nz` long. The engine rejects
 * a short vector rather than broadcasting one value across the other layers.
 */
export interface CompositionalBoxGridConfig {
  nx: number;
  ny: number;
  nz: number;
  /** One thickness per layer [m], top to bottom. Absent means `dz_m`. */
  layer_dz_m?: number[];
  /** One x-permeability per layer [mD]. Absent means `permeability_md`. */
  layer_kx_md?: number[];
  /** One y-permeability per layer [mD]. Absent means `permeability_md`. */
  layer_ky_md?: number[];
  /** One z-permeability per layer [mD]. Absent means `permeability_md`. */
  layer_kz_md?: number[];
  /** Depth of the top of layer 0 [m], positive downward. */
  top_depth_m?: number;
}

/**
 * A uniform 1D column unless `box_grid` is present. The engine refuses a geometry it has not been
 * validated on rather than flattening it.
 */
export interface CompositionalGridConfig {
  cells: number;
  dx_m: number;
  dy_m: number;
  dz_m: number;
  porosity: number;
  permeability_md: number;
  rock_reference_pressure_bar: number;
  rock_compressibility_per_bar: number;
  /** When present, `cells` must equal `nx * ny * nz`. */
  box_grid?: CompositionalBoxGridConfig;
}

/**
 * Relative permeability, which a case must choose explicitly.
 *
 * There is no default, and that is the point — see `docs/COMPOSITIONAL_VALIDATION.md` §6. `linear`
 * is admissible but is a **verification** assumption, and `validateCompositionalConfig` reports it
 * so a scenario-admission check can refuse to ship on it.
 */
export type CompositionalRelPermConfig =
  | { model: 'linear' }
  | {
      model: 'corey';
      liquid_residual: number;
      vapour_residual: number;
      liquid_exponent: number;
      vapour_exponent: number;
      liquid_endpoint: number;
      vapour_endpoint: number;
    }
  | {
      model: 'tabulated';
      liquid_saturation: number[];
      kr_liquid: number[];
      kr_vapour: number[];
    }
  /** Three-phase Stone II. Requires, and is required by, a `water` block (#46). */
  | { model: 'stone-ii'; swof: CompositionalSwofRow[]; sgof: CompositionalSgofRow[] };

/** One SWOF row. Capillary pressure must be absent or zero; the engine rejects anything else. */
export interface CompositionalSwofRow {
  sw: number;
  krw: number;
  krow: number;
  pcow?: number | null;
}

/** One SGOF row. Capillary pressure must be absent or zero; the engine rejects anything else. */
export interface CompositionalSgofRow {
  sg: number;
  krg: number;
  krog: number;
  pcog?: number | null;
}

/** The immiscible water phase: a PVTW record, a surface density and the initial saturation. */
export interface CompositionalWaterConfig {
  reference_pressure_bar: number;
  formation_volume_factor: number;
  compressibility_per_bar: number;
  viscosity_cp: number;
  viscosibility_per_bar?: number;
  surface_density_kg_per_m3: number;
  /** Uniform, in `[0, 1)`. */
  initial_saturation: number;
}

/** Which surface stream a volumetric rate target refers to. */
export type CompositionalSurfacePhase = 'liquid' | 'vapour' | 'total' | 'water';

/**
 * A well control. The engine flattens the discriminator into the well object, so `control` sits
 * alongside `id` rather than under a nested key. A rate target is signed (positive injects,
 * negative produces) and must be nonzero: the engine refuses zero and asks for `shut-in` (#208).
 */
export type CompositionalWellControl =
  | { control: 'bhp'; target_bar: number }
  | { control: 'molar-rate'; target_moles_per_day: number; bhp_limit_bar: number }
  | {
      control: 'surface-rate';
      target_m3_per_day: number;
      phase: CompositionalSurfacePhase;
      bhp_limit_bar: number;
    }
  /** No flow. The well keeps its completions and can be opened again by a later event. */
  | { control: 'shut-in' };

/**
 * What a scheduled event changes about a well's injected stream.
 *
 * `none` clears the prescribed stream; it does not turn the well into a producer by itself. A
 * control and an injection change may travel in one event, which is how a WAG switch changes the
 * target and the fluid together.
 */
export type CompositionalInjectionConfig =
  | { injection: 'hydrocarbon'; composition: number[] }
  | { injection: 'water' }
  | { injection: 'none' };

/**
 * One scheduled well change. The envelope is shared with the black-oil schedule contract (#17):
 * an absolute time, a well, and a flattened change.
 */
export interface CompositionalWellEvent {
  time_days: number;
  well: string;
  /** Replace the control; absent leaves the current one in force. */
  control?: CompositionalWellControl;
  /** Replace the injected stream; absent leaves the current one in force. */
  injection?: CompositionalInjectionConfig;
}

export interface CompositionalCompletion {
  cell: number;
  well_index: number;
  head_offset_bar?: number;
}

export type CompositionalWellConfig = CompositionalWellControl & {
  id: string;
  completions: CompositionalCompletion[];
  /** Overall mole fractions of the injected hydrocarbon stream. An injector needs this or `inject_water`. */
  injection_composition?: number[];
  /** Inject water. Only in a case with water. */
  inject_water?: boolean;
};

/** One separator stage upstream of the stock tank. */
export interface CompositionalSeparatorStageConfig {
  pressure_bar: number;
  temperature_k: number;
}

/**
 * A one-way change of separator train when the datum pressure first falls below a limit (#96).
 *
 * Datum pressure is each cell's pressure referred to `datum_depth_m` with
 * `datum_gradient_bar_per_m`, weighted by the static pore volumes, so the case needs a
 * `grid.box_grid`. The engine checks the rule on every accepted state; the step that crosses keeps
 * the train it ran with, and the switch is never undone. `docs/SPE3_VALIDATION.md` §"Separator
 * switch (#96)" has the contract.
 */
export interface CompositionalSeparatorSwitchConfig {
  /** Datum depth [m], positive downward, in the frame of `box_grid.top_depth_m`. */
  datum_depth_m: number;
  /** The gradient that refers each cell's pressure to the datum [bar/m]. */
  datum_gradient_bar_per_m: number;
  /** The train switches at the first accepted state whose datum pressure is below this [bar]. */
  below_datum_pressure_bar: number;
  /**
   * The new train's stages above the stock tank, highest pressure first. The stock tank is the
   * fluid's own surface conditions, which the engine appends.
   */
  stages: CompositionalSeparatorStageConfig[];
}

/**
 * An injector re-injects a producer's separator gas (#97).
 *
 * Only the composition follows the producer: after every accepted step the injector's stream
 * becomes the source's separator vapour for that step, so it lags production by one step. Until
 * the source has produced gas, the injector's own `injection_composition` (required) is injected.
 * An event that changes the injector's `injection` ends the recycle. `docs/SPE3_VALIDATION.md`
 * §"Produced-gas recycle (#97)" has the contract.
 */
export interface CompositionalGasRecycleConfig {
  /** The injecting well's id. */
  injector: string;
  /** The producing well whose separator gas it injects. */
  source: string;
}

/** A checkpoint's record of a separator switch: still pending, or applied at a time. */
export type CompositionalSeparatorSwitchRecord =
  | { state: 'pending' }
  | { state: 'switched'; at_days: number };

/** A complete case, as it crosses the worker and WASM boundaries. */
export interface CompositionalCaseConfig {
  schema: CompositionalCaseSchema;
  fluid: CompositionalFluidChoice;
  grid: CompositionalGridConfig;
  relperm: CompositionalRelPermConfig;
  initial_pressure_bar: number;
  /** All `N` overall mole fractions. They must sum to one; nothing renormalizes them. */
  initial_composition: number[];
  wells: CompositionalWellConfig[];
  /**
   * Absolute-time changes to well controls and injected streams (#50). Base `wells` controls apply
   * until the first event. Events are listed in nondecreasing time order; the engine refuses to
   * sort an ambiguous schedule silently.
   */
  schedule?: CompositionalWellEvent[];
  gravity_enabled: boolean;
  /**
   * Initial pressure gradient [bar/m], positive downward from `grid.box_grid.top_depth_m`.
   * Absent means the uniform `initial_pressure_bar` the 1D cases use.
   */
  initial_pressure_gradient_bar_per_m?: number;
  /** The immiscible water phase. Absent means no water; present requires `stone-ii` relperm. */
  water?: CompositionalWaterConfig;
  /**
   * A one-way separator-train change on a datum-pressure limit (#96). Absent means the fluid's
   * own train for the whole run. Present requires schema `/3`.
   */
  separator_switch?: CompositionalSeparatorSwitchConfig;
  /** Produced-gas recycles (#97). Absent means none. Present requires schema `/4`. */
  gas_recycle?: CompositionalGasRecycleConfig[];
}

/** What validation found that is admissible but worth acting on. */
export interface CompositionalAdvisories {
  /**
   * True when the case runs on `linear` relative permeability, which is a verification assumption
   * and not a physical model. A scenario-admission check should refuse to ship a case on it.
   */
  relperm_is_verification_only: boolean;
}

/** Why the engine refused a payload. `kind` is stable; the other fields depend on it. */
export type CompositionalConfigError =
  | { kind: 'unsupported_schema'; found: string; expected: string }
  | { kind: 'unknown_fluid'; name: string; supported: string[] }
  | { kind: 'out_of_range'; field: string; value: number; reason: string }
  | { kind: 'unsupported_geometry'; reason: string }
  | { kind: 'unsupported_control'; well: string; control: string }
  | { kind: 'composition_mismatch'; field: string; expected: number; found: number }
  | { kind: 'rejected'; field: string; reason: string };

/** Why a step did not succeed. */
export interface CompositionalStepFailure {
  /** `Flash`, `Linear`, `Nonlinear`, `Admissibility` or `Budget`. */
  kind: string;
  message: string;
}

/**
 * The control a well actually ran under in an accepted step. `bhp-limit` is a rate control on
 * which the solve selected the BHP limit under the 5% switching rule: the limit could not deliver
 * the target by more than 5% of it. That includes a limit delivering up to 5% more than the
 * target, so the reported rates (what the limit achieved) can slightly exceed the target.
 */
export type CompositionalActiveWellControl = 'bhp' | 'rate' | 'bhp-limit' | 'shut-in';

/** One well's control in an accepted step. */
export interface CompositionalWellControlReport {
  active: CompositionalActiveWellControl;
  /** The flowing BHP of the accepted solve [bar]; zero for a shut-in well. */
  bhp_bar: number;
}

/** What one step did. A failure is reported here, not thrown. */
export interface CompositionalStepOutcome {
  /** `null` when no attempt succeeded; `failure` then says why. */
  accepted_dt_days: number | null;
  time_days: number;
  attempts: number;
  newton_iterations: number;
  failure: CompositionalStepFailure | null;
  /**
   * Per well, in configuration order, the control the accepted solve ran under. Empty when no
   * attempt succeeded. An event at the end of the step does not rewrite it (#208).
   */
  well_controls: CompositionalWellControlReport[];
}

/**
 * One well's surface volumetric rates at the accepted state [m³/day].
 *
 * These are the engine's separator products, **not** black-oil `Bo`/`Bg`/`Rs` quantities. Signs
 * follow the component stream: positive injects, negative produces. The flash labels a
 * single-phase surface stream by its own phase rule, so a pure CO2 stream may be reported as
 * separator liquid; the names keep that convention visible.
 */
export interface CompositionalWellSurfaceRates {
  liquid_m3_per_day: number;
  vapour_m3_per_day: number;
  /** Present exactly when the case has a water phase. */
  water_m3_per_day?: number;
}

/**
 * One well's cumulative surface volume over accepted steps [m³].
 *
 * The net field is signed like the rates; the production field carries nonnegative gross
 * production, so it is never reduced by a later injection through the same well.
 */
export interface CompositionalWellSurfaceVolumes {
  liquid_m3: number;
  vapour_m3: number;
  /** Present exactly when the case has a water phase. */
  water_m3?: number;
}

/**
 * The accepted state and its totals.
 *
 * Carries **no derivative arrays** — the Jacobian blocks are per-cell, large and of no use to a
 * chart, and the engine's own test bounds this payload's size so that stays true.
 */
export interface CompositionalSnapshot {
  time_days: number;
  component_ids: string[];
  pressure: number[];
  /** `composition[component][cell]` — component-major, because a chart wants one component across the grid. */
  composition: number[][];
  /** `'two-phase' | 'single-liquid' | 'single-vapour' | 'unresolved'`, per cell. */
  phase_state: string[];
  vapour_saturation: number[];
  /** Total moles per hydrocarbon component held by the grid — the conservation diagnostic. */
  inventory: number[];
  /**
   * Per well, cumulative component moles. Positive into the reservoir. With water, water is last.
   * Fresh cases have one zero row per well. Legacy checkpoints accumulate from restore.
   */
  cumulative_well_moles: number[][];
  /**
   * Per well, surface volumetric rates at the accepted state [m³/day], from the engine's own
   * surface separation. Positive injects, negative produces.
   *
   * Absent when the fluid pins no surface conditions, so a consumer must read a missing field as
   * **not reported**, never as zero. Present at t = 0 as zeros for a fresh case. A snapshot from
   * before this field existed also lacks it.
   */
  well_surface_rates?: CompositionalWellSurfaceRates[];
  /** Per well, cumulative surface volume over accepted steps [m³], signed like the rates. */
  cumulative_well_surface_volumes?: CompositionalWellSurfaceVolumes[];
  /**
   * Per well, **gross production** of each separator phase over accepted steps [m³], never
   * reduced by later injection. A well that produces 10 m³ and later injects 4 m³ reports 10
   * here and −6 in `cumulative_well_surface_volumes`.
   */
  cumulative_well_surface_production_volumes?: CompositionalWellSurfaceVolumes[];
  /**
   * Per well, the BHP the accepted solve ran at [bar], or zero while the well is shut in (and for
   * a well just reopened by an event, until its first accepted step). Absent before the first
   * accepted step and in snapshots written before C14's reporting.
   */
  well_bhp_bar?: number[];
  /** The water phase, when the case has one. */
  water?: { saturation: number[]; inventory_moles: number };
}

/** A versioned checkpoint. It carries its own config, because a state without one restores into nothing. */
export interface CompositionalCheckpoint {
  schema: typeof COMPOSITIONAL_CHECKPOINT_SCHEMA;
  config: CompositionalCaseConfig;
  time_days: number;
  pressure: number[];
  composition: number[][];
  /** Water saturation per cell, exactly when the case has water. */
  water_saturation?: number[];
  /**
   * Per well, the accepted flowing BHP [bar]. Zero means shut in, or newly reopened before its
   * first accepted step. Absent in checkpoints written before it existed; restoring one without
   * it re-solves the BHP at the next step.
   */
  well_bhp_bar?: number[];
  /** How many scheduled events had been applied at this state (#50). */
  schedule_position?: number;
  /**
   * Whether the next step is the report remainder after a schedule event (#50). Carried so a
   * restored run keeps the same timestep policy; absent checkpoints infer it from the clock.
   */
  schedule_boundary_pending?: boolean;
  /** Imposed-source totals [mol], water last. Legacy checkpoints accumulate from zero after restore. */
  cumulative_source_moles?: number[];
  /** Component totals [mol], one row per well, water last. Absent in legacy checkpoints. */
  cumulative_well_moles?: number[][];
  /**
   * Last accepted separator rates [m³/day]. Absent means unreported.
   * These rates and both surface-volume fields must be all present or all absent.
   */
  well_surface_rates?: CompositionalWellSurfaceRates[];
  /** Signed net separator volumes [m³], one per well. Absent means unreported. */
  cumulative_well_surface_volumes?: CompositionalWellSurfaceVolumes[];
  /** Gross separator production [m³], one per well. Absent means unreported. */
  cumulative_well_surface_production_volumes?: CompositionalWellSurfaceVolumes[];
  /**
   * Whether the case's separator switch has applied (#96). Present exactly when the config
   * declares one; restore never infers it from the pressure.
   */
  separator_switch?: CompositionalSeparatorSwitchRecord;
  /**
   * Per well, the separator-gas composition a recycling injector is injecting (#97). An entry is
   * empty while the seed is in force or for a well that does not recycle. Present exactly when the
   * config declares `gas_recycle`.
   *
   * An empty entry is `undefined` in a checkpoint taken straight from WASM (serde-wasm-bindgen
   * writes `None` that way) and `null` after a JSON round trip. Restore accepts both, so test an
   * entry with `== null`, never `=== null`.
   */
  gas_recycle?: (number[] | null | undefined)[];
}

/** Turn an engine rejection into something a person can act on, without implementation jargon. */
export function describeCompositionalError(error: CompositionalConfigError): string {
  switch (error.kind) {
    case 'unsupported_schema':
      return `This case was written for a different version of the simulator (${error.found || 'no version'}); this one reads ${error.expected}.`;
    case 'unknown_fluid':
      return `There is no fluid called "${error.name}". Available: ${error.supported.join(', ')}.`;
    case 'out_of_range':
      return `${error.field} is ${error.value}, which ${error.reason}.`;
    case 'unsupported_geometry':
      return `This grid is not supported: ${error.reason}.`;
    case 'unsupported_control':
      return `Well "${error.well}" asks for a control this simulator does not have: ${error.control}.`;
    case 'composition_mismatch':
      return `${error.field} lists ${error.found} components, but this fluid has ${error.expected}.`;
    case 'rejected':
      return `${error.field} was not accepted: ${error.reason}.`;
  }
}

/** True when a value looks like an engine rejection rather than an ordinary error. */
export function isCompositionalConfigError(value: unknown): value is CompositionalConfigError {
  return (
    typeof value === 'object' &&
    value !== null &&
    'kind' in value &&
    typeof (value as { kind: unknown }).kind === 'string'
  );
}
