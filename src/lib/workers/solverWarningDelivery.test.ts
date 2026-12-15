import fs from 'fs';
import path from 'path';
import { describe, expect, it } from 'vitest';

// Runes stores and the worker cannot run under vitest here, so this pins their wiring: a batch
// reports exactly the solver warnings its own steps raised (PR #224 review). The latch itself is
// tested behaviourally in solverWarningLatch.test.ts.
const worker = fs.readFileSync(path.join(__dirname, 'sim.worker.ts'), 'utf8');
const store = fs.readFileSync(path.join(__dirname, '../stores/runtimeStore.svelte.ts'), 'utf8');

function body(source: string, start: RegExp): string {
    const from = source.search(start);
    expect(from, String(start)).toBeGreaterThanOrEqual(0);
    return source.slice(from, from + 1500);
}

describe('solver warning delivery between worker and store', () => {
    it('observes the engine warning after every step, and only there', () => {
        expect(worker.match(/getLastSolverWarning\(\)/g)).toHaveLength(1);
        expect(worker).toMatch(/simulator\.step\(deltaTDays\);[\s\S]{0,120}solverWarningLatch\.observe\(simulator\.getLastSolverWarning\(\)\)/);
    });

    it('hands a pending warning to the next snapshot or to the stopped event', () => {
        expect(body(worker, /function getStatePayload/)).toMatch(/solverWarning = solverWarningLatch\.take\(\)/);
        expect(body(worker, /function postStopped/)).toMatch(/solverWarning: solverWarningLatch\.take\(\)/);
    });

    it('starts each batch with an empty latch', () => {
        expect(worker).toMatch(/stopRequested = false;\s*solverWarningLatch\.take\(\);\s*post\('runStarted'/);
    });

    it('counts a warning that arrives with the stopped event', () => {
        expect(body(store, /message\.type === 'stopped'/)).toMatch(
            /message\.solverWarning && !this\.latestStepSolverWarning\) \{\s*this\.convergenceHitCount \+= 1;/,
        );
    });
});
