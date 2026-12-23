import { describe, expect, it, vi } from 'vitest';

import { COMPOSITIONAL_CASE_SCHEMA, COMPOSITIONAL_CHECKPOINT_SCHEMA } from '../compositional/types';
import type {
  CompositionalCaseConfig,
  CompositionalCheckpoint,
  CompositionalSnapshot,
  CompositionalStepOutcome,
} from '../compositional/types';
import {
  CompositionalSession,
  compositionalStopMessage,
  describeCompositionalStop,
  type CompositionalEngine,
  type CompositionalEngineFactory,
} from './compositionalSession';

function config(): CompositionalCaseConfig {
  return {
    schema: COMPOSITIONAL_CASE_SCHEMA,
    fluid: 'pinned-ternary',
    grid: {
      cells: 3,
      dx_m: 60,
      dy_m: 6,
      dz_m: 6,
      porosity: 0.1,
      permeability_md: 100,
      rock_reference_pressure_bar: 68.9476,
      rock_compressibility_per_bar: 0,
    },
    relperm: { model: 'linear' },
    initial_pressure_bar: 75,
    initial_composition: [0.1, 0.3, 0.6],
    wells: [],
    gravity_enabled: false,
  };
}

/**
 * An engine that advances a clock and can be told to fail at a given step, or to accept at most
 * `maxDtDays` of any step it is asked for — which is what the real engine does after a cut.
 */
function fakeEngine(
  options: {
    failAtStep?: number;
    failKind?: string;
    maxDtDays?: number;
    surfaceRates?: (step: number) => CompositionalSnapshot['well_surface_rates'];
  } = {},
): CompositionalEngine {
  let time = 0;
  let step = 0;
  const snapshot = (): CompositionalSnapshot => ({
    time_days: time,
    component_ids: ['CO2', 'C1', 'C10'],
    pressure: [75, 75, 75],
    composition: [
      [0.1, 0.1, 0.1],
      [0.3, 0.3, 0.3],
      [0.6, 0.6, 0.6],
    ],
    phase_state: ['two-phase', 'two-phase', 'two-phase'],
    vapour_saturation: [0.3, 0.3, 0.3],
    inventory: [1, 3, 6],
    cumulative_well_moles: [],
    ...(options.surfaceRates ? { well_surface_rates: options.surfaceRates(step) } : {}),
  });
  return {
    step(dtDays: number): CompositionalStepOutcome {
      step += 1;
      if (options.failAtStep !== undefined && step > options.failAtStep) {
        return {
          accepted_dt_days: null,
          time_days: time,
          attempts: 6,
          newton_iterations: 30,
          failure: { kind: options.failKind ?? 'Flash', message: 'the flash did not resolve' },
          well_controls: [],
        };
      }
      const accepted = Math.min(dtDays, options.maxDtDays ?? Infinity);
      time += accepted;
      return {
        accepted_dt_days: accepted,
        time_days: time,
        attempts: 1,
        newton_iterations: 3,
        failure: null,
        well_controls: [],
      };
    },
    getSnapshot: snapshot,
    getTime: () => time,
    checkpoint: (): CompositionalCheckpoint => ({
      schema: COMPOSITIONAL_CHECKPOINT_SCHEMA,
      config: config(),
      time_days: time,
      pressure: [75, 75, 75],
      composition: [
        [0.1, 0.3, 0.6],
        [0.1, 0.3, 0.6],
        [0.1, 0.3, 0.6],
      ],
    }),
  };
}

function factory(engine: CompositionalEngine): CompositionalEngineFactory {
  return { create: () => engine, restore: () => engine };
}

describe('CompositionalSession', () => {
  it('runs a batch and reports a snapshot per step by default', async () => {
    const session = CompositionalSession.create(factory(fakeEngine()), config());
    const seen: number[] = [];
    const stop = await session.run({ steps: 4, dtDays: 0.5 }, (snapshot) => seen.push(snapshot.time_days));

    expect(stop).toEqual({ reason: 'completed', completedSteps: 4 });
    expect(seen).toEqual([0.5, 1, 1.5, 2]);
    expect(session.timeDays).toBe(2);
  });

  it('honours snapshotEvery, and always reports the final step', async () => {
    const session = CompositionalSession.create(factory(fakeEngine()), config());
    const seen: number[] = [];
    await session.run({ steps: 5, dtDays: 1, snapshotEvery: 2 }, (snapshot) =>
      seen.push(snapshot.time_days),
    );
    // Steps 2 and 4 by the interval, and step 5 because it is the last.
    expect(seen).toEqual([2, 4, 5]);
  });

  it('ends the batch on a failed step and reports where it got to', async () => {
    const session = CompositionalSession.create(factory(fakeEngine({ failAtStep: 2 })), config());
    const seen: number[] = [];
    const stop = await session.run({ steps: 10, dtDays: 0.5 }, (snapshot) =>
      seen.push(snapshot.time_days),
    );

    expect(stop.reason).toBe('failed');
    expect(stop.completedSteps).toBe(2);
    if (stop.reason === 'failed') {
      expect(stop.failure.kind).toBe('Flash');
      expect(stop.failure.timeDays).toBe(1);
    }
    // The last accepted state is still reported, so a UI shows where the run actually reached.
    expect(seen[seen.length - 1]).toBe(1);
  });

  it('does not advance past a failure', async () => {
    const engine = fakeEngine({ failAtStep: 1 });
    const stepSpy = vi.spyOn(engine, 'step');
    const session = CompositionalSession.create(factory(engine), config());
    await session.run({ steps: 20, dtDays: 0.5 }, () => {});
    // One good step, one that fails, and then it stops asking.
    expect(stepSpy).toHaveBeenCalledTimes(2);
  });

  it('stops when asked, before taking the next step', async () => {
    const engine = fakeEngine();
    const session = CompositionalSession.create(factory(engine), config());
    let calls = 0;
    const stop = await session.run({ steps: 10, dtDays: 1 }, () => {
      calls += 1;
      if (calls === 2) {
        session.requestStop();
      }
    });
    expect(stop.reason).toBe('user');
    expect(stop.completedSteps).toBe(2);
  });

  it('reaches every report time when the engine accepts a cut step', async () => {
    // The engine accepts at most 0.2 d of each request, as it does after cutting a step. A report
    // step is simulated time, so each one takes several calls and still lands on its time.
    const engine = fakeEngine({ maxDtDays: 0.2 });
    const stepSpy = vi.spyOn(engine, 'step');
    const session = CompositionalSession.create(factory(engine), config());
    const seen: number[] = [];
    const stop = await session.run({ steps: 4, dtDays: 0.5 }, (snapshot) => seen.push(snapshot.time_days));

    expect(stop).toEqual({ reason: 'completed', completedSteps: 4 });
    expect(seen.map((t) => Number(t.toFixed(9)))).toEqual([0.5, 1, 1.5, 2]);
    expect(session.timeDays).toBeCloseTo(2, 12);
    // The remainder is requested, not a fresh full step: 0.2 + 0.2 + 0.1 per report step.
    expect(stepSpy.mock.calls.slice(0, 3).map(([dt]) => Number(dt.toFixed(9)))).toEqual([0.5, 0.3, 0.1]);
  });

  it('continues from the engine clock, so a second batch reports at its own times', async () => {
    const session = CompositionalSession.create(factory(fakeEngine()), config());
    await session.run({ steps: 2, dtDays: 1 }, () => {});
    const seen: number[] = [];
    await session.run({ steps: 2, dtDays: 1 }, (snapshot) => seen.push(snapshot.time_days));
    expect(seen).toEqual([3, 4]);
  });

  it('yields after every report step, so a stop request can arrive mid-batch', async () => {
    const session = CompositionalSession.create(factory(fakeEngine()), config());
    let yields = 0;
    const stop = await session.run({ steps: 10, dtDays: 1 }, () => {}, async () => {
      yields += 1;
      // What the worker's message handler does when the stop message lands during a yield.
      if (yields === 3) session.requestStop();
    });
    expect(stop).toEqual({ reason: 'user', completedSteps: 3 });
  });

  it('stops at the first report that matches a termination policy', async () => {
    const engine = fakeEngine({
      surfaceRates: (step) => [
        {
          liquid_m3_per_day: -100,
          // GOR 50 on step 1, then 150: the policy crosses between the two reports.
          vapour_m3_per_day: step >= 2 ? -15_000 : -5_000,
        },
      ],
    });
    const session = CompositionalSession.create(factory(engine), config());
    const seen: number[] = [];
    const stop = await session.run({
      steps: 10,
      dtDays: 1,
      snapshotEvery: 5,
      terminationPolicy: {
        mode: 'any',
        conditions: [{ kind: 'gor-threshold', relation: 'gte', value: 100, scope: 'producer' }],
      },
    }, (snapshot) => seen.push(snapshot.time_days));

    expect(stop.reason).toBe('completed');
    expect(stop.completedSteps).toBe(2);
    if (stop.reason === 'completed') {
      expect(stop.termination?.summary).toContain('GOR threshold reached');
      expect(stop.termination?.actualValue).toBeCloseTo(150, 9);
    }
    // The matching step is reported even though snapshotEvery would have skipped it, so the
    // stopping report is in the run's history and not only in the stop message.
    expect(seen).toEqual([2]);
    expect(session.timeDays).toBe(2);
  });

  // #154: the policy is evaluated after every accepted engine step, not once per report interval.
  // The engine accepts 0.25 d of each request here, so a 1 d report takes four calls; calls 5-8
  // are the second report.
  const crossingOnCall = (call: number) => (step: number) => [{
    liquid_m3_per_day: -100,
    vapour_m3_per_day: step === call ? -15_000 : -5_000,
  }];
  const gorPolicy = {
    mode: 'any' as const,
    conditions: [{ kind: 'gor-threshold' as const, relation: 'gte' as const, value: 100, scope: 'producer' as const }],
  };

  it('stops on a crossing at an intermediate accepted step that falls back before the report', async () => {
    const engine = fakeEngine({ maxDtDays: 0.25, surfaceRates: crossingOnCall(6) });
    const stepSpy = vi.spyOn(engine, 'step');
    const session = CompositionalSession.create(factory(engine), config());
    const seen: Array<[number, number]> = [];
    const stop = await session.run(
      { steps: 4, dtDays: 1, snapshotEvery: 4, terminationPolicy: gorPolicy },
      (snapshot, stepIndex) => seen.push([snapshot.time_days, stepIndex]),
    );

    // GOR is 150 only after call 6, at 1.5 d; by the 2 d report it is back at 50.
    expect(stop.reason).toBe('completed');
    if (stop.reason === 'completed') {
      expect(stop.termination?.actualValue).toBeCloseTo(150, 9);
      expect(stop.terminatedAtDays).toBe(1.5);
    }
    // One whole report interval, then part of the second.
    expect(stop.completedSteps).toBe(1);
    expect(seen).toEqual([[1.5, 1]]);
    expect(session.timeDays).toBe(1.5);
    expect(stepSpy).toHaveBeenCalledTimes(6);
  });

  it('stops on the crossing step before a later step in the same interval can fail', async () => {
    // Call 6 crosses; call 7, later in the same interval, would fail.
    const engine = fakeEngine({ maxDtDays: 0.25, failAtStep: 6, surfaceRates: crossingOnCall(6) });
    const stepSpy = vi.spyOn(engine, 'step');
    const session = CompositionalSession.create(factory(engine), config());
    const seen: number[] = [];
    const stop = await session.run(
      { steps: 4, dtDays: 1, terminationPolicy: gorPolicy },
      (snapshot) => seen.push(snapshot.time_days),
    );

    expect(stop.reason).toBe('completed');
    if (stop.reason === 'completed') {
      expect(stop.termination?.summary).toContain('GOR threshold reached');
      expect(stop.terminatedAtDays).toBe(1.5);
    }
    expect(stop.completedSteps).toBe(1);
    expect(seen).toEqual([1, 1.5]);
    // The failing step is never attempted.
    expect(stepSpy).toHaveBeenCalledTimes(6);
  });

  it('calls a crossing inside the final interval an early stop, and one at its end not', async () => {
    const inside = CompositionalSession.create(
      factory(fakeEngine({ maxDtDays: 0.25, surfaceRates: crossingOnCall(7) })),
      config(),
    );
    const early = await inside.run({ steps: 2, dtDays: 1, terminationPolicy: gorPolicy }, () => {});
    expect(early.reason === 'completed' && early.termination).toBeTruthy();
    expect(early.completedSteps).toBe(1);

    const atEnd = CompositionalSession.create(
      factory(fakeEngine({ maxDtDays: 0.25, surfaceRates: crossingOnCall(8) })),
      config(),
    );
    expect(await atEnd.run({ steps: 2, dtDays: 1, terminationPolicy: gorPolicy }, () => {}))
      .toEqual({ reason: 'completed', completedSteps: 2 });
  });

  it('runs to the requested horizon when no termination condition matches', async () => {
    const engine = fakeEngine({
      surfaceRates: () => [{ liquid_m3_per_day: -100, vapour_m3_per_day: -5_000 }],
    });
    const session = CompositionalSession.create(factory(engine), config());
    const seen: number[] = [];
    const stop = await session.run({
      steps: 4,
      dtDays: 1,
      snapshotEvery: 2,
      terminationPolicy: {
        mode: 'any',
        conditions: [{ kind: 'gor-threshold', relation: 'gte', value: 100, scope: 'producer' }],
      },
    }, (snapshot) => seen.push(snapshot.time_days));

    expect(stop).toEqual({ reason: 'completed', completedSteps: 4 });
    expect(seen).toEqual([2, 4]);
  });

  it('does not call a match on the final requested step an early stop', async () => {
    const engine = fakeEngine({
      // Only the third and final step crosses the threshold.
      surfaceRates: (step) => [{
        liquid_m3_per_day: -100,
        vapour_m3_per_day: step >= 3 ? -15_000 : -1_000,
      }],
    });
    const session = CompositionalSession.create(factory(engine), config());
    const stop = await session.run({
      steps: 3,
      dtDays: 1,
      terminationPolicy: {
        mode: 'any',
        conditions: [{ kind: 'gor-threshold', relation: 'gte', value: 100, scope: 'producer' }],
      },
    }, () => {});

    expect(stop).toEqual({ reason: 'completed', completedSteps: 3 });
  });

  it('applies a policy to a restored session', async () => {
    const engine = fakeEngine({
      surfaceRates: () => [{ liquid_m3_per_day: -100, vapour_m3_per_day: -15_000 }],
    });
    const session = CompositionalSession.restore(factory(engine), engine.checkpoint());
    const stop = await session.run({
      steps: 5,
      dtDays: 1,
      terminationPolicy: {
        mode: 'any',
        conditions: [{ kind: 'gor-threshold', relation: 'gte', value: 100, scope: 'producer' }],
      },
    }, () => {});

    expect(stop.reason).toBe('completed');
    expect(stop.completedSteps).toBe(1);
    if (stop.reason === 'completed') {
      expect(stop.termination?.summary).toContain('GOR threshold reached');
    }
  });

  it('reports an early termination without solver vocabulary', () => {
    expect(describeCompositionalStop({
      reason: 'completed',
      completedSteps: 2,
      termination: {
        summary: 'GOR threshold reached (150.000 >= 100.000).',
        condition: { kind: 'gor-threshold', relation: 'gte', value: 100, scope: 'producer' },
        actualValue: 150,
      },
    })).toBe('Finished 2 steps early: GOR threshold reached (150.000 >= 100.000).');
  });

  it('restores from a checkpoint and keeps its config', () => {
    const engine = fakeEngine();
    const checkpoint = engine.checkpoint();
    const session = CompositionalSession.restore(factory(engine), checkpoint);
    expect(session.config).toEqual(checkpoint.config);
  });
});

describe('describeCompositionalStop', () => {
  it('translates each failure kind into something actionable', () => {
    const cases: Array<[string, RegExp]> = [
      ['Flash', /fluid description could not be resolved/i],
      ['Admissibility', /cell or well reached a state the model does not allow/i],
      ['Nonlinear', /could not converge/i],
      ['Budget', /cut as far as it is allowed/i],
    ];
    for (const [kind, expected] of cases) {
      const message = describeCompositionalStop({
        reason: 'failed',
        completedSteps: 3,
        failure: { kind, message: 'raw', timeDays: 1.5 },
      });
      expect(message).toMatch(expected);
      // No solver vocabulary leaks through.
      expect(message).not.toMatch(/jacobian|residual|newton/i);
    }
  });

  it('says how far a run got, in days', () => {
    const message = describeCompositionalStop({
      reason: 'failed',
      completedSteps: 3,
      failure: { kind: 'Flash', message: 'raw', timeDays: 1.5 },
    });
    expect(message).toContain('1.500 days');
  });

  it('reports a completed and a user-stopped batch plainly', () => {
    expect(describeCompositionalStop({ reason: 'completed', completedSteps: 7 })).toContain('7');
    expect(describeCompositionalStop({ reason: 'user', completedSteps: 2 })).toMatch(/stopped/i);
  });
});

describe('compositionalStopMessage', () => {
  it('carries the early-stop summary on the worker payload', () => {
    expect(compositionalStopMessage({
      reason: 'completed',
      completedSteps: 2,
      termination: {
        summary: 'GOR threshold reached.',
        condition: { kind: 'gor-threshold', relation: 'gte', value: 100, scope: 'producer' },
        actualValue: 150,
      },
    })).toEqual({
      reason: 'completed',
      completedSteps: 2,
      message: 'Finished 2 steps early: GOR threshold reached.',
      terminationSummary: 'GOR threshold reached.',
    });
  });

  it('carries the time of the matching step when it is known', () => {
    expect(compositionalStopMessage({
      reason: 'completed',
      completedSteps: 1,
      terminatedAtDays: 1.5,
      termination: {
        summary: 'GOR threshold reached.',
        condition: { kind: 'gor-threshold', relation: 'gte', value: 100, scope: 'producer' },
        actualValue: 150,
      },
    })).toEqual({
      reason: 'completed',
      completedSteps: 1,
      message: 'Finished 1 steps early, at 1.500 days: GOR threshold reached.',
      terminationSummary: 'GOR threshold reached.',
      terminatedAtDays: 1.5,
    });
  });

  it('omits the summary for a normal completion and keeps a failure payload', () => {
    expect(compositionalStopMessage({ reason: 'completed', completedSteps: 240 }))
      .not.toHaveProperty('terminationSummary');

    const failed = compositionalStopMessage({
      reason: 'failed',
      completedSteps: 3,
      failure: { kind: 'Flash', message: 'raw', timeDays: 1.5 },
    });
    expect(failed.failure).toEqual({ kind: 'Flash', message: 'raw', timeDays: 1.5 });
    expect(failed).not.toHaveProperty('terminationSummary');
  });
});
