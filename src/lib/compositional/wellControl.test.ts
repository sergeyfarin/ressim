// The issue's replay (#208) through the WASM binding: SPE5's producer alone in one cell.
// A zero target is refused, a small feasible target runs on its rate equation, and a target the
// BHP limit cannot deliver reports `bhp-limit` with the rate the limit achieved.
import { readFile } from 'node:fs/promises';
import { beforeAll, expect, it } from 'vitest';

import initWasm, { CompositionalSimulator } from '../ressim/pkg/simulator.js';
import type {
  CompositionalCaseConfig,
  CompositionalSnapshot,
  CompositionalStepOutcome,
  CompositionalWellControl,
} from './types';

const LIMIT_BAR = 68.9476;
const DT = 0.01;
const WELL_INDEX = 5e-5;

let base: CompositionalCaseConfig;

beforeAll(async () => {
  const bytes = await readFile(new URL('../ressim/pkg/simulator_bg.wasm', import.meta.url));
  await initWasm({ module_or_path: bytes });
  const text = await readFile(
    new URL('../../../opm/compositional/spe5/case.json', import.meta.url),
    'utf8',
  );
  base = JSON.parse(text) as CompositionalCaseConfig;
});

function singleCell(control: CompositionalWellControl): CompositionalCaseConfig {
  const producer = base.wells[0];
  return {
    ...base,
    grid: { ...base.grid, cells: 1, box_grid: undefined },
    initial_pressure_gradient_bar_per_m: undefined,
    schedule: [],
    wells: [
      {
        id: producer.id,
        completions: [{ cell: 0, well_index: WELL_INDEX }],
        ...control,
      } as CompositionalCaseConfig['wells'][number],
    ],
  };
}

function liquid(target: number): CompositionalWellControl {
  return {
    control: 'surface-rate',
    target_m3_per_day: target,
    phase: 'liquid',
    bhp_limit_bar: LIMIT_BAR,
  };
}

function oneStep(config: CompositionalCaseConfig): {
  outcome: CompositionalStepOutcome;
  liquidRate: number;
} {
  const sim = new CompositionalSimulator(config);
  try {
    const outcome = sim.step(DT) as CompositionalStepOutcome;
    expect(outcome.accepted_dt_days).toBe(DT);
    const snapshot = sim.getSnapshot() as CompositionalSnapshot;
    const liquidRate = snapshot.well_surface_rates?.[0].liquid_m3_per_day;
    expect(liquidRate).toBeDefined();
    return { outcome, liquidRate: liquidRate as number };
  } finally {
    sim.free();
  }
}

it('refuses a zero rate target and names the shut-in control', () => {
  let error: unknown;
  try {
    new CompositionalSimulator(singleCell(liquid(0)));
  } catch (caught) {
    error = caught;
  }
  expect(error).toMatchObject({
    kind: 'out_of_range',
    field: 'wells[PROD].control.target_m3_per_day',
    value: 0,
  });
  expect((error as { reason: string }).reason).toContain('shut-in');
});

it('meets a small feasible target on its rate control', () => {
  const { outcome, liquidRate } = oneStep(singleCell(liquid(-1e-3)));
  expect(outcome.well_controls).toHaveLength(1);
  expect(outcome.well_controls[0].active).toBe('rate');
  expect(outcome.well_controls[0].bhp_bar).toBeGreaterThan(LIMIT_BAR);
  expect(Math.abs(liquidRate + 1e-3)).toBeLessThanOrEqual(1e-8);
});

it('reports bhp-limit and the achieved rate for a target the limit cannot deliver', () => {
  const capacity = oneStep(singleCell({ control: 'bhp', target_bar: LIMIT_BAR }));
  expect(capacity.outcome.well_controls[0]).toEqual({ active: 'bhp', bhp_bar: LIMIT_BAR });

  const target = 10 * capacity.liquidRate;
  const { outcome, liquidRate } = oneStep(singleCell(liquid(target)));
  expect(outcome.well_controls[0]).toEqual({ active: 'bhp-limit', bhp_bar: LIMIT_BAR });
  expect(Math.abs(liquidRate - capacity.liquidRate)).toBeLessThanOrEqual(
    1e-9 * Math.abs(capacity.liquidRate),
  );
  expect(liquidRate).toBeGreaterThan(target);
});
