# ResSim OPM Flow Tools

Offline tooling for translating selected ResSim predefined cases into Eclipse-style decks, running the installed `flow` executable, and writing stable JSON artifacts for the frontend catalog.

Use `uv` for every command from this directory or the repo root:

```bash
uv run --directory tools/opm_flow python -m opm_flow_tool.cli generate-deck wf_bl1d --output tmp/opm-flow-runs/decks/wf_bl1d.DATA
uv run --directory tools/opm_flow python -m opm_flow_tool.cli run-flow wf_bl1d
uv run --directory tools/opm_flow python -m opm_flow_tool.cli build-artifacts all
```

Current scope is deliberately narrow while FIM is postponed: `wf_bl1d` and `spe1_gas_injection`. Generated artifacts include provenance and unit metadata even when no parsed OPM summary is available yet.

## Summary parsing (RUNSUM/SEPARATE → `.RSM`)

Both decks request `RUNSUM` + `SEPARATE` in their `SUMMARY` section, so a real `flow` run writes a text `.RSM` summary alongside the binary output. `build_artifact()` looks for `<run-root>/<case-key>/*.RSM`; if found, `opm_flow_tool/summary.py` parses it and the artifact status becomes `parsed` with real series data. If the run directory exists but no `.RSM` is found, status is `flow-run`; if the `.RSM` exists but fails to parse (or is missing an expected curve), status is `error` with the reason in `notes`. Never crashes `build-artifacts all` for one bad case.

The parser's column-layout assumptions (fixed-width fields, uniform gap between columns, header/data separator found by scanning forward from the `TIME` row rather than taking the first dashed line in the page) were reverse-engineered from and validated against **real** `flow 2026.04` output — see `tests/fixtures/*.RSM`, which are trimmed excerpts of actual runs, not hand-authored samples. `flow 2026.10` writes the same layout: every catalog artifact rebuilt from 2026.10 runs on 2026-11-30 came out identical (#166). A different Flow version could format differently; if a future run disagrees, fix `summary.py` and its fixtures together against a fresh real run.

`run-flow` stages the deck in a fresh directory, runs Flow there, and swaps that directory in for the case's run directory only when Flow succeeds, so an overlapping run cannot change the deck Flow reads and a failed run leaves the previous one intact. Beside the output it writes `RUN.json`: the `flow --version` that ran the deck, the deck's sha256 and the Flow options. `build-artifacts` stamps an artifact's `flowVersion` from it and refuses the run unless the deck and the options match the case as it stands, so an artifact always names the Flow that produced its numbers and never carries another deck's or another option set's curves. A run directory without `RUN.json` is refused; rerun `run-flow`. `build-artifacts` looks the run up, checks the record and parses the summary under a shared per-case lock (`.<case>.lock` beside the run directory), and `run-flow` swaps a new run in only under that lock exclusively, so a rerun cannot replace the run between the check and the parse, and its swap is never seen half done (old run removed, new one not yet in place) and published as a case that has never run. A `flow` whose `--version` query fails stops `run-flow` before it runs.

Run the Python tests from this directory: `uv run pytest`.
The small-direct inventory tests need Flow's system numpy/opm.io environment; from the repo root run
`PYTHONPATH=tools/opm_flow uv run --no-project --python /usr/bin/python3 python -m unittest discover -s tools/opm_flow/tests -p test_small_direct_inventory.py`.
They verify irregular accepted-step integration, surface water/gas injection, and missing or
nonfinite inventory evidence. The artifact-only uv environment skips these optional tests.

## Known deck-physics caveat (2026-07-16)

The `wf_bl1d` OPM reference deck runs successfully and parses cleanly, but its oil-rate behavior is suspect: FOPR is negligible (~1e-4 sm3/day) and essentially flat for the entire 50-day run, while FWPR tracks FWIR almost exactly from the very first 0.25-day timestep — i.e. the deck shows near-instant water breakthrough rather than a Buckley-Leverett-style front arriving after significant PVI. This was **not** debugged further (out of scope for the pipeline work that surfaced it); treat the current `wf_bl1d.json` artifact's oil-rate/water-rate series as parsed-and-plumbed but **not yet validated as a meaningful reference** until this is investigated. See `TODO.md`.
