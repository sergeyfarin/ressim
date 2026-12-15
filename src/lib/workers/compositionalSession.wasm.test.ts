// #215: a step the engine rejects must reach `CompositionalSession` as a failure through the
// **real** WASM binding. The mock engine in `compositionalSession.test.ts` returns `null` for a
// rejected step, so it could not see that the binding wrote `undefined` instead and the session
// retried the same interval forever.
import { readFile } from 'node:fs/promises';
import { beforeAll, describe, expect, it } from 'vitest';

import type { CompositionalCaseConfig, CompositionalStepOutcome } from '../compositional/types';
import initWasm, { CompositionalSimulator } from '../ressim/pkg/simulator.js';
import {
  CompositionalSession,
  type CompositionalEngine,
  type CompositionalEngineFactory,
} from './compositionalSession';

/** Below the engine's 1e-6 d minimum timestep, away from any schedule boundary: always refused. */
const REFUSED_DT_DAYS = 5e-7;
const ACCEPTED_DT_DAYS = 0.01;
/** A rejected step that is retried more often than this means the session is looping. */
const MAX_STEP_CALLS = 3;

let config: CompositionalCaseConfig;

beforeAll(async () => {
  const bytes = await readFile(new URL('../ressim/pkg/simulator_bg.wasm', import.meta.url));
  await initWasm({ module_or_path: bytes });
  const text = await readFile(
    new URL('../../../opm/compositional/spe5/case.json', import.meta.url),
    'utf8',
  );
  const base = JSON.parse(text) as CompositionalCaseConfig;
  // SPE5's producer alone in one cell, as in #215's replay: cheap, and unscheduled.
  config = {
    ...base,
    grid: { ...base.grid, cells: 1, box_grid: undefined },
    initial_pressure_gradient_bar_per_m: undefined,
    schedule: [],
    wells: [{ ...base.wells[0], completions: [{ cell: 0, well_index: 5e-5 }] }],
  };
});

/** The worker's factory (`sim.worker.ts`), with a step budget so a retry loop fails, not hangs. */
function countingFactory(): CompositionalEngineFactory & { stepCalls: () => number } {
  let calls = 0;
  const wrap = (sim: CompositionalSimulator): CompositionalEngine => ({
    step: (dtDays) => {
      calls += 1;
      if (calls > MAX_STEP_CALLS) {
        throw new Error(`step called ${calls} times: the session is retrying a rejected step`);
      }
      return sim.step(dtDays) as CompositionalStepOutcome;
    },
    getSnapshot: () => sim.getSnapshot(),
    getTime: () => sim.getTime(),
    checkpoint: () => sim.checkpoint(),
    free: () => sim.free(),
  });
  return {
    create: (caseConfig) => wrap(new CompositionalSimulator(caseConfig)),
    restore: (checkpoint) => wrap(CompositionalSimulator.restore(checkpoint)),
    stepCalls: () => calls,
  };
}

describe('compositional step outcome through the WASM binding (#215)', () => {
  it('reports a rejected step with null fields, as the TypeScript contract says', () => {
    const sim = new CompositionalSimulator(config);
    try {
      const outcome = sim.step(REFUSED_DT_DAYS) as CompositionalStepOutcome;
      expect(outcome.accepted_dt_days).toBeNull();
      expect(outcome.failure).toMatchObject({ kind: 'Budget' });
      expect(outcome.time_days).toBe(0);
    } finally {
      sim.free();
    }
  });

  it('reports an accepted step with a null failure', () => {
    const sim = new CompositionalSimulator(config);
    try {
      const outcome = sim.step(ACCEPTED_DT_DAYS) as CompositionalStepOutcome;
      expect(outcome.accepted_dt_days).toBe(ACCEPTED_DT_DAYS);
      expect(outcome.failure).toBeNull();
    } finally {
      sim.free();
    }
  });

  it('ends the session with the engine failure instead of retrying the interval', async () => {
    const factory = countingFactory();
    const session = CompositionalSession.create(factory, config);
    const reported: number[] = [];
    try {
      const stop = await session.run({ steps: 2, dtDays: REFUSED_DT_DAYS }, (_snapshot, step) => {
        reported.push(step);
      });
      expect(stop).toMatchObject({
        reason: 'failed',
        completedSteps: 0,
        failure: { kind: 'Budget', timeDays: 0 },
      });
      expect(factory.stepCalls()).toBe(1);
      // The last accepted state is still reported, so a UI shows where the run got to.
      expect(reported).toEqual([0]);
    } finally {
      session.dispose();
    }
  });
});
