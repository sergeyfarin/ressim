---
name: sweep-bug-class
description: Hunt for every remaining instance of one known bug class across the whole ResSim tree - search for the pattern rather than the copies a ticket named, count and classify every hit, and prove the real ones with a failing test. A check returns the findings only; a sweep also fixes, files issues, adds a guard and opens a pull request. Use when asked to sweep, hunt, audit or grep for a bug class or pattern, or to check whether a bug that was just fixed exists elsewhere.
---

# Sweep One Bug Class

A fix is only as good as its sweep. Two FIM defects in a row here had the same signature (a
primary sitting exactly on a clamp), and Rust tests in modules that no gate selected hid
failures more than once (#13). This task takes one class and
finds all of it.

## Outcome

The request decides how far this goes (`AGENTS.md` → Task modes):

- **Check** ("does this exist elsewhere?", "find", "audit", "list"): steps 1–4 and the report.
  No branch, no edits to the checkout, nothing written to GitHub. Any probe that needs code
  changed (a failing test, a broken behaviour) runs in a scratch worktree under
  `.claude/worktrees/`, is never committed, and the worktree is removed afterwards. End by
  asking whether to fix and file.
- **Sweep** (invoked by name, or asked to sweep, fix or clean up): all steps, run as a
  `work-issue` task — branch from the canonical `master`, fix small instances, file issues for
  the rest, and finish with an open pull request when files changed (fixes, tests, a guard).
  When every instance was filed and no guard is possible, no branch is needed: finish with the
  issue links.

An explicit limit wins over the invocation: `/sweep-bug-class check …` or "list every
instance" is a check.

An instance that could be a security vulnerability is never filed or described publicly; it goes
to the owner in the session under `SECURITY.md`.

## 1. Pick the class and learn its shape

The class comes from the prompt: a bug that was just fixed, a class from the list below, or a
pattern described in words. Read the fix that closed it. Write down, before searching:

- the code shape that causes it;
- the shape of a correct version;
- how it shows up in tests, fixtures, decks, scripts and docs, not only in source.

## 2. Search for the pattern, not the copies

- Search the whole tree: `src/lib/ressim/src/` (both solvers and the compositional engine),
  `crates/`, the TypeScript under `src/`, `scripts/`, `tools/`, decks under `opm/`. A class
  found in Rust may also live in the TypeScript mirror of the same formula.
- Use several spellings of the pattern. A helper that was copied was usually also renamed,
  reordered or inlined; a formula has a legacy and an AD twin.
- Search for the absence as well as the presence: a call site that should use the shared owner
  and does not.
- Keep the exact commands. They go in the report, so the sweep can be rerun.

## 3. Count and classify every hit

List every hit with `file:line` and give each one a verdict:

- **Instance** — the bug is there.
- **Safe** — with the reason: a guard, a different input domain, a test-only path.
- **Unsure** — say what you would need to know.

State the total. A sweep that reports "a few" has not counted.

## 4. Prove each instance

A named test that fails, or a reproduction with the input and the wrong result. An instance you
cannot make fail is "unsure", not "instance". In a check, write that test in a scratch worktree
and remove it afterwards:

```sh
git worktree add --detach .claude/worktrees/probe-<name> HEAD
```

Work only inside that worktree, with `git -C` or absolute paths, and commit nothing. When you
are done, and only if the `add` above succeeded, remove it:
`git worktree remove --force .claude/worktrees/probe-<name>`. If the `add` failed because the
path exists, pick another name; never remove a worktree you did not create.

## 5. Fix or file

The `work-issue` rule applies. A small, local instance that cannot move a number is fixed in this
pull request with its named test. A larger one, and **any instance whose fix changes a simulated
or analytical result, convergence behaviour, a tolerance or a benchmark record**, becomes an
issue with the evidence from step 4. In the engine that is most instances: the usual output of an
engine sweep is a proved list and issues, not a large diff.

When several copies of a helper are the cause, move them onto one owner. Then ask what the old
copies rejected by accident that the shared one accepts, and make that rejection explicit and
tested.

## 6. Make it stay fixed

When the pattern can be detected mechanically, add a guard that fails on a new copy, with an
allow-list that gives a reason per entry rather than a loose pattern. When it cannot be detected
mechanically, say so. Add the class and its guard to the list below in the same pull request.

## Classes this repo has shipped, and their guards

| Class | Guard today |
|---|---|
| Platform math in the engine (`f64::powf`, `exp`, `ln`, trig) instead of `crate::math` | `src/lib/ressim/clippy.toml` disallowed methods, run by `scripts/validate-native-binding.sh` |
| `cfg(target_arch)` or a target type (`JsValue`, `PyObject`) inside the engine | `scripts/validate-native-binding.sh` (builds the engine without its wasm bindings and compares native with browser results) |
| A primary whose derivative depends on which side of a clamp its roundoff lands | `src/lib/ressim/src/fim/jacobian_audit.rs` (finite-difference audit, test-only); the `does_not_fragment` tests |
| An admissibility or convergence check rejects a value within the rounding error of its own calculation | Focused regressions for dependent composition, its rounding across steps and zero directions (#159, #174, #170), the rate-well potential tie (#163/#175), and the SPE3 separator trial and checkpoints (#164). The bound depends on the calculation's scale and conditioning, so a literal threshold check would also flag valid comparisons. |
| A Rust test or module that no gate filter selects | `bash scripts/validate-solver-coverage.sh coverage`, the first step of `all` (#193), fails on any running engine test that no filter selects; each bucket also fails on a filter that runs nothing |
| A formula changed in one twin only (legacy against AD assembly, IMPES against FIM) | The `assembly_ad` bit-parity tests and the `*_on_both_solvers` tests |
| Scenario-key or analytical-method branching outside the catalog and the registry | `src/lib/catalog/scenarioAgnosticArchitecture.test.ts`, `src/lib/charts/chartAgnosticArchitecture.test.ts`, `src/lib/charts/analyticalMethodRegistry.test.ts` |
| A relative import across a workspace package, or a runtime import cycle | `src/lib/packageBoundaries.test.ts`, `pnpm run check:cycles`, `scripts/import-gates.test.ts` |
| A summary vector drawn with the wrong unit, or surface and reservoir volumes on one axis | `tools/opm_flow/opm_flow_tool/vectors.py` and the `tools/opm_flow/tests` pytest; `src/lib/catalog/opmReferenceWiring.test.ts` |
| A benchmark number typed into a document by hand | `bash scripts/benchmarks.sh render --check` for the generated page; nothing for other documents |
| A TypeScript analytical formula that drifted from its Rust twin | None. Known gap (`engine-physics-change` skill) |

## 7. Report

- The pattern and the exact search commands.
- The count: hits, instances, safe, unsure.
- A table of every hit with its verdict and outcome (fixed, issue number, left with reason).
- The guard added, or why none is possible.
