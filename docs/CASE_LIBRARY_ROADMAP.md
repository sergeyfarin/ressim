# Case Library Roadmap — Where to Find Good Cases

Date: 2026-07-02; Tier 5 + enabler-gap sections added 2026-07-07; **Tier 7 gap audit + Tier 5/6/E-status reconciliation 2026-07-24**. Companion to the `add-scenario` skill (`.claude/skills/add-scenario/`). This is the sourcing map for growing the scenario/case library: which cases to add, where their reference data comes from, and what each needs from the engine.

## Execution ownership (reconciled 2026-10-05)

The tier tables are a sourcing/admission inventory. They include delivered cases and unadmitted
ideas; an idea is not an instruction to add physics. Current order is in ROADMAP.md. The
two-phase conservation repair (#63) and #58's probe contracts are done. Analytical admission is #19, field/well enablers #16,
schedule/physics admission #17, dataset/band work #18, and compositional expansion
#52 (its product integration, #29, is done). The comparison roadmap maps G1–G8 to their owning issues. Open a case-specific issue when
a proposal gains a consuming case, valid reference and measurable acceptance criteria.

## Selection criteria

A good ResSim case has, in priority order:

1. **An independent reference** — analytical solution, published benchmark results, or an OPM Flow run (see `.claude/skills/opm-reference-pipeline/`). No reference → teaching-only, label it honestly.
2. **Physics inside the engine's envelope** — 3D Cartesian grid, two-phase O/W (validated), three-phase O/W/G (validated — `docs/THREE_PHASE_VALIDATION.md`), black-oil PVT, Peaceman wells, gravity, Brooks-Corey capillary. **Outside this live black-oil case envelope:** radial grids/LGR, aquifer boundaries, scenario-declared schedule workflows (#17), thermal, polymer/chemical EOR, dual porosity and horizontal wells. A separate compositional engine is native-validated; its browser scenario `comp_co2_1d` has shipped (#29), and running SPE5 and SPE3 on it is #52.
3. **Browser-scale grid** — comfortably ≤ ~30k cells for interactive IMPES runs.
4. **One clear teaching point** per sensitivity dimension.

## Tier 1 — Analytical-backed, near-term (cheapest, highest correctness value)

None of these had shipped as of the 2026-07-24 audit; each now carries its Tier 7 ID. Execution is tracked in GitHub issues.

| Case | ID | Reference | Engine gap | Notes |
|---|---|---|---|---|
| Dry-gas depletion / p/z material balance | T7.2 | p/z material balance (Ramagost-Farshad correction) | none | **SHIPPED 2026-08-01** as `dep_gas_pz`; the gas-cap/Havlena-Odeh `m` half remains open |
| Aquifer-supported depletion | T7.3 | Fetkovich aquifer; Carter-Tracy; van Everdingen-Hurst | needs an aquifer boundary model (E9, new physics) | ROADMAP 5.4; OPM supports AQUFETP/AQUCT → OPM cross-check possible |
| Well test / pressure transient (drawdown, buildup, Horner) | T7.1 | radial diffusivity solution, Horner/MDH | none for a first version (fine Cartesian grid near well + Peaceman) | **SHIPPED 2026-07-24** as `dep_welltest` |
| Unfavorable-M waterflood / fingering sensitivity | T7.5 | BL with high M (stability limit discussion); Koval (1963) | none | Parameter sensitivity on `wf_bl1d` family |
| Directly-simulated quarter five-spot vs Craig correlation | T7.11 | Craig (1971) correlation vs own simulation | none | Shows where the correlation's assumptions break; pairs with the grid-orientation study |
| Dykstra-Parsons with vertical communication sweep | — | D-P (1950) + Zapata & Lake (1981) viscous crossflow | none | **SHIPPED 2026-08-01** as `sweep_crossflow`; see the delivery record |

### T7.2 delivery record (2026-08-01) — SHIPPED as `dep_gas_pz`

The spike below was executed. `src/lib/analytical/gasMaterialBalance.ts` (11 tests, including a
z = 1 round trip against an ideal-gas table) plus a new `'gas-material-balance'` analytical method —
union member, output contract, coarse-mode mapping, param adapter, `AnalyticalMethodDescriptor`, and
a `gas_material_balance` chart layout that opens on the `cumGas` axis, because on a time axis the
straight line is invisible. Replay `pnpm vitest run src/lib/catalog/scenarios/dep_gas_pz.test.ts`.

Grid 20 x 1 x 5 (2,000 m x 100 m x 20 m, 600,000 m3 pore volume, 80 % gas, 5 mD, centred producer,
FIM, ~10 s per variant). Volumetric GIIP 1.417e8 Sm3. Straight-line GIIP is fitted to the last third
of each history, which is the extrapolation an engineer performs:

| variant | reserves error | recovery | final p (bar) |
|---|---|---|---|
| variant | reserves error (full history) | reserves error (first 40 %) | recovery |
|---|---|---|---|
| c_f = 5e-6 /bar (base) | +0.7 % | +0.7 % | 0.928 |
| c_f = 5e-5 | +0.7 % | +0.9 % | 0.929 |
| c_f = 2e-4 | +0.6 % | +1.4 % | 0.934 |
| c_f = 5e-4 (geopressured) | +0.5 % | +2.4 % | 0.942 |
| tight interval, well in upper compartment | +38.6 % | +56.1 % | 0.278 |
| abandon at 200 bar instead of 30 | +8.9 % | +19.0 % | 0.501 |

Every row reads worse from an early window than from a complete one, which is the case's through-line.

**Superseded 2026-09-25 (#57).** The table above was measured on an engine that treated this dry
gas as ideal above the table's 20 bar bubble point, by a harness that billed each step at its last
substep's rate. The two errors partly offset. With the table's own gas rows and every substep
integrated (`dep_gas_pz.test.ts`), the compressibility ladder reads:

| variant | reserves error (full history) | reserves error (first 40 %) | recovery |
|---|---|---|---|
| c_f = 5e-6 /bar (base) | −0.003 % | −0.19 % | 0.917 |
| c_f = 5e-5 | +0.01 % | +0.01 % | 0.919 |
| c_f = 2e-4 | +0.06 % | +0.64 % | 0.925 |
| c_f = 5e-4 (geopressured) | +0.14 % | +1.85 % | 0.935 |

Cumulative gas is now 129.9 → 132.5e6 Sm³ over the ladder, against OPM Flow's 129.9 → 132.4e6
below. The early window still reads worse, and more so as c_f rises. The tight-interval and
abandonment rows were not re-measured.

**Defect found and fixed on the way.** `DerivedRunSeries.p_z` was computed with `z = 1` hard-coded
and labelled "P/z" on the diagnostics panel of every three-phase chart — an average-pressure curve
under a p/z label. It now inverts z from the run's own `B_g` table and returns null when the case
carries no gas PVT or no `reservoirTemperature`, and the curve moved to a dedicated `pz` panel with
the properly classified `p-over-z-` key family.

**OPM Flow cross-check added 2026-08-01, and it earned its keep immediately.** Two decks
(`dep_gas_pz` at c_f = 5e-6, `dep_gas_pz_geopressured` at 5e-4; flow 2026.04; GAS+WATER two-phase;
PVDG generated from the scenario's own `pvtTable`; Eclipse `ROCK`). Cumulative gas over the ladder:
OPM 129.9 -> 132.4e6 Sm3 (+1.9 %), a hand dry-gas material balance 131.2 -> 133.6e6 (+1.8 %), ResSim
131.6 -> 145.7e6 (+10.7 %). OPM and the hand balance agreed with each other; **ResSim's compaction
increment was about six times too large**, traced to the pore volume being referenced to the previous
timestep's pressure instead of a fixed one — so compaction never accumulated and each release was
charged at that step's `B_g` rather than at abandonment `B_g`.

**Engine fixed the same day** (`rock_reference_pressure_bar`, Eclipse `ROCK` item 1, set by
`set_initial_pressure`). ResSim now reports +1.5 % against OPM's +1.9 %. The scenario's numbers below
are post-fix, and the case's teaching point moved with them: the compaction bend is a *mid-life*
phenomenon. Extrapolated from the whole history the reserves error stays near 0.6 % on every rung;
extrapolated from the first 40 %, it grows 0.7 -> 2.4 % with compressibility. The plot misleads while
the number is still wanted and corrects itself once it is not.

This also needed the artifact x-axis map to grow a `cumulativeGasSm3` entry: a p/z chart's x-axis is
produced gas, and `mapReferenceTimesToXAxis` had been dropping every reference series on `cumGas`.

**Still open from T7.2: the gas-cap/blowdown half — and it is cheaper than this document implied.**
Checked 2026-08-01: it needs *no new analytical method*. `analyticalParamAdapters.ts` already calls
`calculateMaterialBalance` with `initialGasSaturation` (which is what sets `m`) and already publishes
`driveGasCap`, and the `mbe_ooip` / `drive_indices` panels that consume them are already in the
`depletion` and `decline` chart layouts. The gap is exactly what the Tier 7 audit said it was — *no
scenario exercises them* — so the work is a scenario file, its test, and the measurements.

Sketch for whoever picks it up: `dep_gas_cap`, three-phase oil with an initial gas cap, black-oil
PVT at the bubble point. Two dimensions worth having. **Gas-cap size** (m = 0 / small / large) moves
the simulation and the analytical together and should show the drive indices handing over from oil
expansion to gas-cap expansion as recovery rises. **Cap geometry** is the sharper one: a segregated
cap in the top layers via `setInitialGasSaturationPerLayer` against a uniform gas saturation of the
same total volume, with gravity on. Both have the same `m`, so the tank material balance cannot tell
them apart — but the simulation can, because a tank has no geometry. That is the same shape of point
`dep_gas_pz`'s connectivity dimension makes, one level up.

### T7.2 feasibility spike (2026-08-01) — the go/no-go that preceded the case above

The library is now eleven waterflood/sweep cases against four depletion, two gas and one benchmark,
so T7.2 is the highest-value non-waterflood addition left that needs no new engine physics. Spiked
against the wasm core on a scratch harness (not a committed scenario — **every number below is
provisional and must be re-measured on the shipped case before it is quoted anywhere**):

- **A dry-gas reservoir runs.** `threePhaseModeEnabled` with `initialSaturation` 0.2 (connate,
  at `s_wc`, immobile) and `initialGasSaturation` 0.8 leaves S_o = 0 exactly, and FIM depletes it
  from 400 bar to a 30 bar floor in ~0.2 s for 20 cells with an empty `getLastSolverWarning()` and a
  gas material-balance error of 6e-4 of the gas in place. Oil-phase disappearance is not a problem
  here because the oil was never there.
- **p/z needs no new PVT work.** B_g = (p_sc/T_sc)(zT/p), so p/z is proportional to 1/B_g and can be
  read straight off the scenario's own `pvtTable` — the analytical curve and the simulation then
  share one gas law by construction instead of agreeing by luck.
- **The chart axis already exists.** `cumGas` is a shipped `ChartXAxisMode`, so a p/z-versus-
  cumulative-production plot needs no axis work. What it does need is the full new-analytical-method
  path (union member, output contract, adapters, overlay builder, `AnalyticalMethodDescriptor`,
  chart layout) — the E10/`dep_welltest` pattern, and per the `add-scenario` skill its own commit.
- **Three deviation mechanisms measured, all in-envelope.** Straight-line GIIP from the stabilised
  tail against the volumetric GIIP: +3.8 % at c_f = 5e-6/bar, +4.7 % at 5e-5, +7.9 % at 2e-4 and
  +14.3 % at 5e-4 (the over-pressured/geopressured case — Ramagost & Farshad 1981, whose
  (p/z)(1 - c_e Δp) correction is the second analytical curve the case wants). A tight interval with
  the producer in one compartment gives +37.5 %. Producing against a 200 bar floor rather than 30
  gives +9.8 %.
- **One calibration trap, and it is not obvious.** Surface gas density (`rho_g`) must be the surface
  density of the same gas gravity the PVT table was generated with, or in-place bookkeeping and
  produced volumes disagree by roughly the density ratio — the spike lost ~9 % of GIIP to a 0.7
  against 0.796 kg/m3 mismatch before it was spotted. `gas_drive` carries the same warning in a
  comment; a p/z case makes it load-bearing, so the scenario needs a test that closes
  produced + remaining against volumetric GIIP.

Shape the case should take: `dep_gas_pz`, group `flow-regimes-decline`, dimensions for pore
compressibility (the classic over-pressured bend), depletion rate/stabilisation, and
compartmentalisation, with an OPM Flow deck as the cross-check. The honest framing is that material
balance is a volume statement that does not fail — what fails is the pressure you feed it and the
compressibility you leave out.

## Tier 2 — SPE Comparative Solution Projects (published simulator results as reference)

Source: SPE papers (OnePetro), decks in OPM's `opm-tests`/`opm-data` GitHub repos (ready-to-run, METRIC/FIELD variants).

| Case | Fit | Why / why not |
|---|---|---|
| SPE1 (Odeh 1981, black-oil gas injection, 300 cells) | **shipped** | `spe1_gas_injection`, with tabular SCAL, surface-rate control and quantitative acceptance criteria (`docs/BLACK_OIL_VALIDATION.md` §1) |
| SPE2 (Weinstein 1986, coning) | poor | Radial grid — not supported |
| SPE3 (Kenyon 1987, gas cycling) | in progress | Runs on the compositional engine; authored as `comp_spe3_gas_cycling` and withheld until its reference lands (#52, `docs/SPE3_VALIDATION.md`) |
| SPE9 (Killough 1995, 9000 cells, heterogeneous black-oil, 25 wells) | medium | Grid size OK; needs well schedules (dev gap); good stress test |
| SPE10 Model 1 (Christie & Blunt 2001, 2D 2000 cells, gas-oil) | good | Small, two-phase, published fine-grid reference; upscaling teaching content |
| SPE10 Model 2 (1.1M cells) | poor as-is | Use published single-layer subsets (e.g. layer 36/59) as heterogeneity stress cases instead |

## Tier 3 — Public field datasets (real-data flavor)

| Dataset | Source | Fit |
|---|---|---|
| Egg Model (TU Delft) | Jansen et al. 2014, data DOI 10.4121/uuid:916c86cd-3558-4672-829a-105c62985ab2 | **Best field-like candidate**: ~18.5k active cells, 8 inj / 4 prod waterflood, widely benchmarked |
| Volve (Equinor) | data.equinor.com (open license) | Full field incl. Eclipse model; too big to run whole — use for decline/MB diagnostics against real production data |
| Norne (Equinor/NTNU) | opm-data GitHub, IO Center NTNU | Real full-field black-oil benchmark; deck runs in OPM → offline reference only |
| UNISIM-I/II (UNICAMP) | unisim.cepetro.unicamp.br | Synthetic-from-real (Namorado); benchmark community standard |
| Brugge (TNO) | SPE benchmark | Waterflood optimization benchmark, 20 wells, ~44k cells (coarsenable) |

Approach for field-scale data: don't run the full model in the browser. Either (a) extract a sector/coarsened model that IMPES handles, with the OPM full-model run as reference, or (b) use production data only, compared against ResSim's decline/material-balance analytical diagnostics (Arps/Fetkovich/Havlena-Odeh) — that is itself a strong screening-tool demo.

## Tier 4 — Textbook & paper sensitivities (teaching depth)

- Dake, *Fundamentals of Reservoir Engineering* — worked examples for material balance, Welge, decline; parameters are fully specified and reproducible.
- Willhite, *Waterflooding* (SPE Textbook) — pattern flood examples, injectivity, D-P worked cases.
- Craig, *The Reservoir Engineering Aspects of Waterflooding* (SPE Monograph 3) — five-spot experimental sweep data behind `sweep_areal`.
- Lake, *Enhanced Oil Recovery* — fractional-flow theory extensions (polymer/Koval are future physics).
- Ahmed, *Reservoir Engineering Handbook* — decline/MB example problems.
- Original papers already cited in-code (Buckley-Leverett 1942, Welge 1952, Dykstra-Parsons 1950, Stiles 1949, Dietz 1965, Fetkovich 1980, Arps 1945, Havlena-Odeh 1963, Odeh 1981, Peaceman 1978) — each contains tables/curves that can become `publishedReferenceSeries` overlays.

## Tier 5 — Decision-insight cases (2026-07-07 review)

Tiers 1–4 are correctness/teaching cases: "does the simulator match the reference?" This tier answers a different question the current library never poses: **"which parameters actually matter for the decision, and can the data even tell you?"** These reuse the existing sensitivity-variant machinery (a variant patching two params at once is already supported) but frame variants as competing interpretations rather than one-at-a-time perturbations. Ordered by (value ÷ effort).

**Status (2026-07-24 audit):** 5.1, 5.2 and 5.3 have **shipped**; 5.4–5.6 remain open. See the status line under each heading.

### 5.1 "Matched history, different reserves" — N·c_t ambiguity (no engine gap, cheapest)

**WITHDRAWN FROM THE ACTIVE CATALOG (2026-07-30).** The equal-N·c_t tank construction was
scientifically useful, but the available time-series presentation did not demonstrate the decision
insight. Rate, pressure, and cumulative-production curves were designed to remain matched on both
sides of an arbitrary history divider; a log-rate view merely magnified small simulator differences
that were not covered by the scenario's analytical-only curve-equality test. The recovery-factor
test also used `1 - S_wc - S_or` as its OOIP saturation term while the product uses
`1 - initialSaturation`, so its locked percentages did not match the UI definition.

**Re-admission prerequisites:** first provide a scenario-owned reserves/identifiability result view,
not another ordinary time-series panel. It must show each interpretation's OOIP, total
compressibility, N·c_t, cumulative oil, recovery factor, and remaining/abandonment reserves together;
make the matched observation window and the reserves consequence explicit without implying a
divergent rate forecast; and quantify the maximum simulated pressure/rate/cumulative mismatch on
linear and logarithmic presentations. Only then rebuild the case with one canonical OOIP definition,
tests against the actual simulator histories, and text whose numerical claims are generated from the
same result model shown in the UI.

Candidate basis: undersaturated depletion under BHP control, where pressure decline goes as ΔP ≈
Np/(N·c_t·B), so (OOIP, total compressibility) pairs with equal product can produce near-identical
pressure and rate history while recovery factor Np/N differs by construction. Teaching point:
pressure/rate data alone cannot separate OOIP from compressibility when total compressibility is not
independently constrained (Dake ch. 3; Havlena-Odeh 1963).

### 5.2 "The tornado plot lies" — interaction amplification (no engine gap)

**MEASURED, THEN WITHDRAWN FROM THE ACTIVE CATALOG (2026-07-28).** The kv/kh × density-contrast
pair was implemented as base / kv only / Δρ only / both, but the product presented ordinary
time-series curves rather than the interaction/tornado view promised by the case. Preserve the
finding as provenance; do not re-add it until an interaction-specific workflow exists. The
**capillary entry pressure × layer contrast** pair was never built and remains Tier 7.16.

One-at-a-time sensitivities (what a tornado chart encodes) miss interactions. Variant set: base / +A alone / +B alone / +A+B, where each single change moves RF little and the pair moves it a lot. Two candidate physics pairs, both in-envelope:
- **kv/kh × density contrast** in a 2D vertical-section waterflood: raising kv/kh with weak gravity ≈ no RF change; raising density contrast alone modest; both together → Dietz gravity tongue, early breakthrough, large RF loss. References: Dietz (1953); Shook, Li & Lake (1992) scaling groups; Zhou, Fayers & Muggeridge (1997) gravity-viscous regime map.
- **capillary entry pressure × layer contrast**: capillary crossflow is invisible in a homogeneous model and decisive in a layered one (Willhite §5).

### 5.3 "Two fluid models, one calibration point" — PVT representation risk (no engine gap)

**DONE (live case)** — shipped as `src/lib/catalog/scenarios/dep_pvt.ts` with two dimensions, one per side of the calibration point: `pvt_model` (undersaturated c_o, above P_b) and `saturated_pvt` (Petrosky–Farshad / Standing / Al-Marhoun Rs(p), below P_b; #26). Every rung has an OPM Flow twin (`opm/reference-decks/small-direct/dep-pvt-*`).

Correlation-based vs tabular black-oil PVT, both honoring the same initial bubble point and solution GOR, diverge in Rs(p)/Bo(p) away from the calibration point → different producing GOR and RF in blowdown. This is the in-envelope analog of the compositional-lumping question ("does a 5–7 component match reproduce the full-EOS forecast?") — same epistemic point, no compositional engine needed. Black-oil machinery (correlation + tabular modes) already exists. Reference: OPM Flow run with each PVT table.

### 5.4 "A perfect match is not a proof" — Tavassoli, Carter & King (SPE 86883, 2004) (needs per-cell perm, E1)

The canonical published demonstration that an excellent history match can have wrong parameters and a bad forecast. Their model is deliberately tiny: 2D vertical-section waterflood, alternating high/low-perm layers offset by a fault at mid-length; 3 unknowns (fault throw, k_high, k_low); thousands of parameter triplets match the truth-case water-cut history near-perfectly yet spread widely in forecast. Fits ResSim exactly (two-phase O/W, small grid, fault is pure layer juxtaposition — no fault transmissibility model needed) **except** the offset layer geometry requires per-cell permeability input (gap E1). Implementation: offline sweep (node wasm runner or OPM) selects 3–4 matched-but-divergent triplets; the "truth" history becomes a published-reference-series overlay; variants are the competing matches. Flagship case for the library — this is the one to advertise.

### 5.5 Immiscible WAG cycle study (needs schedule driver E2; hysteresis E4 caveat)

Three-phase 2D vertical section or small 3D pattern, single injector alternating water and gas. Variants: continuous water / continuous gas / WAG 1:1 at 3-, 6-, 12-month cycles / WAG ratio 2:1. Metrics: RF, producing GOR, and the 3D view showing gas override vs water underride — WAG's mechanism (compensating both) is unusually visual. Wasm API already supports mid-run `setWellSchedule` + `setInjectedFluid`; what's missing is a declarative time-schedule in scenario params driven by the worker (E2). **Honesty constraint:** relperm hysteresis (Larsen & Skauge 1998) is the physics that makes real WAG work; without it (E4) ResSim will understate/distort the WAG benefit — label teaching-grade, and pre-run OPM Flow with Killough/Carlson hysteresis on/off so the gap itself becomes content ("what missing physics does to EOR screening"). References: Christensen, Stenby & Skauge (2001) WAG review; Skauge & Larsen hysteresis papers.

### 5.6 PUNQ-S3 — the history-match-uncertainty benchmark

19×28×5, ~1761 active cells — the community-standard benchmark for forecast uncertainty after history matching (Floris et al. 2001), thematically the field-scale big brother of 5.4. As a *live* case it is blocked on analytical aquifer support (Tier 1) and inactive-cell/null-block support (E6) — but it does not need to be live: see Tier 6.1 for the pre-run version, which is unblocked today.

### Compositional lumping study — moved to Tier 6

The original framing (5–7 pseudo-component EOS matched to a full compositional model, compare RF) needs compositional simulation ResSim doesn't have. As a pre-run exhibit it is viable — see Tier 6.2. The in-envelope analog 5.3 carries the same lesson with a live run.

## Tier 6 — Pre-run exhibits (OPM-only or published-data-only, no live sim) (2026-07-07)

**Product concept.** A scenario class that ships entirely precomputed: variants map to bundled artifact keys, charts replay artifact curves, the parameter panel is read-only (documents the deck), and the 3D view is off (or later fed by optional precomputed field snapshots). No live tweaking — and that's acceptable for cases whose teaching point is comparison between pre-defined runs. This removes the engine envelope as a constraint: anything OPM Flow can run offline — or anything with published result datasets — becomes eligible. The `opm-flow-precomputed` artifact plumbing (`src/lib/catalog/opmFlowArtifacts.ts`, `opmFlowReferenceArtifactKeys`, sourceType badges) already exists; the missing piece is a `runPolicy: 'prerun-artifacts'` that skips the worker (gap E7). Prerequisite for all OPM-generated entries: the summary parser (done; see the status below).

**Status (updated 2026-07-28): E7 plumbing remains available and the OPM summary parser is done.**
`capabilities.runMode: 'prerun-artifacts'` remains validated, but its plumbing-only
`wf_bl1d_opm` demonstrator was removed from the picker: the same artifact is already a reference
source on `wf_bl1d`, and a reference source alone is not a distinct engineering scenario. The next
consumer should be a genuine multi-run or external exhibit. Tier 6 remains unblocked on plumbing
and waits on data curation, except for the ensemble/fan rendering needed by 6.1 and 6.6 (E8).

Label these honestly in the UI (existing sourceType badge machinery): "precomputed with OPM Flow yyyy.mm, deck hash …" — provenance and dataset license recorded per case.

| # | Case | Reference data | What it shows | Feasibility |
|---|---|---|---|---|
| 6.1 | **PUNQ-S3 forecast-uncertainty ensemble** | Free Eclipse deck + history data (Imperial College); truth + N history-matched realizations pre-run in OPM (corner-point, AQUCT aquifers supported) | The canonical "many models match, forecasts fan out" benchmark (Floris et al. 2001); pairs with live case 5.4 | Unblocked now; needs E7 + parser; E5 divider makes it land |
| 6.2 | **Compositional lumping study** (original motivating idea) | Full-EOS fluid (e.g. SPE3/SPE5 fluid) vs 5/6/7-component lumped EOS, all pre-run with OPM `flowexp_comp` (experimental — run a pilot deck first); `opm-tests` has a `compositional` suite as starting point | Same surface match at calibration conditions, divergent RF/GOR under gas injection/cycling — representation risk in fluid modeling | Medium; hinges on `flowexp_comp` pilot verdict; fallback: compositional truth vs black-oil-matched proxy, both pre-run |
| 6.3 | **SPE5 miscible WAG** (Killough & Kossack 1987) | `opm-tests/spe5` incl. hysteresis variants (`spe5_ehystr2_0/1`); published comparative results from the paper as overlays | The WAG comparative solution project itself: WAG ratio / cycle-length sensitivities on a published benchmark | Ready decks; needs E7 + parser |
| 6.4 | **WAG hysteresis on/off** | `opm-tests/waghystr` + `spe5_ehystr*`; Larsen & Skauge (1998) | "What missing physics does to EOR screening" — promoted from a 5.5 caveat to its own exhibit; later becomes the reference band for live 5.5 | Ready decks; needs E7 + parser |
| 6.5 | **SPE11 inter-simulator spread** (CO2 storage, 11th CSP) | Published results of all 18 participating groups + analysis scripts (public GitHub, spe.org/csp/spe11); optional own OPM `co2store` run | Even simulators disagree: forecast uncertainty from numerics/gridding, not just parameters; strong CCS audience draw | **No simulation needed at all** — published-data-only; needs E7 |
| 6.6 | **Egg model geological ensemble** | 101 free channelized-perm realizations (Jansen et al. 2014, 4TU repository, Eclipse format); pre-run 10–20 in OPM | Geological uncertainty fan under waterflood; later pairs with a live coarse ResSim run once E1 lands | Unblocked now; needs E7 + parser |
| 6.7 | **Polymer flood screening** | `opm-tests/polymer*` decks; polymer fractional-flow analytical (Pope 1980) computable in the TS analytical layer | First EOR-chemistry content; analytical overlay keeps it referenced | Ready decks; needs E7 + parser |
| 6.8 | **Real-field diagnostics (Norne / Drogon)** | `opm-tests/norne`, `drogon` (open Equinor models); pre-run summary vectors | ResSim's decline/MB analytical toolbox applied to realistic full-field output — screening-tool demo | Ready decks; needs E7 + parser |

Suggested order: 6.5 first (zero simulation work, highest wow), then 6.1, then the WAG pair 6.3/6.4, then 6.2 pilot, then 6.6–6.8.

## Tier 7 — Gap audit of the shipped library (2026-07-24)

Tiers 1–6 were written as *sourcing* lists. This tier is the complement: an audit of what the **14 shipped scenarios** and the **four shipped analytical modules** (`fractionalFlow`, `materialBalance`, `depletionAnalytical`, `sweepEfficiency`) do *not* cover. Items carry stable IDs `T7.n`, so issues can cite them rather than restate them. The counts are those of the audit date.

Two structural findings frame the whole tier:

- **Closed 2026-07-24:** capillarity is now exercised by `wf_capillary`; the remaining capillary opportunity is the gravity-capillary transition-zone profile in T7.4.
- **Every uncertainty case in the library renders as discrete labelled curves.** There is no ensemble/fan primitive, so no case can pose "P10/P50/P90" or "N realizations match, forecasts diverge". This blocks all of §7.D, not physics.

### 7.A — Analytical methods missing from `src/lib/analytical/`

| ID | Case | Reference | Engine gap | Effort |
|---|---|---|---|---|
| T7.1 | **Well test — drawdown / buildup / Horner** — **SHIPPED 2026-07-24** (`dep_welltest`) | Line-source (Ei) solution; Horner (1951); Earlougher (1977); Bourdet derivative | needed one additive reporting field (`Well::flowing_bhp`); see the delivery record | done |
| T7.2 | **Dry-gas p/z material balance + gas-cap blowdown** | p/z straight line; water-drive p/z curvature (Agarwal et al. 1965); Havlena-Odeh with `m` | none — `materialBalance.ts` already carries `m` and `driveIndex_gasCap` but has no p/z path and **no scenario exercises them** | extends existing module, small |
| T7.3 | **Aquifer influx — Fetkovich / Carter-Tracy / van Everdingen-Hurst** | Fetkovich (1980); Carter-Tracy (1960); van Everdingen & Hurst (1949) | **new engine boundary model** | large |
| T7.4 | **Capillary/gravity equilibrium — Leverett J-function transition zone** | Leverett (1941); hydrostatic Pc–Sw equilibrium | none (capillary module shipped, unused) | small |
| T7.5 | **Koval correction to Buckley-Leverett** | Koval (1963) | none | small; gives the high-M `wf_bl1d` rungs an honest reference instead of a BL curve everyone knows is wrong there |

T7.1 is the largest missing pillar of classical reservoir engineering in the product, and it doubles as a numerics case (how much near-well refinement before the Horner slope recovers the input `k`?). T7.3 unblocks T7.2's water-drive variant, T7.17, and live PUNQ-S3 (5.6).

### 7.B — Published benchmarks not yet covered

| ID | Case | Blocker |
|---|---|---|
| T7.6 | **SPE10 Model 1** (Christie & Blunt 2001) — 2D gas-oil, 2000 cells, published fine-grid reference; upscaling-error content | E1 single-run path |
| T7.7 | **SPE10 Model 2 single layers (36 / 59)** as heterogeneity stress cases | E1 single-run path |
| T7.8 | **SPE9** (Killough 1995) | E2 well schedule |
| T7.9 | **Tavassoli, Carter & King (SPE 86883)** — Tier 5.4, the flagship "perfect match, wrong forecast" case | E1 single-run path only; **nothing started** |
| T7.10 | **Tier 6 pre-run exhibits** — 6.5 SPE11 (zero simulation), 6.1 PUNQ-S3, 6.3/6.4 SPE5 WAG ± hysteresis, 6.6 Egg | none for 6.5/6.3/6.4; E8 for the ensemble cases (6.1, 6.6) |

6.5 remains the cheapest high-impact exhibit in the repo: published data only, no simulation, and E7 now exists.

### 7.C — Sensitivities with no engine gap (cheapest new content)

| ID | Case | Teaching point |
|---|---|---|
| T7.11 | **Grid-orientation effect** — five-spot on a parallel vs. diagonal grid at high M | The *grid* is a forecast variable. Todd, O'Dell & Hirasaki (1972); Yanosik & McCracken (1979). **Attempted 2026-07-24 and NOT shipped — see "T7.11 negative result" below. Needs multi-well pattern support, not just existing params.** |
| T7.12 | **Numerical vs. physical dispersion ladder** — **SHIPPED 2026-08-01** (`wf_numerics`) | Front smearing from Δx is indistinguishable from a physically wrong `n_o` *at breakthrough*, and separable after it; measured both ways |
| T7.13 | **Timestep × solver (IMPES vs FIM on one case)** — **SHIPPED 2026-08-01** as two dimensions of `wf_numerics`, with OPM Flow deciding which path the disagreement belongs to | The black-oil liberated-gas disagreement in `docs/BLACK_OIL_VALIDATION.md` §2 remains a separate, unshipped item |
| T7.14 | **Joint relperm-endpoint uncertainty** | `S_or` and Corey exponents exist as *separate* `wf_bl1d` dimensions, never as a joint RF fan with "would SCAL data resolve this?" framing |
| T7.15 | **Well count / pattern density** | The library currently poses no development-*decision* question at all |

### 7.D — Combined-uncertainty cases (interaction exhibit withdrawn; T7.18 remains active)

| ID | Case | Depends on |
|---|---|---|
| T7.16 | **Capillary entry pressure × layer contrast** — **SHIPPED 2026-08-01** as `sweep_crossflow`'s `capillary_crossflow` dimension. Measured as sealed-vs-open rather than homogeneous-vs-layered: capillarity is inert without vertical permeability and super-additive with it | done |
| T7.17 | **Aquifer strength × OOIP** — a future two-parameter successor to the withdrawn `dep_nct`: near-perfect history equifinality, factor-2 reserves spread | T7.3 |
| T7.18 | **Relperm endpoints × heterogeneity (V_DP)** — sweep loss attributable to rock curves vs. geology is not separable from production data | none |
| T7.19 | **Ensemble / fan-chart affordance** — N-realization P10/P50/P90 band plus "history shaded, forecast diverging" | E8 (below). **Prerequisite for all of 7.D and for Tier 6.1/6.6** |

### Delivery record (2026-08-01) — numerics and crossflow

**T7.12 + T7.13 — SHIPPED as one case: `wf_numerics`, "Numerical Dispersion & Convergence."**
The framing T7.12 asked for, with T7.13's solver comparison folded in as a dimension rather than a
dev-only defect note. A 500 m x 20 m x 10 m 1D slab (20,000 m3 pore volume, rate-controlled injector
at 100 m3/day, no capillarity, no gravity) at six resolutions. Replay
`pnpm vitest run src/lib/catalog/scenarios/wf_numerics.test.ts`. BL reference: breakthrough
0.5856 PVI, recovery 0.7151 at 1 PVI.

| Δx (m) | 50 | 20 | 10 | 5 | 2.5 | 1.25 |
|---|---|---|---|---|---|---|
| breakthrough (PVI) | 0.455 | 0.525 | 0.555 | 0.570 | 0.580 | 0.585 |
| error vs BL | 0.131 | 0.061 | 0.031 | 0.016 | 0.006 | 0.001 |
| RF at 1 PVI | 0.686 | 0.699 | 0.707 | 0.711 | 0.712 | 0.713 |

The error halves with each halving of Δx — first-order convergence, and the property that identifies
the gap as numerical rather than a missing physical term. Three further dimensions, all tested:

- **Time truncation.** Report step 0.25 → 10 days costs under 0.02 of recovery because the
  saturation limiter re-subdivides internally. Relaxing `max_sat_change_per_step` to 0.5 gives
  RF 0.733 (above BL), and 1.0 gives 0.936 of oil in place when only 0.889 is mobile. The latter now
  raises a material-balance warning; the measurement and safeguard are preserved in Git history.
- **Dispersion or rock.** Δx = 50 m with n_o = 2 breaks through at 0.455 PVI, Δx = 2.5 m with
  n_o = 3.5 at 0.465 — 2 % apart — while RF at 1 PVI is 0.686 vs 0.586. Breakthrough timing cannot
  separate a coarse grid from a steeper rock curve; post-breakthrough recovery can.
- **Solver, settled by OPM.** ResSim IMPES 0.555 / 0.707, ResSim FIM 0.535 / 0.707. New OPM Flow
  decks (`wf_numerics`, `wf_numerics_fine`, flow 2026.04, RESV-controlled injector) give 0.535 /
  0.7066 at 10 m cells and 0.560 / 0.7127 at 2.5 m. OPM is fully implicit and lands on ResSim's FIM
  answer, so the 0.02 PVI IMPES/FIM gap is the formulation, independently reproduced. Since #219
  FIM honours the scenario's stability limits and gives 0.540 / 0.705: one 1-day report after OPM,
  and 0.015 PVI before IMPES.

**Tier 1 "Dykstra-Parsons with vertical communication" — SHIPPED as `sweep_crossflow`.** 48 x 1 x 5
section (480 m x 10 m x 20 m, 19,200 m3 pore volume, layer k_h [200, 150, 100, 60, 40], k_rw_max
0.25 so a 1 cp oil gives M = 0.5, pressure-controlled 500/100 bar, gravity off). Replay
`pnpm vitest run src/lib/catalog/scenarios/sweep_crossflow.test.ts`.

| k_v/k_h | 10⁻⁶ | 0.001 | 0.01 | 0.1 | 1 |
|---|---|---|---|---|---|
| breakthrough (PVI) | 0.427 | 0.457 | 0.518 | 0.576 | 0.599 |
| RF at 1 PVI | 0.735 | 0.755 | 0.779 | 0.783 | 0.781 |

Neither Dykstra-Parsons nor Stiles takes k_v as an input, so the analytical overlay is provably
constant across the whole ladder (pinned by a test that computes both curves and asserts equality)
while breakthrough moves 40 %. Two further dimensions:

- **Sign reversal with mobility.** Opening the layers is worth +0.046 of RF at M = 0.5, +0.000 at
  M = 2 and −0.021 at M = 10 (sealed → isotropic pairs, oil viscosity 1 / 4 / 20 cp, report step
  scaled with viscosity so every curve carries the same PVI per step). The crossover is between
  M = 2 and M = 10, not at M = 1 — consistent with the shock-front rather than end-point mobility
  ratio being the governing group (Zapata & Lake 1981).
- **T7.16 capillary crossflow, delivered here.** 2x2 with an empty corner: with layers sealed, a
  6 bar Brooks-Corey entry pressure changes RF by nothing measurable (0.735 both ways); with them
  isotropic it adds 0.013 on top of viscous crossflow (0.781 → 0.794). Separately +0.000 and +0.046,
  together +0.059 — super-additive, the opposite interaction sign to `sweep_vertical`'s
  `endpoints_vs_geology`, which masks.

### Delivery record (2026-08-01) — vertical displacement

**T7.21 (new) — SHIPPED: `wf_gravity_stability`, gravity-stable vs unstable vertical displacement.**
A 1D 60-cell, 60 m column (20 m x 20 m section, 2 D, 4,800 m3 pore volume), one perforation at each
end, rate-controlled injector. Replay
`pnpm vitest run src/lib/catalog/scenarios/wf_gravity_stability.test.ts`. BL reference: breakthrough
0.586 PVI, RF 0.715 at 1 PVI.

| variant | breakthrough (PVI) | RF at 1 PVI |
|---|---|---|
| gravity off (control) | 0.531 | 0.706 |
| upward, G = 0.33 / 1.3 / 3.3 | 0.567 / 0.646 / 0.717 | 0.737 / 0.792 / 0.839 |
| downward, G = 0.33 / 1.3 / 3.3 | 0.500 / 0.406 / 0.292 | 0.673 / 0.540 / 0.354 |

with G = k.k_ro.A.drho.g / (q.mu_o), the coefficient Dake (§10.5) adds to the numerator of the
fractional flow. The point of the case is the sign: an analytical solution with no gravity term is
neither an upper nor a lower bound, and in the stable direction the simulated breakthrough is *later*
than the analytical shock — something numerical dispersion cannot produce. Grid refinement
(15/30/60/120 cells) moves the gravity answers by <0.03 while the gravity-free control converges from
0.690 to 0.710 onto BL's 0.715, which is the "physics or truncation error?" separation `wf_capillary`
introduced, applied to gravity.

Complements `wf_gravity`: that case is the 2D override where gravity acts *across* the flow and
always costs recovery; this one is the 1D case where it acts *along* the flow and can pay.

**Gas-oil sibling probed and parked.** A first-pass FIM probe of crestal vs basal gas injection did
not produce a crisp exhibit (rungs within 0.05 of each other, gas breakthrough at 0.06-0.10 PVI);
numbers and the reason are preserved at tracker-migration commit `991b19d`. Not shipped.

### Delivery record (2026-08-01) — gravity

**T7.20 (new) — SHIPPED: `wf_gravity`, gravity override against the gravity-free BL reference.**
Sibling of `wf_capillary` in the "which Buckley-Leverett assumption breaks" family: a 30x1x20
vertical section (300 m x 20 m x 40 m, isotropic 5 D), rate-controlled injector, single-perforation
wells. Measured on this tree, replay
`pnpm vitest run src/lib/catalog/scenarios/wf_gravity.test.ts`; BL reference is breakthrough
0.586 PVI and recovery 0.715 at 1 PVI.

| variant | breakthrough (PVI) | RF at 1 PVI |
|---|---|---|
| gravity off (control) | 0.480 | 0.699 |
| N_g = 0.14 (640 m3/d) | 0.307 | 0.689 |
| N_g = 0.56 (160 m3/d, base) | 0.233 | 0.586 |
| N_g = 2.23 (40 m3/d) | 0.153 | 0.383 |

with N_g = drho.g.H.k / (mu_o.u_t.L). Density contrast at base rate: 0.704 / 0.651 / 0.586 / 0.493
for drho = 0 / 100 / 200 / 400. The k_z x gravity 2x2 shows the gravity penalty falling from 0.113
(k_z/k_x = 1) to 0.034 (k_z/k_x = 0.01) while the total shortfall against BL grows — the low-k_z
pair is bypassed for a reason that is not gravity. The producer-completion 2x2 reverses the sign:
producing from the top of the section with gravity on recovers 0.742, above every gravity-free run.

**Engine limitation this exposed (GitHub issue #10, since fixed — see below).** Well
completions shared one BHP with no wellbore hydrostatic correction, so a fully perforated well under
gravity biased its allocation towards the top of the section by ~rho.g.H — negligible against a
300 bar drawdown, dominant at the 1-2 bar drawdowns of the gravity-dominated regime. Every well in
this scenario perforates exactly one layer, which removes the allocation question entirely.

*Datum fix landed 2026-08-01.* `Well` now carries a datum depth (default: shallowest completion, the
Eclipse `WELSPECS` default) and a wellbore density (default: derived per step from the completion
fluids), from which each completion gets a `head_offset_bar`; every connection law on both solvers
works against `bhp + head_offset_bar`, and the rate-control BHP bisections bracket in datum space.
The offset is lagged to the state entering the step, so it is a constant of the step and the FIM
Jacobian is untouched. It is identically zero without gravity and zero for a single-completion well,
so nothing in this scenario or any other committed case moved.

**Fully perforated wells under gravity — fixed 2026-09-24 ([#10](https://github.com/sergeyfarin/ressim/issues/10)).** Replaying the shipped
deck with both wells perforated in all 20 layers, every sensitivity variant, on both solvers: IMPES
failed in four gravity variants (`ng_base` and `drho_base` at t = 120 d, `drho_strong` at 76 d,
`ng_gravity` at 3e-5 d, `kv_tight_gravity` at 0.015 d) and in `kv_tight_nogravity` at 4.8 d. FIM
was clean everywhere. The 20-step replay in the scenario test and the earlier reconstruction both
stopped short of the failures. Gravity was one trigger, not the cause. Four IMPES defects sat
behind them, each specific to multi-completion wells:

1. **The well-rate limiter measured each completion alone.** A rate-controlled well's fixed total
   is split across its completions, and the split moves with pressure. A completion going from 0
   to 7.5 m³/day read as a 750 % change against the 1 m³/day floor and cut dt tenfold at any dt,
   while the well's total never moved. The limiter now measures each physical well's summed rate.
2. **The pressure equation kept wrong-way completions open.** Transport shuts a producer
   completion below its connection pressure, as FIM does. The pressure equation still applied
   `PI·(p − p_conn)`, so the producer's upper completions, under the wellbore head, crossflowed
   back into the formation in the pressure solve only. With oil the two-phase residual, IMPES then
   reported 64 m³/day produced against 40 injected at steady pressure, and 0.85 recovery at 1 PVI
   against an inventory drop of 0.44 (FIM 0.56). BHP completions are now active-set terms.
3. **A multi-completion rate well's split was explicit.** Computed from the old pressures and held
   fixed, it went bang-bang when the layers barely communicate: 37 m³/day into a layer one substep,
   none the next. The reversals near the injector destroyed water at the saturation clamps, 42 %
   of pore volume on `kv_tight_nogravity`. The well's BHP is now an unknown of the pressure system,
   fixed by its rate (`impes/wells.rs`). A single-completion rate well keeps its fixed source.
4. **Retries assumed changes scale linearly with dt.** A 5 D fully perforated producer drains
   100 bar in about a microsecond, so the pressure and rate changes stayed pinned near 100 % however
   far dt fell, and 32 retries at ×0.675 ran out first. Two consecutive limited trials now measure
   the response's exponent, and a clearly sublinear one (< 0.5) is extrapolated with it. Only the
   dt-scaling limits count: the fixed halving on a control switch reads as a zero exponent and,
   taken for one, stalled a limiter-off waterflood.

After the fix every variant runs clean on both solvers, and fully perforated IMPES matches FIM:
recovery at 1 PVI 0.664 / 0.664 (base), 0.555 / 0.559 (`ng_gravity`), 0.611 / 0.611
(`drho_strong`), breakthrough within 0.02 PVI. Fixes 1–3 leave a single-completion run
bit-identical. Fix 4 changes the dt path only where two limited rejections in a row respond
sublinearly. On this scenario's single-completion wells, against `57a2fbd`: the base case and
`kv_tight_gravity` are identical in substeps and recovery. `ng_gravity` recovers 0.38133 at 1 PVI
against 0.38145, in 1502 substeps against 1465. The scenario tests, including the OPM cross-check,
pass unchanged. Multi-layer completions are usable under gravity.

**OPM Flow cross-check (added 2026-08-01).** The base case is now also an `OpmCase` deck, run with
flow 2026.04 and bundled as `src/lib/catalog/opm-flow-results/wf_gravity.json`. OPM: breakthrough
0.227 PVI, RF 0.583 at 1 PVI. ResSim: 0.253 / 0.585 — 0.4 % apart on recovery, 12 % on breakthrough,
both 18 % below BL. The artifact carries the run's own time -> PVI mapping (FVIT over the deck's pore
volume), so the OPM curves sit on the scenario's PVI axis beside the simulation and the analytical
curve; the `opm_cross_check` dimension varies only the ResSim report step.

**Enabler closed: completion layers on the live path.** `producerKLayers` / `injectorKLayers` existed
in `buildCreatePayload` and the worker but were not carried by `ParameterStore`, so only the
benchmark-preset path could use them. Now plumbed; empty array keeps the all-layers default.

### Delivery record (2026-07-24)

**T7.4 — SHIPPED (waterflood half).** `src/lib/catalog/scenarios/wf_capillary.ts` + `wf_capillary.test.ts`. First scenario in the catalog with `capillaryEnabled: true`. Two dimensions: a Brooks-Corey entry-pressure ladder against a fixed BL overlay, and a "physics or truncation error?" dimension contrasting a coarse capillary-free grid with a fine capillary one.

Load-bearing measurement (2026-07-24, this tree, 96 cells, 500 days, replay `pnpm vitest run src/lib/catalog/scenarios/wf_capillary.test.ts`): at the 400 bar drawdown `wf_bl1d` uses, even an 8 bar entry pressure changes front width by only ~3 % — the case is viscous-dominated to an unrealistic degree. At a representative 40 bar interwell drawdown the ladder is clean and monotonic:

| P_e (bar) | 0 | 1 | 3 | 8 |
|---|---|---|---|---|
| breakthrough (PVI) | 0.5650 | 0.5457 | 0.5157 | 0.4498 |
| front width (PVI) | 0.0805 | 0.1211 | 0.1776 | 0.2892 |

Both claims are guarded by tests: monotonic front spreading with P_e, earlier first water (imbibition ahead of the viscous front), and capillary smearing surviving grid refinement where numerical smearing does not.

**Still open in T7.4:** the gravity-capillary *transition zone* — the hydrostatic P_c = drho.g.h profile and Leverett J-function scaling. That is a saturation-versus-depth comparison and the run-results charts are time-series only. `src/lib/visualization/SpatialProfileChart.svelte` has since added a simulated-property profile beside the 3D view, but no scenario overlays an analytical transition zone on it.

**T7.1 — SHIPPED COMPLETE (E10 closed).** Delivered in two stages.

*Stage 1 — the analytical module.* `src/lib/analytical/wellTest.ts` + 37 tests: exponential integral E1 (series/continued-fraction, verified to 1e-12 relative against independently computed 40-digit values), line-source and semilog drawdown, Horner buildup, semilog line fitting, and the two inverse problems — permeability from the semilog slope and skin from the one-hour intercept, both verified by round trip over skin in [-3, 12]. Every constant is derived from the engine's own `DARCY_METRIC_FACTOR` rather than lifted from a field-unit textbook formula.

*Stage 2 — the scenario and its plumbing.* `'well-test'` is now a first-class `AnalyticalMethod` (union member, output contract, coarse-mode and picker-group mapping), with `computeWellTestOnTimeAxis`/`computeWellTestFromParams` in `analyticalParamAdapters.ts`, `buildWellTestReference` in `referenceOverlayBuilders.ts`, its own branch in `buildChartData.ts` (both the result and preview paths), a `well_test` chart layout opening on log time, and the scenario `dep_welltest.ts`. It was **not** piggybacked onto `depletion`, per ROADMAP Priority 2.1.

`AnalyticalOverlay` gained an optional `producerBhp` slot: a drawdown reference belongs against the simulated *flowing bottomhole pressure*, not average reservoir pressure, and no existing slot carried that. Every other builder leaves it null.

*Engine change this required.* `Well::bhp` is the well's configured target-or-limit and does not move under rate control, so the simulated curve was a flat line at the BHP floor. The solver already computes the flowing pressure every step (`solve_well_bhp_for_pressures`, and the FIM BHP unknown) and then discarded it. Added `ResolvedWellControl::flowing_bhp` and `Well::flowing_bhp`, published in both `record_step_report` (IMPES) and `record_fim_step_report` (FIM). **Reporting-only — nothing in either solve reads it back, so no trajectory can change.** The frontend prefers it and falls back to `bhp` for histories recorded before it existed.

*Measured result (2026-07-24, `dep_welltest.test.ts`).* Interpreting the simulated drawdown the way an engineer would:

| grid | 40 m | 20 m | 10 m |
|---|---|---|---|
| recovered k (true 10 mD) | 8.674 | 9.118 | 9.209 |
| recovered s (true 0) | -0.997 | -0.665 | -0.597 |

The bias converges monotonically with refinement but is still ~8 % at 10 m cells. Across the skin ladder (s = -2, 0, +5) the recovered permeability is identical to three decimals — the slope/offset separation the case teaches, holding exactly. Documented in the scenario rather than tuned away.

**T7.18 — SHIPPED, with its sign reversed by measurement.** New `endpoints_vs_geology` dimension on `sweep_vertical`: a 2x2 of Corey `n_o` (2 vs 4) against layer contrast (uniform vs V_DP ~ 0.8), plus `sweep_vertical.test.ts`.

Written first as an *amplification* case by analogy with the now-withdrawn kv/gravity interaction experiment; the simulator refuted that and the case was rewritten around what it actually does. Measured at a common 0.625 PVI (recovery of mobile oil):

| variant | base | curve only | layers only | both |
|---|---|---|---|---|
| recovery | 0.7257 | 0.5786 | 0.3794 | 0.3573 |

The individual penalties sum to -0.4935; the combined penalty is -0.3684. The two mechanisms **mask** each other — once a thief zone is bypassing most of the section, a worse oil curve has little left to spoil. The decision consequence is the teaching point: a one-at-a-time study values fixing the rock curve at 0.147 of mobile oil, while in the layered reservoir it returns 0.022, so a SCAL programme justified on the first number is over-valued ~7x.

The withdrawn kv/gravity experiment and active `endpoints_vs_geology` study have opposite interaction signs, so the direction cannot be guessed from one-at-a-time runs. Only the latter remains user-facing. Its second tell is unchanged: the Dykstra-Parsons overlay moves for geology and is blind to the Corey variant because the Corey exponent is not one of its inputs (`affectsAnalytical: false`, correctly).

**T7.11 negative result — attempted, refuted, not shipped.** A `wf_orientation` scenario was built and measured: same 31x31 grid, same pore volume, wells moved between edge-to-edge ("parallel") and corner-to-corner ("diagonal"), crossed with favorable and adverse mobility ratio. The construction cannot demonstrate the classical effect, and the measurements say so:

- Comparing at equal *days* is invalid under BHP control — the diagonal path has higher resistance, injects less per day, and sits at an earlier point in its flood. That alone produced a 36 % spread unrelated to orientation.
- Balanced rate control removes the confound at the source but drove IMPES substep counts so high that one 961-cell variant did not finish in ten minutes headless — not a browser-viable scenario.
- Comparing at equal PVI, controlled for each variant's own breakthrough (recovery gained over the 0.15 PV following breakthrough), the orientation gap was **larger at the favorable mobility ratio (35 %) than the adverse one (21 %)** — the opposite of the grid-orientation signature, and both far too large to be a discretization artifact.

Diagnosis: with a single injector-producer pair on a Cartesian grid, moving the wells changes the *pattern geometry* (path length, swept shape, boundary interaction) by far more than it changes the grid alignment, and the geometric term is itself mobility-dependent, so the 2x2 cannot separate them. The honest construction is the Yanosik & McCracken one: the same repeated five-spot represented two ways, which needs **multiple injectors and producers per run** (the worker's `payload.wells` array exists but no scenario drives it) or a rotated/nine-point grid capability. Reclassify T7.11 from "no engine gap" to "needs multi-well pattern support" and do not retry it with a single well pair.

### Suggested order

T7.4 and T7.1 are done. E8/T7.19 is next — because §7.C and §7.D cannot be told properly without it. T7.3 (aquifer) is the one large physics item worth committing to, since it unlocks T7.2's water-drive variant, T7.17 and live PUNQ-S3.

## Enabler gaps surfaced by Tiers 5–7 (backlog)

| Key | Gap | Unblocks | Effort |
|---|---|---|---|
| E1 | `permMode: 'field'` — per-cell perm arrays in payload + a `setPermeabilityField` wasm setter (core already stores per-cell `perm_x/y/z` vecs; only `uniform`/`perLayer`/`random` are exposed) | 5.4 Tavassoli, SPE10 M1/layer subsets, Egg | small |
| E2 | Declarative time-based well schedule in scenario params (`[{day, wellId, patch}]`) applied by the worker between report steps — wasm `setWellSchedule`/`setInjectedFluid` already exist, worker currently applies schedules once at create | 5.5 WAG, SPE9 | moderate |
| E3 | Per-well injected fluid (currently one global `injected_fluid`) | simultaneous water+gas injector patterns only — NOT needed for single-injector WAG | moderate, defer |
| E4 | Relperm hysteresis (Killough/Carlson) | quantitative WAG; scanning-curve teaching content | large |
| E5 | History/forecast chart affordance: vertical divider + shaded history window, so "all variants match here, diverge there" reads at a glance | 5.1, 5.4, PUNQ-S3 | **LANDED** (`resolveHistoryDivider`, including time-to-logTime boundary mapping as of 2026-07-28) |
| E6 | Inactive-cell / null-block support | *live* PUNQ-S3, Norne-like sectors (pre-run versions don't need it) | moderate |
| E7 | `runPolicy: 'prerun-artifacts'` scenario class — no worker run; variants map to bundled artifact keys; read-only parameter panel; 3D off | entire Tier 6 | **LANDED** as `capabilities.runMode`; no active plumbing-only demonstrator after the 2026-07-28 catalog review. Multi-artifact fan/ensemble split out to E8 |
| E8 | **Ensemble / fan-curve chart primitive** — N realizations as a P10/P50/P90 band rather than N labelled curves, across both live variants and multiple pre-run artifacts | T7.19 and therefore all of Tier 7.D; Tier 6.1 PUNQ-S3, 6.6 Egg | large. Lands in `buildChartData.ts` as a new sequential section (which the frontend-architecture skill explicitly permits — what it forbids is inlining analytical-method physics there) plus band-fill support in `ChartSubPanel`/curve types. Needs visual verification, so it is not a headless-testable change |
| E9 | Aquifer boundary model (analytical influx into boundary cells) | T7.2 water-drive gas, T7.3, T7.17, live 5.6 PUNQ-S3 | large (engine) |
| E10 | Well-test analytical module (`src/lib/analytical/wellTest.ts`) + `AnalyticalMethod` union entry and adapter | T7.1 | **CLOSED 2026-07-24** — module, union entry, contract, adapters, overlay builder, `well_test` chart layout and scenario all landed |
| E11 | **Multi-well patterns** — more than one injector/producer per run driven from scenario params. The worker already honors a `payload.wells` array; no scenario populates it | T7.11 done properly (Yanosik-McCracken five-spot pair), SPE9, pattern-density studies (T7.15) | moderate |

E1's sweep path is wired but the **single-run** path is not (`parameterStore.fieldPermX/Y/Z` default
`[]`, and scenario params do not map to them). Delivery is tracked in
[#16](https://github.com/sergeyfarin/ressim/issues/16) and should close with the first consuming
scenario (T7.9 / T7.6 / Egg).

The OPM summary parser (`tools/opm_flow/.../artifacts.py`) is **done** and all committed artifacts
are `status: "parsed"`. The deck/provenance work for `dep_pvt` and `gas_injection` closed
with [#20](https://github.com/sergeyfarin/ressim/issues/20), and `gas_drive` has a parsed artifact
and a graded acceptance test.

## Where to search for more

- **OnePetro / SPE** (onepetro.org is on the tool allowlist) — comparative solution projects, type-curve papers, field case studies with published data tables.
- **OPM repos** (github.com/OPM: `opm-tests`, `opm-data`) — ready decks: SPE1/3/5/9, Norne, model variants.
- **MRST** (SINTEF, mrst.no) — example library mirrors many classic cases with full parameter sets; good for cross-checking case setups.
- **SPE Reservoir Simulation Conference benchmark sessions** — newer CSP-style benchmarks (e.g. 11th CSP on CO2, currently out of engine scope).
- **University groups**: Stanford SUPRI/ECRB, Heriot-Watt, UNICAMP UNISIM, TU Delft (Egg), NTNU (Norne).

## Process per case

1. Verify reference + engine envelope (criteria above). 2. Follow `.claude/skills/add-scenario/`. 3. If OPM-comparable, add a deck via `.claude/skills/opm-reference-pipeline/`. 4. Define tolerance bands in the style of `docs/P4_TWO_PHASE_BENCHMARKS.md`. 5. Record provenance (paper/dataset, units, license) in the scenario file and README inventory.
