# Layered waterflood kv/kh audit (#217, slice B of #212)

`sweep_vertical`'s 48 × 1 × 5 layered section with gravity on, a hydrostatic initial state, a
fully perforated producer on BHP and the injector on a reservoir-volume rate, swept over
kv/kh ∈ {0.001, 0.01, 0.1, 1} on IMPES, FIM and OPM Flow, at three timestep levels on every grid.
Results and verdicts:
[`docs/BLACK_OIL_VALIDATION.md` → #217](../../docs/BLACK_OIL_VALIDATION.md#217--layered-waterflood-kvkh-sensitivity-against-flow-2026-12-15).

| File | What it does |
| --- | --- |
| `ladder.json` | #217's ladder (every cell split r × r, which moves the end-column wells), the injection rate and fixed time with how each was fixed before the sweep, and the bands with their basis (approved on #235). |
| `ladder-z.json` | The same study on a layers-only ladder, 48 × 1 × 5, 10, 20, 40, which keeps dx and the wells in place (#235 decisions 4 and 3). The grid axis refines over its `refinement_grid_levels`, the finest three. Runs keyed `-z<r>`. |
| `study_ladder.py` | Reads the ladder `KVKH_LADDER` names (default `ladder.json`) and the run keys, for every tool here and the referee. |
| `run_study.py` | Writes the decks from the engine's own simulator (`tests::layered_kvkh_audit`), runs Flow on them, runs ResSim's IMPES and FIM natively, and writes ResSim's grid and well inputs for the prerequisite check. |
| `flow_record.py` | Converts each Flow run into the ResSim record shape (single-precision summary). |
| `prereq.py` | Depths, x and z transmissibilities, connection factors and the hydrostatic initial state against what Flow builds from the same deck (its INIT, `CTFAC`, and its own `EQUIL`). |
| `observables.py` | The observables and run checks, shared with the `layered-kvkh` ladder of `tools/opm_flow/grid_refinement_referee.py`. |
| `judge.py` | Refinement, sensitivity against Flow and run checks per kv/kh × solver, and the evidence tables. |
| `evidence/` | The judge's committed output, records built from `ec3004fc` with Flow 2026.10: tables for all three ladders, and JSON with every run's observables and checks. Replace it when the study is rerun or re-judged. The JSON is Python's (it uses `NaN`). |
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

For the layers-only ladder, set `KVKH_LADDER=$PWD/tools/layered_kvkh_audit/ladder-z.json` on every
command and give it its own `--out` (about 17 minutes on 7 cores).

The commands above regenerate the run records. Each ResSim record carries its build revision,
test-binary hash and deck hash. If a partial rerun leaves records from different builds, rerun
the native stage for the full ladder before judging. To replay archived records from before
per-record stamping, pass `judge.py --legacy-ressim-revision <recorded build revision>`. The
judge marks the reported revision as unverified and refuses to mix legacy and stamped records.

The prerequisite check verifies both Flow decks and their run stamps against the native
prerequisite build before comparing the numbers. For older unstamped prerequisite inputs, use
`run_study.py --stage prereq` to regenerate the native records. The numerical tolerance flags
differences for review, including the small Darcy constant offset tracked in #232.
