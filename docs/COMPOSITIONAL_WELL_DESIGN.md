# Compositional well design note

Written **before** the implementation, as C11 of the
[compositional fluid execution plan](COMPOSITIONAL_FLUID_EXECUTION_PLAN_2026-09-14.md) requires.
Owning issue: [#29](https://github.com/sergeyfarin/ressim/issues/29). Results and gate status:
[`COMPOSITIONAL_VALIDATION.md`](COMPOSITIONAL_VALIDATION.md).

## Provenance: what this was derived from, and what it was not

C11's reading list names OPM's `CompWellModel` and `wells/CompWellFlash.hpp`. **Neither is
available in this environment** — they live in `opm-simulators/flowexperimental/comp/`, which
Debian does not package, and `find /usr/include/opm -path '*comp*'` returns no well headers. This
is [plan correction 3](COMPOSITIONAL_FLUID_EXECUTION_PLAN_2026-09-14.md#plan-corrections--2026-09-16).

The plan offers two routes and requires saying which was taken. **This design is derived from
first principles plus the repository's own well geometry.** No OPM well header was read, and
nothing here paraphrases one. Specifically:

- The connection law is Peaceman's, in the form this repository already computes it
  (`well_control.rs::calculate_well_productivity_index`).
- The component source is the phase rate times the upstream phase's molar density and composition,
  which is the same construction C9's face flux uses, applied at a well connection instead of a
  face.
- The injection rule is stated and justified below rather than imported.

**Consequence for validation.** Agreement with OPM cannot be claimed for the well model, because
no OPM well model was consulted. The gates are internal invariants — component-source closure,
AD/FD derivative agreement, and inventory accounting — which is what the plan asks for in the
absence of the external oracle. See also
[`COMPOSITIONAL_VALIDATION.md`](COMPOSITIONAL_VALIDATION.md) §3b: the compositional *trajectory*
oracle is blocked, so nothing here is checkable against a reference simulator either.

## Geometry reuse

The well index is the **geometric** part of the repository's existing productivity index:

```text
WI = DARCY_METRIC_FACTOR * 2 pi k_avg h / (ln(r_eq / r_w) + skin)      [m3.cP/(day.bar)]
```

`well_control.rs` folds the *total mobility* into its `productivity_index` and writes
`rate = PI * dp`. The compositional model needs per-phase mobilities, so it factors that mobility
back out and keeps only the geometry. The two are the same number with the same Darcy constant;
splitting them is what lets one connection carry two phases with different mobilities.

Physical well identity, cell connection, radius, skin and datum depth are the existing ones. Fluid
splitting is not: that is the new semantics, and it is below.

## Unknowns and equations

A well has one or more completions sharing a **single BHP**, each with its own connected cell,
well index and head offset. Multiple completions landed in their own commit, as the plan requires.

**Crossflow is explicitly rejected, not clipped**, which is one of the two options the plan
permits and the one it insists must not be silent. A producer whose connection would take fluid
*from* the wellbore, or an injector whose connection would draw formation fluid *into* it, returns
a typed `Crossflow` error naming the completion, the cell and the potential.

The reason for rejecting rather than implementing is that crossflow is the one thing in this model
that genuinely needs a wellbore state. Without it a producer's stream is the sum of its
connections' and an injector's is prescribed, so there is nothing to mix; with it, the fluid
re-entering the formation is the wellbore mixture, which depends on every other connection — a
coupled wellbore equation that would have to be posed, solved and validated, and which nothing in
V1's scope needs.

A well **none** of whose completions flows the way it is meant to is a different case and is shut in
rather than rejected: a producer whose BHP is at or above every cell it is connected to, or an
injector whose BHP is at or below them (#295). There is no other connection for wellbore fluid to
have come from, so nothing is being silently invented. The distinction between those two cases is
the whole content of the policy.

**The pressures never choose a well's direction.** A rate control's direction is the sign of its
target. Any other well injects when it prescribes a stream and produces when it does not
(`CompositionalWell::injects`), so turning an injector into a producer on BHP control means clearing
its stream. Until #295 an injector below its cell pressure produced the cell's fluid, and a rate
producer that carried a stream injected it when its BHP limit was above the cell pressure.

| Control | Unknowns | Equations |
| --- | --- | --- |
| BHP | none; `bhp` is data | the `N` component sources enter the cell's balances |
| Molar rate | `bhp` | one rate equation: total component molar rate equals the target |
| Surface volumetric rate | `bhp` | one rate equation: surface volume from C5's flash equals the target |

Under BHP control the well adds no unknown: it is a pure source term on the cell block, and the
`N x 1` derivative with respect to `bhp` is still produced, because rate control needs it and a
derivative that only exists in one code path is a derivative that disagrees with itself.

### C14: the rate row is part of the Newton system

**Decision: the rate constraint is an equation with the BHP as its unknown, solved by local Schur
elimination** — the OPM `StandardWell` structure — rather than a bisection outside the Jacobian
loop. The reason is the C14 measurement itself: a single-cell, three-report-step case took 17 s in
release because a 41-step BHP bisection ran inside every Jacobian evaluation. Moving the same
bisection outside the loop would still leave the BHP frozen within a Newton iteration, so the
Jacobian would omit the well's strongest feedback and the constraint would be satisfied only by
an outer fixed point. The equation is both smaller and the formulation OPM uses.

For one rate-controlled well the system is

```text
[ J_cc  J_cw ] [ dx_c ]   [ -R_c ]
[ J_wc  J_ww ] [ dx_w ] = [ -R_w ]      J_ww is scalar and diagonal across wells
```

`J_cw = -dt * d(source_i)/d(bhp)` already existed on every `WellSource`; `J_wc` is
`d(achieved rate)/d(cell primaries)` and `J_ww = d(achieved rate)/d(bhp)`. The assembler
eliminates the BHP locally,

```text
(J_cc - J_cw J_ww^-1 J_wc) dx_c = -R_c + J_cw J_ww^-1 R_w
dx_w = J_ww^-1 (-R_w - J_wc dx_c)
```

so the linear solve and CPR still see the same cell-block shape they saw before. `J_cw` and `J_wc`
are both restricted to the well's completion cells, but their product couples **every pair** of
those cells: a multi-completion well fills the cross blocks between its completions, not only each
cell's diagonal block, and the Jacobian pattern carries each well's completion pairs because two
completions need not share a face. Until #162 the update reached the diagonal blocks only. The
residual stayed exact, but SPE3's two-completion wells converged linearly (contraction 0.2–0.4 per
iteration) and needed four accepted steps and five failed attempts per monthly report; with the
cross blocks the first report converges in one attempt and six iterations.
`comp_well_multi_completion_rate_schur_correction_equals_the_full_dense_solve` checks the reduced
correction against the bordered dense solve for two completions that share no face. The surface-rate
row's derivative is analytic for the single-stage separation every pinned fluid uses: it chains
the existing `flash_derivatives` at surface conditions through `d(beta)/d(z)` and
`d(rho)/d(z)`. A liquid-cascade train, whose derivative only affects Newton's rate, uses a
finite difference of the same public `surface_separation`.

Cost measured on this commit (release, one core, four runs): **three 0.25 d single-cell report
steps cost 1.23–1.47× the BHP-controlled case** (`comp_cost_rate_controlled_against_bhp_controlled`);
the same ORAT seven-step rate-controlled depletion fell from **3.5 s to 0.13 s** after the change.
The
remaining factor is one limit-capacity check per assembly, which control selection needs.

### Control switching and hysteresis

A rate target near what the BHP limit can deliver is switched to BHP control at the limit. The
margin is the black-oil engine's (`well_control.rs`): the limit must deliver the target by **5% of
the target** before the rate equation takes over again. Without the deadband a well sitting exactly
at capacity flips mode on every Newton iterate. This is stateless, so a retry and a fresh run make
the same decision from the same state. The switch is per assembly, and `WellResult.on_bhp_limit`
reports the active mode; a BHP-limited well contributes no rate row and no BHP unknown.

**The target wins inside the margin (#313, owner's decision 2026-12-29).** The margin keeps Newton from
flipping, but it also accepted a well on its limit delivering up to 5% more than was asked. So when a
solve converges with a well on its limit past its target, it continues from that state with the well
held to its target: the limit then binds only if it falls short, with no margin. If that converges, it
is the step's answer. If not, for instance because the target needs crossflow, the well stays on its
limit. Several such wells are held to their targets together first, and one by one if that fails, so a
well that cannot reach its target does not keep another off its own. Whenever one succeeds, the wells
still past their targets are tried again from the new state, because a neighbour coming off its limit
can bring a target within reach. Each success holds at least one more well, so there are at most as many
rounds as such wells, plus one. Wells can also compete: with one on its target, another may have no
solution on its own. They are tried in the order of their IDs (plain string order, so `P10` comes before
`P2`), so the ID decides which of them gets its target and the order they are listed in does not. That
priority is arbitrary but fixed, and renaming a well can change it. "Past its target" is judged
against the target, however small, and a continuation always takes at least one update, because a tiny
target is within the rate row's absolute tolerance of the limit. The extra iterations count in the
attempt's report, and each continuation keeps its own histories there (`NewtonReport::continuations`).
Black-oil has the same margin and no such rule
([#316](https://github.com/sergeyfarin/ressim/issues/316)).

The margin is 5% of the target with no floor, as in black-oil. Until #208 it was 5% of
`max(|target|, 1)`, so a target smaller than one m³/day or mol/day stayed on its limit while the
limit delivered many times the target: a −0.001 m³/day SPE5 liquid target produced −0.034
m³/day. Targets of one rate unit or more switch exactly as they did before. The rate row's
convergence scale is still `max(|target|, 1)`, so a small target is met to 1e-8 in its own unit.

**A rate target is nonzero.** Its sign is its direction (positive injects, negative produces), so
zero has none: the bracket read it as a producer and the limit check as an injector, and a zero
liquid target ran the well at full capacity on its limit. The configuration and every scheduled
control refuse an exactly zero molar or surface target (either sign of zero), with a reason that
says to use the `shut-in` control, and the well model refuses one it is handed directly
(`WellError::InvalidRateTarget`). Zero is not read as shut-in because the two differ for a
multiphase well: a zero surface-liquid target could still flow gas or water, and defining an open
well with one phase held at zero would be a new control. The regression is
`compositional/well_rate_target_tests.rs` on SPE5's producer cut to one cell: zero refused, a
small surface and a small molar target met and integrated over the step, a capacity-limited target
reported at the limit with its achieved rate, a shut-in and reopen, and a two-completion producer
(below). `src/lib/compositional/wellControl.test.ts` replays the same cell through the WASM
binding.

**Checkpoint compatibility.** A restore validates the checkpoint's whole embedded configuration,
schedule included, so a checkpoint written before #208 whose configuration holds a zero target does
not restore, even when a later event has already replaced that control. The error names the field.
Replace the zero target with `shut-in` in the checkpoint's `config` (base well or event) and
restore again. If that well is shut in at the checkpoint's clock, the restore reports no flowing
BHP for it, though the checkpoint carries the BHP its old control ran at; its production ledgers
keep what it already made. No catalog case or reference fixture
used a zero target.

**The active control is reported.** Each accepted step's `StepOutcome.well_controls` gives, per
well in configuration order, the control the solve ran under (`bhp`, `rate`, `bhp-limit` or
`shut-in`) and its BHP. `bhp-limit` means the solve selected the limit under the 5% switching
rule, so it includes a limit that delivers up to 5% more than a target the well could not be held to; the snapshot's surface
rates and cumulative volumes are then what the limit achieved. An event at the end of the
step does not rewrite the report, so a step that ends on a shut-in still says what it ran.

### The BHP update (#163, #175)

The BHP correction recovered from the rate row has two edges, and the Newton step
(`compositional/newton.rs`, module docs) treats them differently because crossing them means
different things.

- **The BHP limit is a change of control.** The step stops where the BHP reaches the limit and
  lands on it exactly. Until #175 the bound kept the BHP 1% short of the limit, as the cells'
  fraction-to-boundary does. A well that the linearization kept pushing outward then crept onto
  its limit, each step 1% of the remaining gap, until the gap rounded to zero and the whole step
  collapsed. A well already on its limit whose update still points past it is now **held there on
  BHP control and the direction is solved again**, so the cells step with the well as it will
  run; the next assembly decides the control afresh. An earlier version of the fix clamped the
  BHP at the limit and kept the cells' step. That step had been solved for a BHP below the limit,
  so the cells over-produced, and the well cycled between rate and BHP control without
  converging.
- **The completions' connection pressures are the edge of the well model.** A producer flows from
  every completion only below its lowest connection pressure `p_cell − head`, and an injector into
  every completion only above its highest. Past that edge a single completion carries no flow, so
  `d(rate)/d(bhp)` is exactly zero and the rate row cannot be eliminated (#163). A
  multi-completion well crossflows instead, which is rejected. Nothing was bounding the BHP there.
  The cells' direction is not wrong in this case, only the nonlinear BHP update overshot, so the
  cells keep their step and the stepped BHP alone is put 99% of the way from where it was to the
  edge. If it started past the edge too, it is put 99% of the way from the limit.
- **The first guess is bounded the same way.** A rate control's plain guess is halfway between its
  limit and the *mean* connection pressure, so for a multi-completion well it can lie past a
  deeper completion's edge. Started there, that completion cross-flows on the first assembly, and
  every retry fails the same way because a retry starts from the same guess. The guess is now put
  on the flowing side by the same clip; one that already flows is unchanged. "Flows" is a strictly
  positive drawdown at every completion, so a guess at exactly zero drawdown at one completion,
  which the solve could recover from, also moves. A review replay of such a case (PR #214) found
  the accepted cell pressure changed by 1.6e-9 bar and Newton took three iterations instead of
  four. The SPE5 bands and every compositional fixture
  and scorecard entry reproduce unchanged. This surfaced once
  #208 let small feasible targets reach the rate equation: a two-completion SPE5 producer (heads
  0 and 5 bar, limit 269 bar) guessed 270.52 bar against a 269.54 bar edge and failed all ten
  attempts (`comp_well_a_two_completion_small_target_starts_on_the_flowing_side`).

**Where a solve starts (#275).** The plain guess usually misses the target by far, and the first
Newton iterations then only correct the well. So before the first assembly each rate well's own
equation is solved at the starting cells: one unknown, a few Newton updates from the plain guess,
each clipped as above (`solved_bhp_guesses`). It reads the cell evaluations the first assembly uses,
so no cell is flashed again. A well on its limit has no equation to solve and keeps the plain guess,
as does one whose equation cannot be evaluated or met. The start depends on the wells and the cells
alone, so a restarted run starts from the same BHPs. Because it meets the rate row before the cells
have moved, a solve with an active rate row always takes at least one update; otherwise a step below
the tolerance would be booked but not taken.

Neither start converges everywhere, and they fail on different steps. When a solve fails from the
solved start, the timestep loop tries the same `dt` once more from the plain guess before cutting it,
if that is a different start. Each solve is its own attempt in `StepReport`, and `max_attempts` bounds
the timestep sizes, not the solves.

The start does not change the equations. Inside the 5% switching margin it used to decide between two
answers; since #313 the target wins there. Measurements:
[C10 / #275](COMPOSITIONAL_VALIDATION.md#c10--275--rate-wells-start-at-the-bhp-that-meets-their-target-2026-12-29).

The clip judges "flowing" by the potential the source term evaluates, `p_cell − (bhp + head)`, not
by `p_cell − head`: one ulp short of the edge the two can round differently, and a clipped BHP that
the source sees past the edge has a zero `d(rate)/d(bhp)` again. At exactly zero potential a well has
the flowing derivative (producers since #291, injectors since #295). The clip still requires a
strictly positive drawdown, because a well started on the edge has no margin against its cells' next
step. The potential decides on its own: a BHP that flows at the source is kept even
when it is not below the rounded `p_cell − head`. When the 99% point rounds onto the edge, the clip
bisects between the anchor and that point for the flowing BHP nearest it; the potential never
increases with the BHP, so the flowing BHPs form one interval and the bisection ends within a few
dozen passes. If even the interval's flowing end does not flow, no BHP in the interval does, and the
clip returns the limit for the assembly to report.

What the change leaves alone is defined by which bounds activate, not by how far the BHP moves.
The old well bound limited the step 99% of the way to three BHPs: the control limit and both ends
of the absolute search interval (1 and 2000 bar). An iteration on which none of them was active
and the stepped BHP flows at every completion is unchanged, bit for bit. One on which the old
bound was active at the control limit now takes a step `1 / 0.99` longer, landing on the limit,
or holds the well and re-solves. One on which it was active at a search end now takes the cells'
whole step and clamps only the BHP: a producer moving from 1999 to 2001 bar was scaled to 0.495
and is now not scaled. One whose BHP would have crossed a completion is now clipped. Any of these
puts the rest of the solve on a different Newton path. Both paths converge to the Newton
tolerance, but that bounds each one's scaled residual, not the difference between their
pressures, water cuts or other outputs; that difference needs its own evidence. A run is
bit-identical only if no iteration of it activated any of these bounds. The SPE5 shut-in replay
is not: its four #175 halvings are gone, and its water cut at the same stop moved from
0.8344920492842325 to 0.8344891317395606 (`docs/SPE5_VALIDATION.md`). That is the one deliberate
exception to #163's acceptance that cases which never overshoot stay bit-identical; SPE5 did not
overshoot a completion, but it did creep onto its limit.

A one-cell rate-producer sweep (`comp_newton_rate_producer_sweep`; 3 pressures × 3 compositions ×
4 limits × 3 well indices × 6 targets × 3 timesteps, default start) went from 1,659 to 1,927
converged solves of 1,944. The 163 singular rate rows and 122 collapsed step bounds are gone, and
the 17 solves that still fail all failed before. They cycle between rate and BHP control on
targets of up to half the cell's inventory per day, which only a shorter timestep resolves.
Stopping at a producer's shut-off (#291, under *Producer* below) leaves 4 of the 17. Those counts are
from the plain guess. With the solved start and the second start (#275) all 1,944 converge.

A two-completion producer that cannot meet a small target without crossflow now fails by
exhausting its Newton iterations instead of failing at the second assembly. With completions
`head` bar apart, a target smaller than the rate at a drawdown of `head` on the upper completion
has no solution with both completions drawing. The well model rejects crossflow, so the only
solution would be the upper completion shut in, which V1 does not model. The step now holds the
BHP below the lower connection pressure until the iteration budget runs out, where it used to fail
at once on crossflow or a singular row. Such a case fails either way. A scratch sweep of 270
two-cell solves found 174 feasible cases, of which 173 converge (140 before), and 96 infeasible
ones, of which 6 converge once the cell pressures drop and 90 exhaust the budget.

## Connection law and sign convention

```text
p_conn   = bhp + head_offset                                [bar]
dp       = p_cell - p_conn                                  [bar]
```

**Positive `source_i` means moles entering the cell.** A producer therefore has negative sources
and an injector positive ones, matching C8's residual `R_i = n_i(new) - n_i(prev) - dt source_i`.

### Producer

Draws the cell's own fluid, so the connection is upstream of the cell in the same sense C9's face
flux means it:

```text
q_P      = WI * (kr_P / mu_P)|cell * dp                     [m3/day], for each phase present
source_i = -sum_P q_P * c_P|cell * x_(P,i)|cell             [mol/day]
```

An absent phase contributes no term at all — not a zero mobility multiplied by an undefined
density. A producer with `dp < 0` is flowing backwards, which for one completion is not
production; the rate is held at zero rather than allowed to become injection of whatever the
wellbore is assumed to contain, because no wellbore composition has been specified.

**The rate has a corner at `dp = 0`, and Newton is made to see it (#291).** Below the corner the
rate and all its derivatives are zero, so a step that landed there saw no well, and the withdrawn
moles sent the pressure back up. Newton alternated between the two sides until its budget ran out.
Two things prevent that:

- At exactly `dp = 0` the rate is zero and the derivatives are the flowing side's.
- Once a step has taken a well's cell from below its connection pressure to above it, a later step
  in the same solve that would do so again is shortened to land the cell on it. This covers every
  producer whose BHP is fixed in that iteration: on BHP control, or on its BHP limit.

**Several completions reopen together.** A well that flows from one completion while shut off from
another is crossflow, which V1 rejects. So the step stops where the *last* completion the well is
shut off from reopens. A stop that would leave any other well in crossflow is passed over for the next
place at which a well has reopened, or the step is not shortened. The limit of the rule: when the
whole step takes only some of a well's cells across their connection pressures, in either direction,
the solve still fails with `Crossflow` and the timestep is cut
([#302](https://github.com/sergeyfarin/ressim/issues/302)).

The converged equations are unchanged. A cell that belongs below the BHP still ends there with the
well shut off. The first crossing is not stopped, because some oil cells near their bubble point
converge only through that jump. Evidence: `docs/COMPOSITIONAL_VALIDATION.md`, *C10 / #291*.

### Injector

The plan warns specifically that "merely using kr of an absent injected phase can incorrectly
eliminate injectivity" — if the injected stream is a vapour and the cell holds only liquid, the
vapour relative permeability at the cell's saturation is zero, and a naive rule would make the
well unable to inject at all.

**The rule adopted here: the prescribed stream, moving at the perforation cell's total
mobility.** Flash `z_inj` at `p_conn` for what goes in; flash the cell's own `z` at its own
pressure for the resistance it goes through.

```text
lambda_cell = sum_P (kr_P(S_P^cell) / mu_P^cell)            [1/cP]
q_total     = WI * lambda_cell * (-dp)                      [m3/day], positive into the cell
source_i    = q_total * c_mixture^inj * z_(inj,i)           [mol/day]
```

The plan's failure mode is avoided because the mobility is a **sum over the phases the cell
actually holds**, not the injected phase's relative permeability evaluated at the cell's
saturation. A vapour injector into a single-phase liquid cell still injects, at the liquid's
mobility, which is the physically right answer rather than a special case.

**At or below its cell pressure an injector is shut in (#295)**, as the black-oil engine's is. That
gives it the producer's corner, mirrored: filling a cell up to the BHP can overshoot it, and the next
linearization sees no well. The source at `dp = 0` has the flowing side's derivatives, and a step that
would take the cell back below its connection pressure lands on it instead. Unlike a producer's, an
injector's **first** such crossing is stopped too: in the survey that converges solves that otherwise
fail, and no solve of a single-completion injector was found that needs the jump. Only the first stop
of a solve is at the first injector to open. A later one is at the last, so that many injectors
opening at different points of a step do not use up the iteration budget. The rules for several
completions are the producer's. Evidence: `docs/COMPOSITIONAL_VALIDATION.md`, *C10 / #295*.

The injected **composition** is prescribed and is what enters the cell exactly — `sum_i source_i`
distributed in the proportions `z_inj`. No flash of the cell's fluid enters the injected stream's
composition. That, and not independence of the rate, is the property that makes injection
auditable: the mobility is one scalar multiplying every component, so it changes how much enters
and never what enters.

#### This rule replaced an earlier one, and C12 is why

The first implementation used the **injected stream's own** total mobility, on the reasoning that
its saturations sum to one and so no phase is evaluated at a saturation belonging to a different
fluid. That reasoning is sound as far as it goes, and the rule is a defensible modelling choice —
it says the near-wellbore region is already occupied by the injected fluid. It is also wrong in
exactly the regime it was meant to cover.

C12's comparison against `flowexp_comp` measured the cost. While the perforation cell is still
unswept, pure supercritical CO2 is about four times more mobile than the mixture it is displacing,
so injecting at the stream's own mobility over-injects by roughly that factor until the cell is
swept. On `1D_COMP` it showed as a 27% excess across the interval where the injector hands over
from rate control to BHP control, decaying to about 3% once cell 1 had become essentially pure
CO2. The cell-mobility rule is also what OPM's `StandardWell` does, so this is not ResSim choosing
between two defensible conventions — it is ResSim agreeing with the reference.

See `docs/COMPOSITIONAL_VALIDATION.md`'s C12 record for the measurement.

### Wellbore flash

The formulation above needs **no** wellbore flash. The injector's stream composition is prescribed
data, and the producer's is the sum of its connections', so there is no wellbore state variable
whose equilibrium has to be solved. The plan asks whether the selected formulation requires one
and, if so, that it be solved coherently rather than half-ported; the answer here is that it does
not, and the reason is the crossflow policy above.

Summing mole rates across completions is all the mixing a producing wellbore needs, and the
surface separation flashes that sum. What would require a wellbore equilibrium is a mixture
flowing back *into* the formation — which is precisely the case that is rejected.

## Controls

1. **BHP.** Data. The source follows directly.
2. **Total molar rate**, `mol/day`, signed: positive injects. The rate equation and the BHP
   unknown are part of the Newton system (above). If the limit binds, the well reverts to BHP
   control at the limit and reports the achieved rate rather than the target. A target that
   cannot be reached at any admissible BHP is therefore reported as the limit's achieved rate,
   not silently truncated. `well_source` remains a direct scalar-solve convenience for callers
   that ask one well for a self-consistent source; the timestep driver does not use it.
3. **Surface volumetric rate**, `m3/day` at the pinned surface conditions, through C5's
   `surface_separation`. **This is not a reservoir rate and not a black-oil RESV target**: the
   conversion is a single-stage equilibrium flash at 1 atm and 288.71 K, and the two differ by the
   formation volume factor of a fluid whose composition is changing.

Every control carries its units in the API and in its tests, because "rate" is three different
quantities here.

## Schedules (#50, shared with #17)

A case carries an absolute-time `schedule` of well events. The envelope is engine-neutral
(`src/lib/ressim/src/schedule.rs`): **a time, a well id, and a flattened change**. The
compositional half of the change is a control and/or an injected stream; a black-oil event will
carry its own control type in the same envelope (#17), so scenario code sees one schedule contract
rather than two.

```json
{
  "time_days": 1.0,
  "well": "INJ",
  "control": { "control": "bhp", "target_bar": 250.0 },
  "injection": { "injection": "hydrocarbon", "composition": [1.0, 0.0] }
}
```

- **Exact time.** The engine caps a requested step at the next event, accepts that step, and only
  then applies the change. A well's source over `[t_i, t_i+1)` is therefore governed by the last
  event at or before `t_i`; a switch cannot happen part-way through an accepted step. A caller that
  expects a report at a later time sees the smaller accepted `dt` and continues on the remainder —
  the worker session already steps on the remainder rather than counting engine calls as report
  steps.
- **Short boundary intervals are attempted.** An event at day 1.0000005 after a daily report step
  leaves a 5e-7 d interval, below the normal 1e-6 d minimum timestep. The schedule cap lowers the
  retry floor for that explicitly requested interval, so Newton runs; refusing it would end the
  run with `Budget` before any solve. The symmetric case is an event at day 0.9999995: the 5e-7 d
  report remainder *after* the event is not capped by anything, so an explicit "this state is on
  an event boundary" flag grants the same allowance for that one remainder. A caller's own tiny
  `dt` away from a boundary is still governed by the configured minimum.
- **Order is data, not a sort.** Events must be in nondecreasing time order and a well may not have
  two changes at any one instant — including when another well's event sits between them. An
  ambiguous schedule is refused rather than silently reordered, because two readings would
  otherwise give two answers.
- **The schema is the capability guard.** A scheduled case uses
  `ressim-compositional-case/2`, not the unscheduled `/1`. A build that predates schedules refuses
  `/2` as an unsupported schema instead of deserializing the payload, ignoring its events and
  running a different physical case. The checkpoint envelope stays `/1`, but its embedded `config`
  carries `/2`, so an older build rejects a scheduled checkpoint through that config. A case with
  a `separator_switch` (#96, `docs/SPE3_VALIDATION.md`) uses `/3` under the same guard, and one
  with `gas_recycle` (#97) uses `/4`.
- **A recycled stream is still a prescribed stream.** `gas_recycle` (#97) changes an injector's
  composition between accepted steps, never inside one, so the connection law above sees an
  ordinary `z_inj` for the whole step. An event that sets the injector's `injection` ends the
  recycle; a control-only event does not (`docs/SPE3_VALIDATION.md`, "Produced-gas recycle
  (#97)").
- **`t = 0` is the initial condition.** Events at zero are applied when the case is built, so the
  base control need not be repeated as a first no-op event.
- **Shut-in is a control.** `{"control":"shut-in"}` zeroes the source, keeps the completions, and
  keeps the well's row in the cumulative ledger so later events can reopen it. A shut-in well
  reports a flowing BHP of zero, and a well reopened by an event keeps zero until its first
  accepted step supplies a solved value; every well that has flowed under its current control
  reports the pressure its accepted solve ran at.
- **Restart carries the cursor.** A checkpoint stores `schedule_position` — the number of events
  applied — because two events at one time for different wells are not recoverable from the state
  alone, and `schedule_boundary_pending` — whether the next step is the remainder after an event.
  The latter is execution state: at day 1000 a consumed 5e-7 d remainder is smaller than any
  practical clock-roundoff tolerance, so inferring it would regenerate an allowance the original
  run had used. A checkpoint from before the flag existed is inferred with a roundoff-scale
  `event_at(checkpoint.time, last event)` test (`1e-11 * time`), not the old `1e-9 * time` band.
  Restore still requires the stored cursor to agree. Checkpoints written before schedules existed
  are replayed by time instead of refused.
- **One event can change both halves.** A WAG switch changes the control target and the injected
  stream together, so there is no instant at which the well is injecting the old fluid at the new
  target (or the new fluid at the old one).

The gate is `comp_schedule_wag_cycle_switches_exactly_in_time_and_conserves_mass`: five cells, a
pinned binary, immiscible water and one producer; the injector alternates water → gas → water → gas,
shuts in, and reopens on integer days. Each step stops exactly on its event without a retry, and
after every switch the inventory change equals the summed per-well cumulative row, water included.

Out of scope here: black-oil consumption of the envelope (#17 owns the wiring and E2), relative
permeability hysteresis (E4), and an OPM `SCHEDULE` deck parser. The gate is an internal
conservation/timing contract, not an OPM trajectory comparison.

## What the gates are

Internal, since no external well oracle exists:

- **Component-source closure.** What the well removes from the cell equals what appears in the
  well's own accounting, per component and exactly.
- **Derivatives.** The `N x N` cell block and the `N x 1` BHP column against finite differences.
- **Inventory.** Over several accepted steps, the grid's loss equals the well's cumulative
  production, which is C10's closure test extended to a real well rather than an imposed source.
- **Injection composition.** The composition entering the cell is the prescribed one, not the
  cell's.
- **Injectivity.** An injector delivering a vapour into a liquid-filled cell still injects — the
  specific failure the plan names.
- **Control switching.** A rate target that exceeds what the BHP limit allows reverts to the limit,
  and the reported rate is the achieved one. The 5% hysteresis band is tested in both directions,
  for targets above and below one rate unit and of either sign; a zero target is refused
  (`comp_well_rate_limit_margin_is_five_percent_of_any_target`,
  `compositional/well_rate_target_tests.rs`, #208).
- **Rate-row derivatives.** `d(rate)/d(cell primaries)` and `d(rate)/d(bhp)` against finite
  differences, for molar, surface-liquid/vapour and surface-total targets
  (`comp_well_rate_constraint_jacobian_matches_finite_differences`).
- **Cost.** An active rate control evaluates two well sources per assembly — one limit check and
  one rate evaluation — not a bisection; a BHP-controlled well evaluates one
  (`comp_well_rate_control_uses_two_source_evaluations_not_a_bisection`). The release timing is
  in `COMPOSITIONAL_VALIDATION.md`'s C14 record.

## Explicitly out of scope for this commit

Crossflow (rejected, per the policy above), wellbore friction, multisegment wells, separator
trains beyond C5's single stage, and any claim of OPM parity.
