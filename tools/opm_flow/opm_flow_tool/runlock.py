"""One lock per cached Flow run directory, shared by everything that reads or replaces it (#166).

A run directory is replaced whole by a rerun (fresh directory, then swap). A reader that checks a
run's record and then parses its output must see one run throughout: if the swap lands in
between, it validates one run and consumes another. Readers hold the lock shared from looking the
run up until they have read everything they need, so they also never see a swap half done (the
old run removed, the new one not yet renamed in). A rerun takes it exclusively only for the swap,
so Flow itself runs unlocked and readers of other cases are never blocked.

The lock is an advisory `flock` on a file beside the run directory, never inside it, so it survives
the swap. POSIX only, like the rest of the Flow tooling.
"""

from __future__ import annotations

import fcntl
from collections.abc import Iterator
from contextlib import contextmanager
from pathlib import Path


def lock_path(run_dir: Path) -> Path:
    return run_dir.parent / f".{run_dir.name}.lock"


@contextmanager
def run_lock(run_dir: Path, *, exclusive: bool) -> Iterator[None]:
    """Hold `run_dir`'s lock: exclusive to replace the run, shared to read it."""
    run_dir.parent.mkdir(parents=True, exist_ok=True)
    with open(lock_path(run_dir), "a") as handle:
        fcntl.flock(handle, fcntl.LOCK_EX if exclusive else fcntl.LOCK_SH)
        try:
            yield
        finally:
            fcntl.flock(handle, fcntl.LOCK_UN)
