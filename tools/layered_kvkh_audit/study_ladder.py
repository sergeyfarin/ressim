"""The ladder a #217 study runs, and the run keys it names its decks and records by.

`ladder.json` is #217's ladder: every grid level splits each base cell r x r, so the wells,
which stay in the end columns, move with the cell centres. `ladder-z.json` splits only the
layers (48 x 1 x 5r): the wells and dx stay put (#235, decision 4). Set `KVKH_LADDER` to the
ladder file to use; every tool here, and `grid_refinement_referee.py --ladder layered-kvkh`,
reads the same one. Keys are `kvkh-<kv/kh>-r<r>` on the first and `kvkh-<kv/kh>-z<r>` on the
second, so the two studies' runs can never be mistaken for each other.
"""
from __future__ import annotations

import json
import os
from pathlib import Path

HERE = Path(__file__).resolve().parent
LADDER_PATH = Path(os.environ.get("KVKH_LADDER") or HERE / "ladder.json")
LADDER = json.loads(LADDER_PATH.read_text())
# How the grid levels refine: "xz" (both directions, #217's ladder) or "z" (layers only).
GRID_MODE = LADDER.get("grid_mode", "xz")
if GRID_MODE not in ("xz", "z"):
    raise SystemExit(f"{LADDER_PATH}: grid_mode must be 'xz' or 'z', not {GRID_MODE!r}")
LEVEL_LETTER = {"xz": "r", "z": "z"}[GRID_MODE]


def kvkh_text(kvkh: float) -> str:
    """kv/kh as Rust's `{}` writes an f64: 0.001, 0.01, 0.1, 1 (not 1.0)."""
    text = repr(float(kvkh))
    return text[:-2] if text.endswith(".0") else text


def key(kvkh: float, refine: int) -> str:
    return f"kvkh-{kvkh_text(kvkh)}-{LEVEL_LETTER}{refine}"
