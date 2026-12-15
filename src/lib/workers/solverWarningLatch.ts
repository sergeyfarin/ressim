/**
 * Holds a solver warning from a step the worker did not snapshot until the next snapshot does.
 *
 * The engine clears its warning at the start of every step, and the worker emits a `state`
 * snapshot only every `historyInterval` steps. Without a latch, a warning from a step between
 * snapshots was overwritten by the next step and never reached the store (PR #224 review). The
 * first warning since the last snapshot is the one kept: the store counts rising edges, so one
 * warning per snapshot is what it can see either way.
 */
export class SolverWarningLatch {
    #pending = '';

    /** Record the engine's warning after a step; an empty string records nothing. */
    observe(warning: string | null | undefined): void {
        if (warning && !this.#pending) {
            this.#pending = warning;
        }
    }

    /** The warning to put on the snapshot being built, clearing the latch. */
    take(): string {
        const warning = this.#pending;
        this.#pending = '';
        return warning;
    }
}
