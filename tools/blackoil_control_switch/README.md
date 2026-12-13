# Black-oil control-switch audit (#216, slice A of #212)

One closed black-oil cell, one producer on rate control with a 290 bar minimum-BHP limit,
swept over producer targets that bracket the switch to BHP control, on IMPES and FIM, at five
timestep levels, against an independent ODE oracle. Results and verdicts:
[`docs/BLACK_OIL_VALIDATION.md` → #216](../../docs/BLACK_OIL_VALIDATION.md#216--one-cell-producer-through-its-rate-to-bhp-switch-2026-12-13).

| File | What it does |
| --- | --- |
| `ladder.json` | The #209 worker payload (`base`), the target ladder, the timestep levels, and the runs. |
| `oracle.py` | Independent ODE for the closed cell, written from the documented property laws and Peaceman well index (standard library only). `--design` finds the target for a chosen switch time. |
| `run_worker.mjs` | Runs every ladder entry through the production `sim.worker.ts` and the shipped wasm bundle, and records the worker's setter calls. |
| `run_native.py` | Replays those calls through `ressim-py`, records FIM solver work, and fails unless native equals the worker bit for bit. |
| `judge.py` | Compares every accepted substep with the oracle, applies #216's bands and writes the evidence tables. |

From the repository root:

```bash
bash scripts/build-wasm.sh
cargo build --manifest-path Cargo.toml -p ressim-py --release
python3 tools/blackoil_control_switch/oracle.py tools/blackoil_control_switch/ladder.json
node tools/blackoil_control_switch/run_worker.mjs
python3 tools/blackoil_control_switch/run_native.py
python3 tools/blackoil_control_switch/judge.py --markdown tools/blackoil_control_switch/records/table.md
```

`records/` is not committed; the commands above regenerate it in about 30 seconds (the oracle
integrations dominate). The gated regressions this audit leaves behind are
`physics_wells_sources_rate_producer_on_target_matches_closed_cell_ode_on_both_solvers` and
`physics_wells_sources_zero_rate_producer_produces_nothing_on_both_solvers`.
