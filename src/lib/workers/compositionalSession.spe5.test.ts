/**
 * #154: SPE5 Case 1 to its published shut-in through the WASM worker path.
 *
 * The same loop the worker runs — `CompositionalSession` over the built `pkg/`, with the scenario's
 * interval, step count, snapshot cadence and termination policy — from scratch to the stop. It
 * takes tens of minutes, so it is opt-in and never part of the default suite:
 *
 *     bash scripts/build-wasm.sh
 *     SPE5_WASM_REPLAY=1 [SPE5_WASM_REPLAY_OUT=wasm.json] [SPE5_NATIVE_SHUT_IN=native.json] \
 *       pnpm exec vitest run src/lib/workers/compositionalSession.spe5.test.ts
 *
 * `SPE5_NATIVE_SHUT_IN` is the output of the native acceptance replay
 * (`comp_spe5_case1_stops_at_the_published_shut_in` with `SPE5_SHUT_IN_OUT`). With it, the test
 * also requires the same condition and prints the time difference, which is recorded in
 * `docs/SPE5_VALIDATION.md`. Compositional native/WASM bit parity is not established (#156), so
 * the times are compared, not asserted equal.
 */
import { readFile, writeFile } from 'node:fs/promises';
import { describe, expect, it } from 'vitest';

import { comp_spe5_wag } from '../catalog/scenarios/comp_spe5_wag';
import type { CompositionalCaseConfig, CompositionalSnapshot } from '../compositional/types';
import initWasm, { CompositionalSimulator } from '../ressim/pkg/simulator.js';
import { buildScenarioRunPolicy } from '../scenario/runModel';
import {
  CompositionalSession,
  type CompositionalEngine,
  type CompositionalEngineFactory,
} from './compositionalSession';

const enabled = process.env.SPE5_WASM_REPLAY === '1';
const MONTH_DAYS = 30.4375;
/** The window the native acceptance replay asserts (`spe5_shut_in_tests.rs`). */
const EXPECTED_STOP_WINDOW_DAYS: [number, number] = [206 * MONTH_DAYS, 208 * MONTH_DAYS];

/** The worker's factory (`sim.worker.ts`), without the worker. */
const wasmFactory: CompositionalEngineFactory = {
  create: (config) => new CompositionalSimulator(config) as unknown as CompositionalEngine,
  restore: (checkpoint) => CompositionalSimulator.restore(checkpoint) as unknown as CompositionalEngine,
};

describe.skipIf(!enabled)('SPE5 Case 1 through the WASM worker path (#154)', () => {
  it('reaches the published shut-in with no step failure', { timeout: 6 * 3600 * 1000 }, async () => {
    const bytes = await readFile(new URL('../ressim/pkg/simulator_bg.wasm', import.meta.url));
    await initWasm({ module_or_path: bytes });

    const policy = buildScenarioRunPolicy({
      params: comp_spe5_wag.params,
      terminationPolicy: comp_spe5_wag.terminationPolicy,
    });
    const config = comp_spe5_wag.params.compositional as CompositionalCaseConfig;
    const session = CompositionalSession.create(wasmFactory, config);
    const reports: Array<{ day: number; stepIndex: number }> = [];
    let last: CompositionalSnapshot | null = null;
    const started = performance.now();
    try {
      const stop = await session.run(
        {
          steps: policy.steps,
          dtDays: policy.deltaTDays,
          snapshotEvery: policy.historyInterval,
          terminationPolicy: policy.terminationPolicy,
        },
        (snapshot, stepIndex) => {
          reports.push({ day: snapshot.time_days, stepIndex });
          last = snapshot;
        },
      );
      const wallS = (performance.now() - started) / 1000;
      const summary = {
        stop,
        wall_s: wallS,
        steps: policy.steps,
        dt_days: policy.deltaTDays,
        snapshot_every: policy.historyInterval,
        reports,
        final_snapshot: last,
      };
      console.log(JSON.stringify({ stop, wall_s: wallS, snapshots: reports.length }));
      if (process.env.SPE5_WASM_REPLAY_OUT) {
        await writeFile(process.env.SPE5_WASM_REPLAY_OUT, JSON.stringify(summary));
      }

      expect(stop.reason, JSON.stringify(stop)).toBe('completed');
      if (stop.reason !== 'completed') return;
      expect(stop.termination?.condition.kind).toBe('watercut-threshold');
      const day = stop.terminatedAtDays ?? Number.NaN;
      expect(day).toBe(session.timeDays);
      expect(day).toBeGreaterThanOrEqual(EXPECTED_STOP_WINDOW_DAYS[0]);
      expect(day).toBeLessThanOrEqual(EXPECTED_STOP_WINDOW_DAYS[1]);
      // The stopping state is the last report the worker would post.
      expect(reports[reports.length - 1].day).toBe(day);

      if (process.env.SPE5_NATIVE_SHUT_IN) {
        const native = JSON.parse(await readFile(process.env.SPE5_NATIVE_SHUT_IN, 'utf8'));
        expect(native.stopped?.reason).toBe('watercut');
        console.log(`native stop ${native.stopped.day} d, WASM stop ${day} d, WASM - native = ${day - native.stopped.day} d`);
      }
    } finally {
      session.dispose();
    }
  });
});
