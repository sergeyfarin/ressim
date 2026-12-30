# Compositional phase-appearance audit (#218, slice C of #212)

One closed cell of undersaturated liquid, one producer on BHP control, swept over producer BHPs
that bracket the saturation pressure, at five timestep levels, against OPM and, where OPM cannot
referee, JutulDarcy. Results
and verdicts:
[`docs/COMPOSITIONAL_VALIDATION.md` → #218](../../docs/COMPOSITIONAL_VALIDATION.md#218--phase-appearance-across-a-producer-bhp-bracket-2026-12-22).

The committed inputs and fixtures are in `opm/compositional/depletion/appearance/`:

| File | What it holds |
| --- | --- |
| `study.json` | The frozen ladder: the worker payload, both fluids, the BHPs and the timestep levels. The engine tests, the worker runner, the decks and the judge all read this one file. |
| `saturation_pressure.json` | Oracle 1, from `saturation.py`. |
| `reference.json` | Oracle 2, from `reference.py`: one run per fluid × BHP × level, at a Newton tolerance of 1e-10, with the outcome at the simulator's default beside it. |
| `jutul_reference.json` | Oracle 2's fallback, from `jutul_reference.py`: the nine runs `flowexp_comp` does not complete at a Newton tolerance of 1e-10, and how closely the two simulators agree on the other runs. |

Every variant runs on two fluids. `deck` is the committed deck's. `pinned` is `pinned-ternary`,
which OPM's `ThreeComponentFluidSystem` hard-codes and which is the only ternary the worker
accepts. Their saturation pressures differ by 0.23 bar, so each is judged against its own.

| File here | What it does |
| --- | --- |
| `ptflash_states.cpp`, `ptflash.py` | OPM's PTFlash as a state oracle: a saturation pressure by bisection, or a flash per state, for any three-component table. |
| `saturation.py` | Writes or `--check`s Oracle 1. |
| `reference.py` | Derives each deck from `depletion/bhp/DEPLETION.DATA`, runs `flowexp_comp`, and writes or `--check`s Oracle 2 (about 2.5 minutes). `--keep DIR` leaves the decks and logs. |
| `jutul_reference.jl`, `jutul_reference.py` | Runs the whole ladder in JutulDarcy and writes or `--check`s the fallback (about a minute, after the first compilation). |
| `run_worker.mjs` | Runs the `pinned` ladder through the production `sim.worker.ts` and the shipped wasm bundle. |
| `judge.py` | Applies #218's bands and the refinement and sensitivity rules, compares the worker with the native engine bit for bit, and writes the evidence tables. |
| `check_judge.py` | Tampers with copies of the records and fails unless the judge changes exactly the verdicts it should. |

From the repository root. `scripts/validate-compositional.sh fixture` runs `saturation.py --check` and
`reference` runs `reference.py --check`; the JutulDarcy fallback is checked by hand, because no gate
needs Julia. All three oracle scripts need the pinned OPM build
(`tools/opm_compositional/build-flowexp-comp.sh`), and the fallback needs Julia 1.12 with
`tools/jutul` instantiated (`JULIA` overrides the command). The rest needs neither.

```bash
python3 tools/compositional_phase_appearance/saturation.py --check
python3 tools/compositional_phase_appearance/reference.py --check
python3 tools/compositional_phase_appearance/jutul_reference.py --check
bash scripts/build-wasm.sh
node tools/compositional_phase_appearance/run_worker.mjs
PHASE_APPEARANCE_OUT=$PWD/tools/compositional_phase_appearance/records/native.json \
  cargo test --manifest-path src/lib/ressim/Cargo.toml comp_phase_appearance_write_records -- --ignored
python3 tools/compositional_phase_appearance/judge.py \
  --markdown tools/compositional_phase_appearance/records/table.md
python3 tools/compositional_phase_appearance/check_judge.py
```

The fixtures were generated with g++ 13.3 (Ubuntu 24.04); the documented environment has g++ 15.2.
Another compiler can move the last printed digits, so `--check` allows for that: at most 1e-4 bar in
pressure and 1e-6 in saturation, composition and relative cumulatives, all at least 100 times below
the bands. Counts, exit codes and times must match exactly, with one exception: the accepted-step
count (`steps_accepted`) of a `flowexp_comp` run that aborts both in the fixture and in the rerun.
Where the step cuts before an abort land is the solver's rounding, so that count may differ and is
not fixture drift; the exit code and the number of reports written before the abort must still match.
For example, `pinned` at 100 bar, level `/8`, records 71 accepted steps and has given 73 on g++ 15.2,
with 59 reports both times. `--check` says which kind of match it found.
On g++ 13.3 all three match byte for byte. On g++ 15.2 `saturation.py` and `jutul_reference.py` do
too, and `reference.py` matches within the allowances.

In a git worktree, set `OPM_BUILD_DIR` to the pinned build: its default is relative to the checkout.

`records/` is not committed. The gated regressions are the `comp_depletion_appearance_*` tests in
`src/lib/ressim/src/compositional/phase_appearance_tests.rs`.
