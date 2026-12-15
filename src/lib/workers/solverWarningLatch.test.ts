import { describe, expect, it } from 'vitest';
import { SolverWarningLatch } from './solverWarningLatch';

describe('SolverWarningLatch', () => {
    it('keeps a warning from an unsnapshotted step until the next snapshot', () => {
        const latch = new SolverWarningLatch();
        // historyInterval = 2: steps 0 and 2 are snapshotted, step 1 is not.
        latch.observe('');
        expect(latch.take()).toBe('');
        latch.observe('FIM reached its minimum step');
        latch.observe(''); // step 2 clears the engine's warning
        expect(latch.take()).toBe('FIM reached its minimum step');
        expect(latch.take()).toBe('');
    });

    it('keeps the first warning since the last snapshot', () => {
        const latch = new SolverWarningLatch();
        latch.observe('first');
        latch.observe('second');
        expect(latch.take()).toBe('first');
    });

    it('ignores null and undefined from the binding', () => {
        const latch = new SolverWarningLatch();
        latch.observe(null);
        latch.observe(undefined);
        expect(latch.take()).toBe('');
    });
});
