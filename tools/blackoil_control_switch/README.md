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
| `run_native.py` | Replays those calls through `ressim-py`, records FIM solver work, and fails unless native equals the worker bit for bit. It writes `native.json` even on a mismatch, so the difference can be read. |
| `parity_records.py` | The native = worker comparison that `run_native.py` and `judge.py` share, with a drift-checked copy of the parity gate's `same()`. |
| `judge.py` | Compares every accepted substep with the oracle, applies #216's bands, refinement and sensitivity rules, and writes the evidence tables. Refuses to judge records that fail native parity, and measures the oracle's own error (h against h/2) on every run. Carries a checked copy of `richardson()` from `tools/opm_flow/grid_refinement_referee.py`. |
| `check_judge.py` | Tampers with copies of recorded runs and fails unless the judge returns the expected contradicted, inconclusive or refused verdict. The tampers on both records: control flipped; rate history, a scheduled report, the terminal message or the flowing BHP removed; a worker error; production at a zero target. On one record only, which the judge must refuse: a worker substep removed, a native run's reports removed, a native pressure moved. Also an oracle step too coarse to judge with. |
| `impes_trace.patch` | Diagnostic only, never committed to the engine. For every IMPES trial it prints the control the transport used, the controls the crossing check re-resolves at the start and trial pressures, each volume-balance iteration's pressure-equation, volume and well-rate residuals, every step factor with the one that set the retry size, the transported masses and the saturation bounds. It also adds an ignored driver test. |

From the repository root:

```bash
bash scripts/build-wasm.sh
cargo build --manifest-path Cargo.toml -p ressim-py --release
python3 tools/blackoil_control_switch/oracle.py tools/blackoil_control_switch/ladder.json
node tools/blackoil_control_switch/run_worker.mjs
python3 tools/blackoil_control_switch/run_native.py
python3 tools/blackoil_control_switch/judge.py --markdown tools/blackoil_control_switch/records/table.md
python3 tools/blackoil_control_switch/check_judge.py
```

To trace the IMPES trials (#216 asks for the first failing attempt and the gate that rejected
it), apply the patch in a scratch worktree and run the driver; `PROBE216_Q` is the target:

```bash
git worktree add --detach .claude/worktrees/probe-216 HEAD
cd .claude/worktrees/probe-216 && git apply tools/blackoil_control_switch/impes_trace.patch
PROBE216=1 PROBE216_Q=1.0 cargo test --manifest-path src/lib/ressim/Cargo.toml \
  probe216_impes_switch_trace -- --ignored --nocapture 2>&1 | grep PROBE216
```

`records/` is not committed; the commands above regenerate it in about 30 seconds (the oracle
integrations dominate). The gated regressions this audit leaves behind are
`physics_wells_sources_rate_producer_on_target_matches_closed_cell_ode_on_both_solvers` and
`physics_wells_sources_zero_rate_producer_produces_nothing_on_both_solvers`.
