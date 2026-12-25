//! Test-only count of the work that exists to feed the FIM trace (#268).
//!
//! A run nobody reads must do none of it, and that cannot be seen from the results, which are the
//! same either way. The counters are per thread, like the test harness's threads.

use std::cell::Cell;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    TraceLine,
    UpwindSnapshot,
    ResidualDetail,
    BasinEscapeProbe,
}

pub(crate) const KINDS: [Kind; 4] = [
    Kind::TraceLine,
    Kind::UpwindSnapshot,
    Kind::ResidualDetail,
    Kind::BasinEscapeProbe,
];

thread_local! {
    static COUNTS: Cell<[usize; KINDS.len()]> = const { Cell::new([0; KINDS.len()]) };
}

pub(crate) fn note(kind: Kind) {
    COUNTS.with(|counts| {
        let mut next = counts.get();
        next[kind as usize] += 1;
        counts.set(next);
    });
}

/// Returns the counts since the last call, in [`KINDS`] order, and clears them.
pub(crate) fn take() -> [usize; KINDS.len()] {
    COUNTS.with(|counts| counts.replace([0; KINDS.len()]))
}
