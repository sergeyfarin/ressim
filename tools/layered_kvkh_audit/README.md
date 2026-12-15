# Layered waterflood kv/kh audit (#217, slice B of #212)

`sweep_vertical`'s 48 × 1 × 5 layered section with gravity on, a hydrostatic initial state, a
fully perforated producer on BHP and the injector on a reservoir-volume rate, swept over
kv/kh ∈ {0.001, 0.01, 0.1, 1} on IMPES, FIM and OPM Flow, at three grid levels and three
timestep levels each. Results and verdicts:
[`docs/BLACK_OIL_VALIDATION.md` → #217](../../docs/BLACK_OIL_VALIDATION.md#217--layered-waterflood-kvkh-sensitivity-against-flow-2026-12-15).

| File | What it does |
| --- | --- |
| `ladder.json` | The ladder, the injection rate and fixed time with how each was fixed before the sweep, and the proposed bands. |
| `run_study.py` | Writes the decks from the engine's own simulator (`tests::layered_kvkh_audit`), runs Flow on them, runs ResSim's IMPES and FIM natively, and writes ResSim's grid and well inputs for the prerequisite check. |
| `flow_record.py` | Converts each Flow run into the ResSim record shape (single-precision summary). |
| `prereq.py` | Depths, x and z transmissibilities, connection factors and the hydrostatic initial state against what Flow builds from the same deck (its INIT, `CTFAC`, and its own `EQUIL`). |
| `observables.py` | The observables and run checks, shared with the `layered-kvkh` ladder of `tools/opm_flow/grid_refinement_referee.py`. |
| `judge.py` | Refinement, sensitivity against Flow and run checks per kv/kh × solver, and the evidence tables. |
| `run_worker.mjs` | The base grid through the production worker (`sim.worker.ts` and the shipped wasm): achieved time, terminal status, solver work. |

From the repository root (about 50 minutes on 7 cores; the 192 × 1 × 20 runs dominate):

```bash
python3 tools/layered_kvkh_audit/run_study.py --out /tmp/kvkh --jobs 7
python3 tools/layered_kvkh_audit/prereq.py --out /tmp/kvkh
python3 tools/layered_kvkh_audit/judge.py --out /tmp/kvkh --markdown /tmp/kvkh/table.md
python3 tools/opm_flow/grid_refinement_referee.py --ladder layered-kvkh \
  --ressim-dir /tmp/kvkh/ressim --kvkh 0.1 --ts 2 --solvers fim impes
bash scripts/build-wasm.sh && node tools/layered_kvkh_audit/run_worker.mjs /tmp/kvkh/worker.json
```

The wellbore-density bracket (the producer's density fixed at pure oil and at pure water, to
bound the effect of ResSim's one-density wellbore against Flow's per-segment densities) is the
ResSim driver with `KVKH_PRODUCER_DENSITY`; the command is in the validation document.

Run records are not committed; the commands above regenerate them.
