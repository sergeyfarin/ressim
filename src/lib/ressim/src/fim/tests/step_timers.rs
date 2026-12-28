//! #267: each `FimStepStats` timer covers the work it names, and the phases do not overlap.

use super::trace_cost::{Fluids, corner_pair};

#[test]
fn step_timers_cover_their_phases_without_overlap() {
    // 6 x 6 takes the small-system direct solve, 14 x 14 (592 unknowns) CPR behind the well
    // elimination. 17 x 10 is above the 512-row direct limit with its wells (514) and below it
    // without them (510): the CPR weights are computed, then the reduced system is solved directly.
    for (fluids, nx, ny, opm_aligned, dt_days, used_cpr) in [
        (Fluids::Water, 6, 6, true, 0.5, false),
        (Fluids::Gas, 6, 6, true, 0.01, false),
        (Fluids::Water, 17, 10, true, 0.05, false),
        (Fluids::Water, 14, 14, true, 0.05, true),
        (Fluids::Gas, 14, 14, true, 0.001, true),
        (Fluids::Water, 14, 14, false, 0.05, true),
    ] {
        let label = format!("{fluids:?}, {nx} x {ny}, opm_aligned={opm_aligned}");
        let mut sim = corner_pair(fluids, nx, ny, opm_aligned);
        sim.step(dt_days);
        let stats = sim.last_fim_step_stats_ref().expect("a FIM step has stats");

        let total = stats.solver_ms.unwrap();
        let assembly = stats.assembly_ms.unwrap();
        let linear = stats.linear_solve_ms.unwrap();
        let preconditioner = stats.linear_preconditioner_ms.unwrap();
        let update = stats.state_update_ms.unwrap();
        println!(
            "{label}: total {total:.2} ms, assembly {:.1} %, linear {:.1} % (preconditioner \
             {:.1} %), update {:.1} %, other {:.1} %",
            100.0 * assembly / total,
            100.0 * linear / total,
            100.0 * preconditioner / total,
            100.0 * update / total,
            100.0 * (total - assembly - linear - update) / total,
        );

        assert!(assembly > 0.0, "{label}: assembly ran but took no time");
        assert!(linear > 0.0, "{label}: linear solves ran but took no time");
        assert!(update > 0.0, "{label}: updates ran but took no time");
        assert_eq!(
            stats.property_eval_ms, None,
            "{label}: property evaluation is not timed on its own"
        );

        assert_eq!(
            preconditioner > 0.0,
            used_cpr,
            "{label}: preconditioner {preconditioner} ms"
        );
        assert!(
            preconditioner < linear,
            "{label}: the preconditioner build is part of the linear time"
        );

        // Disjoint intervals of one clock cannot add up to more than the interval around them.
        let phases = assembly + linear + update;
        assert!(
            phases <= total * (1.0 + 1e-9),
            "{label}: phases add up to {phases} ms of {total} ms"
        );
    }
}
