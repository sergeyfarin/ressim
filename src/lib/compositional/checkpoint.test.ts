import { readFile } from 'node:fs/promises';
import { beforeAll, expect, it } from 'vitest';

import { comp_spe3_gas_cycling } from '../catalog/scenarios/comp_spe3_gas_cycling';
import { comp_spe5_wag } from '../catalog/scenarios/comp_spe5_wag';
import initWasm, { CompositionalSimulator } from '../ressim/pkg/simulator.js';
import { COMPOSITIONAL_CASE_SCHEMA } from './types';
import type { CompositionalCaseConfig, CompositionalCheckpoint, CompositionalSnapshot } from './types';

beforeAll(async () => {
  const bytes = await readFile(new URL('../ressim/pkg/simulator_bg.wasm', import.meta.url));
  await initWasm({ module_or_path: bytes });
});

it('preserves component and surface ledgers through a JSON checkpoint and the next WASM step', () => {
  const base = comp_spe5_wag.params.compositional as CompositionalCaseConfig;
  const config: CompositionalCaseConfig = {
    ...base,
    schema: COMPOSITIONAL_CASE_SCHEMA,
    grid: {
      cells: 2, dx_m: 60, dy_m: 6, dz_m: 6, porosity: 0.1, permeability_md: 100,
      rock_reference_pressure_bar: 68.9476, rock_compressibility_per_bar: 0,
    },
    initial_pressure_bar: 75,
    initial_pressure_gradient_bar_per_m: undefined,
    initial_composition: [0.5, 0.03, 0.07, 0.2, 0.15, 0.05],
    schedule: [],
    gravity_enabled: false,
    wells: [
      {
        id: 'INJ', completions: [{ cell: 0, well_index: 4.58 }],
        control: 'bhp', target_bar: 250, injection_composition: [1, 0, 0, 0, 0, 0],
      },
      {
        id: 'PROD', completions: [{ cell: 1, well_index: 4.58 }],
        control: 'surface-rate', target_m3_per_day: -10, phase: 'liquid', bhp_limit_bar: 50,
      },
    ],
  };
  const original = new CompositionalSimulator(config);
  let restored: CompositionalSimulator | undefined;
  try {
    expect(original.step(0.02).accepted_dt_days).toBe(0.02);
    const exported = original.checkpoint() as CompositionalCheckpoint;
    // A Map survives structured clone but JSON silently turns it into {}, losing every well.
    expect(exported.config.wells[0] instanceof Map).toBe(false);
    const checkpoint = JSON.parse(JSON.stringify(exported)) as CompositionalCheckpoint;
    expect(checkpoint.cumulative_well_moles).toHaveLength(2);
    expect(checkpoint.cumulative_well_moles?.[0]).toHaveLength(7);
    expect(checkpoint.cumulative_source_moles).toHaveLength(7);
    expect(checkpoint.cumulative_well_surface_volumes).toHaveLength(2);
    expect(checkpoint.cumulative_well_surface_production_volumes?.[1].liquid_m3).toBeGreaterThan(0);
    restored = CompositionalSimulator.restore(structuredClone(checkpoint));
    expect(restored.getSnapshot()).toEqual(original.getSnapshot());

    expect(original.step(0.02).accepted_dt_days).toBe(0.02);
    expect(restored.step(0.02).accepted_dt_days).toBe(0.02);
    const snapshot = restored.getSnapshot() as CompositionalSnapshot;
    expect(snapshot).toEqual(original.getSnapshot());
    expect(snapshot.cumulative_well_surface_production_volumes?.[1].liquid_m3)
      .toBeGreaterThan(checkpoint.cumulative_well_surface_production_volumes![1].liquid_m3);
  } finally {
    original.free();
    restored?.free();
  }
});

it('carries the recycled gas through a raw WASM checkpoint and its JSON copy (#97)', () => {
  // The SPE3 payload on a 2 x 1 x 2 box from its layers 2 and 3, as gas_recycle_tests.rs cuts it:
  // the full grid takes seconds a step.
  const spe3 = comp_spe3_gas_cycling.params.compositional as CompositionalCaseConfig;
  expect(spe3.gas_recycle).toEqual([{ injector: 'INJ', source: 'PROD' }]);
  const box = spe3.grid.box_grid!;
  const config: CompositionalCaseConfig = {
    ...spe3,
    grid: {
      ...spe3.grid,
      cells: 4,
      box_grid: {
        ...box,
        nx: 2, ny: 1, nz: 2,
        layer_dz_m: box.layer_dz_m?.slice(1, 3),
        layer_kx_md: box.layer_kx_md?.slice(1, 3),
        layer_ky_md: box.layer_ky_md?.slice(1, 3),
        layer_kz_md: box.layer_kz_md?.slice(1, 3),
      },
    },
    schedule: [],
    separator_switch: undefined,
    wells: spe3.wells.map((well) => ({
      ...well,
      completions: [{ cell: well.id === 'INJ' ? 3 : 0, well_index: 20, head_offset_bar: 0 }],
      ...(well.id === 'INJ'
        ? { target_m3_per_day: 45_000, bhp_limit_bar: 275.79 }
        : { target_m3_per_day: -60_000 }),
    })) as CompositionalCaseConfig['wells'],
  };
  const injector = config.wells.findIndex((well) => well.id === 'INJ');
  const original = new CompositionalSimulator(config);
  const restored: CompositionalSimulator[] = [];
  try {
    // Before the first step the seed is in force: every entry is empty. Raw WASM writes an empty
    // entry as undefined, JSON as null; the type admits both.
    const atStart = original.checkpoint() as CompositionalCheckpoint;
    expect(atStart.gas_recycle).toHaveLength(config.wells.length);
    expect(atStart.gas_recycle?.every((entry) => entry === undefined)).toBe(true);
    const atStartJson = JSON.parse(JSON.stringify(atStart)) as CompositionalCheckpoint;
    expect(atStartJson.gas_recycle?.every((entry) => entry === null)).toBe(true);

    expect(original.step(1).accepted_dt_days).toBe(1);
    const raw = original.checkpoint() as CompositionalCheckpoint;
    const recycled = raw.gas_recycle?.[injector];
    expect(Array.isArray(recycled)).toBe(true);
    expect(recycled).toHaveLength(config.initial_composition.length);
    expect(recycled!.reduce((sum, x) => sum + x, 0)).toBeCloseTo(1, 12);
    expect(recycled).not.toEqual(config.wells[injector].injection_composition);
    raw.gas_recycle?.forEach((entry, well) => {
      if (well !== injector) expect(entry).toBeUndefined();
    });

    // Both representations restore, and continue exactly as the original does.
    const json = JSON.parse(JSON.stringify(raw)) as CompositionalCheckpoint;
    expect(json.gas_recycle?.filter((entry) => entry === null)).toHaveLength(config.wells.length - 1);
    for (const checkpoint of [raw, json]) {
      restored.push(CompositionalSimulator.restore(structuredClone(checkpoint)));
    }
    expect(original.step(1).accepted_dt_days).toBe(1);
    for (const copy of restored) {
      expect(copy.step(1).accepted_dt_days).toBe(1);
      expect(copy.getSnapshot()).toEqual(original.getSnapshot());
    }
  } finally {
    original.free();
    restored.forEach((copy) => copy.free());
  }
});
