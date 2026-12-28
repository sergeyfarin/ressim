#!/usr/bin/env bash
set -euo pipefail

bucket="${1:-all}"

repo_root="$(cd "$(dirname "$0")/.." && pwd)"
manifest_path="$repo_root/src/lib/ressim/Cargo.toml"

log_file="$(mktemp)"
trap 'rm -f "$log_file"' EXIT

# Compile the test target once, up front. `set -e` would already abort on the
# first failing `cargo test`, but a dedicated build step reports a broken crate
# as a build failure instead of burying E0xxx output in a test bucket.
if ! cargo test --manifest-path "$manifest_path" --no-run; then
    echo "FAIL: test target does not compile — no gate was run." >&2
    exit 1
fi

# `cargo test <filter>` exits 0 when the filter matches nothing ("0 passed;
# ... N filtered out"). A renamed, deleted or cfg-ed-out test would silently
# turn its gate line into a no-op that still reports success, so every filter
# must be shown to have actually executed at least one test.
#
# "Executed" means *passed*, not merely *matched*. An `#[ignore]`d test is
# reported on the `test result:` line under `ignored`, so counting passed and
# ignored together would accept a filter that ran no code at all — exactly the
# silent-omission failure this check exists to prevent. Release-only replays in
# this repository are `#[ignore]`d, so that is a reachable state, not a
# hypothetical one.
#
# `check_gate_coverage` calls the bucket functions with `collecting=1` to read their filters
# instead of running them, so the list it checks is the one the buckets actually run.
collecting=0
collected_filters=()

run_test() {
    local filter="$1"
    local status=0

    if [ "$collecting" -eq 1 ]; then
        collected_filters+=("$filter")
        return 0
    fi

    cargo test --manifest-path "$manifest_path" "$filter" -- --nocapture 2>&1 | tee "$log_file" || status=$?
    if [ "$status" -ne 0 ]; then
        echo "FAIL: cargo test '$filter' exited $status." >&2
        exit "$status"
    fi

    local counts passed ignored
    counts="$(awk '/^test result:/ {
        gsub(/;/, "")
        for (i = 2; i <= NF; i++) {
            if ($i == "passed") p += $(i - 1)
            if ($i == "ignored") g += $(i - 1)
        }
    } END { print (p + 0) " " (g + 0) }' "$log_file")"
    passed="${counts%% *}"
    ignored="${counts##* }"

    if [ "$passed" -eq 0 ]; then
        if [ "$ignored" -gt 0 ]; then
            echo "FAIL: filter '$filter' matched only $ignored ignored test(s) — no code ran." >&2
            echo "      An \`#[ignore]\`d test cannot serve as a gate; select a running test" >&2
            echo "      or move this replay to the explicit release gate." >&2
        else
            echo "FAIL: filter '$filter' matched no tests — the gate did not run." >&2
            echo "      A test was probably renamed, removed or cfg-ed out; fix the filter." >&2
        fi
        exit 1
    fi

    if [ "$ignored" -gt 0 ]; then
        echo "gate ok: '$filter' ran $passed test(s) ($ignored ignored)"
    else
        echo "gate ok: '$filter' ran $passed test(s)"
    fi
}

run_shared() {
    run_test public_step_bhp_limited_producer_reports_same_control_state_on_both_solvers
    run_test public_step_gas_injector_reports_same_control_state_on_both_solvers
    run_test mixed_control_public_step_keeps_same_limit_flags_on_both_solvers
    run_test closed_system_public_step_keeps_same_water_inventory_on_both_solvers
    run_test material_balance_drift_warns_on_both_solvers
    run_test simple_pressure_control_public_step_has_same_stable_contract_on_both_solvers
    run_test multiple_wells_in_same_block_are_rejected_without_state_change
    run_test physics_depletion_oil_public_reporting_contract_holds_on_both_solvers
    run_test physics_depletion_gas_public_invariants_hold_on_both_solvers
    run_test physics_depletion_liberation_public_transition_contract_holds_on_both_solvers
    run_test physics_waterflood_1d_public_reporting_contract_holds_on_both_solvers
    run_test physics_gas_flood_short_inventory_and_reporting_contract_hold_on_both_solvers
    run_test physics_gas_cap_vertical_column_fim_matches_impes_hydrostatic_benchmark
    run_test physics_wells_sources_gas_injection_surface_totals_match_target_on_both_solvers
    run_test three_phase_gas_injector_reports_reservoir_injection_at_its_bg
    run_test physics_wellbore_datum
    run_test physics_geometry_gas_flood_2d_high_perm_streak_public_contract_holds_on_both_solvers
    run_test physics_geometry_waterflood_3d_high_kz_public_contract_holds_on_both_solvers
    # #11: IMPES and FIM agree on the bubble-point depletion column and IMPES keeps its oil balance.
    run_test physics_depletion_impes_matches_fim_and_conserves_oil
    # #40: the whole physics module, so a test added there is gated without being listed. Five
    # of its tests sat failing on master for want of exactly this line (~9 s debug).
    run_test tests::physics::
    # The setter and public-step API contracts, including the random-permeability fixture (#152).
    # Matched by none of the names above until then, apart from seven listed individually (~0.3 s).
    run_test tests::runtime_api::
    # #193: shared-physics and API modules that no name above selected, so a test added to any
    # of them is gated without being listed. One of the 272 tests that ran in no gate was failing
    # (see `fim::flux::` below). `ad::tests::` also matches `fim::assembly_ad::tests::` and
    # `fim::wells_ad::tests::`, which the FIM bucket selects too; the repeat costs ~0.1 s.
    # All of these together run in well under a second.
    run_test ad::tests::
    run_test pvt::tests::
    run_test relperm::
    run_test mobility::
    run_test tests::pvt_properties::
    run_test tests::three_phase::
    run_test tests::well_controls::
    run_test tests::geometry_api::
    # #217: the layered kv/kh study's case builder (its drivers are #[ignore]d; ~0.1 s).
    run_test tests::layered_kvkh_audit::
}

run_fim() {
    run_test spe1_first_year_matches_published_reference
    # Three-phase acceptance criteria — docs/THREE_PHASE_VALIDATION.md.
    run_test three_phase_gas_drive_matches_opm_flow_reference
    run_test three_phase_gas_drive_liberates_solution_gas_as_pressure_falls
    run_test three_phase_gas_injection_matches_opm_flow_twin
    run_test three_phase_gas_flood_breakthrough_time_is_within_acceptance_band
    run_test three_phase_gas_flood_saturation_front_is_monotone_and_advances
    run_test three_phase_gas_flood_phase_closure_holds_for_all_three_phases
    run_test fim::tests::spe1::
    run_test fim::tests::wells::
    # `fim::wells::tests::` is a *different* module from `fim::tests::wells::` — the unit tests
    # living beside `fim/wells.rs` rather than the integration tests under `fim/tests/`. It was
    # in no bucket, which is how two failures there (#27, #28) survived every green gate run
    # until the compositional-readiness audit found them by hand (#13).
    run_test fim::wells::tests::
    # The AD assembly and well-AD parity gates were likewise unselected by any bucket.
    run_test assembly_ad
    run_test wells_ad
    # `FIM-REPAIR-F4`: the whole linear stack (dispatch, well-Schur elimination/recovery, CPR,
    # direct backends and the report contract) was in no bucket either. The expensive offline
    # solver labs in this module are `#[ignore]`d and stay out; the gate counts passed tests.
    run_test fim::linear::
    # `FIM-REPAIR-F7`: `fim::flow_resv::` was likewise ungated, which is how a stale 1x1x1
    # fixture sat failing in it. Same omission class as #13.
    run_test fim::flow_resv::
    # `FIM-REPAIR-F5`: the lifecycle/rollback/conservation contracts — acceptance-residual
    # identity, rejected-attempt rollback and closed-system component conservation. Still
    # runnable by hand as the `fim_repair_` group; the gate selects the module instead (#193), so
    # a lifecycle test without the prefix is gated too. The one `fim_repair_` test outside it,
    # in `fim::newton::tests`, is selected by `fim::newton::` below.
    run_test fim::tests::repair_lifecycle::
    # #219: FIM honours the user's Timestep & Stability limits from the first accepted step.
    run_test fim::tests::step_limits::
    # #268: an untraced run does no trace work, and tracing changes no result.
    run_test fim::tests::trace_cost::
    # #267: the step timers cover the phases they name, without overlap.
    run_test fim::tests::step_timers::
    # #265: a step evaluates cell properties in the assembler only.
    run_test fim::tests::cell_evaluations::
    run_test dep_pss_fim_closed_system_depletion_invariants_hold
    run_test dep_pss_fim_single_cell_local_newton_leaves_small_absolute_oil_residual
    run_test dep_pss_fim_single_cell_depletion_is_timestep_stable
    # #193: the rest of the module, so a depletion test added later is gated without being
    # listed. Repeats the three above (~2 s); the slow ones in it are `#[ignore]`d.
    run_test fim::tests::depletion::
    # FIM-DIRECT-001 / FIM-BUBBLE-001 regressions. Their unit contracts live in `fim::properties`
    # and `fim::flash`, which, like the modules above, were in no bucket; the system tests share a
    # `does_not_fragment` suffix so a new one joins this gate by name.
    run_test fim::properties::
    run_test fim::flash::
    run_test does_not_fragment
    run_test physics_depletion_grid_convergence_fim
    # #193: FIM unit-test modules that no filter above selected — 251 tests between them, in
    # well under a second. `fim::flux::tests::flux_gate_two_phase_with_capillary` sat failing in
    # them, unseen, because its fixture landed on a relperm-table knot. Same omission class as
    # #13 and #40.
    run_test fim::newton::
    run_test fim::timestep::
    run_test fim::assembly::
    run_test fim::state::
    run_test fim::wells_inner::
    run_test fim::flux::
    run_test fim::scaling::
    run_test fim::layout::
    run_test fim::numjac::
    run_test fim::trace_sink::
    run_test simulator_defaults_to_flexible_gmres_for_input_dependent_cpr
}

run_impes() {
    # #71: the pressure/closure linear solvers, including RHS-scale and true-residual contracts.
    run_test solvers::
    run_test physics_depletion_grid_convergence_impes
    # #37: conservative three-phase IMPES closes oil, water and gas with compressible rock/water.
    run_test physics_depletion_impes_closes_balances_with_rock_and_water_compressibility
    run_test impes::tests::reporting::
    run_test impes::tests::transport::
    run_test impes::tests::timestep::
}

# #193: every engine test that runs must be selected by some gate, or it can sit failing unseen
# (#13, #40, and #193's 272 tests, one of them red). The gates are this script's buckets, the
# compositional `thermo` bucket and the Buckley-Leverett step, which `pr-tests.yml` runs on every
# pull request. `#[ignore]`d tests are the release gate's and are not checked here.
check_gate_coverage() {
    collecting=1
    collected_filters=()
    run_shared
    run_fim
    run_impes
    collecting=0

    local filters_file tests_file ignored_file
    filters_file="$(mktemp)"
    tests_file="$(mktemp)"
    ignored_file="$(mktemp)"
    printf '%s\n' "${collected_filters[@]}" > "$filters_file"
    # The `thermo` bucket of validate-compositional.sh, the one CI runs: its
    # `run_filter <filter> <minimum>` lines.
    awk '/^run_thermo\(\) \{/ { on = 1; next } on && /^}/ { on = 0 }
         on && $1 == "run_filter" && $3 ~ /^[0-9]+$/ { print $2 }' \
        "$repo_root/scripts/validate-compositional.sh" >> "$filters_file"
    echo benchmark_buckley >> "$filters_file"

    # Both listings walk the test targets (unit tests, each integration test, doc tests) in the
    # same order, and each target ends with its `N tests, M benchmarks` line. Each name is keyed
    # by its target's position, `<target>\t<name>`, so an ignored test in one target cannot
    # hide a running test of the same name in another. A `<target>\t` line with no name marks
    # each target. The two listings must agree on those markers, or the keys do not line up.
    local keyed='/^[0-9]+ tests?, [0-9]+ benchmarks?$/ { print ++t "\t"; next }
        sub(/: test$/, "") { print t + 1 "\t" $0 }'
    if ! cargo test --manifest-path "$manifest_path" -- --list 2>/dev/null |
        awk "$keyed" | LC_ALL=C sort -u > "$tests_file" ||
        ! cargo test --manifest-path "$manifest_path" -- --list --ignored 2>/dev/null |
        awk "$keyed" | LC_ALL=C sort -u > "$ignored_file" ||
        [ "$(grep -c $'\t$' "$tests_file")" -ne "$(grep -c $'\t$' "$ignored_file")" ]; then
        rm -f "$filters_file" "$tests_file" "$ignored_file"
        echo "FAIL: could not list the engine tests — the coverage check did not run." >&2
        exit 1
    fi

    local running
    # Still `<target>\t<name>`, so the same name in two targets stays two tests through the
    # count and the report.
    running="$(LC_ALL=C comm -23 "$tests_file" "$ignored_file" | awk -F '\t' '$2 != ""')"
    rm -f "$tests_file" "$ignored_file"
    local ungated
    # `cargo test <filter>` selects by substring in every target, so a test is gated when any
    # filter is a substring of its path. A name that is ungated in more than one target is
    # reported once per target, numbered in `cargo test -- --list` order.
    ungated="$(printf '%s\n' "$running" | awk -F '\t' '
        NR == FNR { if ($0 != "") filters[++n] = $0; next }
        $2 == "" { next }
        { for (i = 1; i <= n; i++) if (index($2, filters[i])) next; target[++m] = $1; name[m] = $2; seen[$2]++ }
        END {
            for (k = 1; k <= m; k++)
                print name[k] (seen[name[k]] > 1 ? " (test target " target[k] " of the listing)" : "")
        }
    ' "$filters_file" - | LC_ALL=C sort)"
    local total
    total="$(printf '%s\n' "$running" | grep -c .)" || total=0
    rm -f "$filters_file"

    if [ "$total" -eq 0 ]; then
        echo "FAIL: listed no engine tests — the coverage check did not run." >&2
        exit 1
    fi
    if [ -n "$ungated" ]; then
        echo "FAIL: $(printf '%s\n' "$ungated" | wc -l) running engine test(s) match no gate filter:" >&2
        printf '%s\n' "$ungated" | sed 's/^/  /' >&2
        echo "      Add a filter for the module to a bucket here (black-oil) or to" >&2
        echo "      validate-compositional.sh (compositional), or \`#[ignore]\` a release-only replay." >&2
        exit 1
    fi
    echo "gate ok: all $total running engine tests are selected by a gate filter"
}

case "$bucket" in
    coverage)
        check_gate_coverage
        ;;
    shared)
        run_shared
        ;;
    fim)
        run_fim
        ;;
    impes)
        run_impes
        ;;
    all)
        check_gate_coverage
        run_shared
        run_fim
        run_impes
        ;;
    *)
        echo "Usage: $0 {shared|fim|impes|all|coverage}" >&2
        exit 2
        ;;
esac
