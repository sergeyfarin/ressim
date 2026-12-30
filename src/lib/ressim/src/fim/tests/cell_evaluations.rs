//! #265: a FIM step evaluates cell properties in the assembler and nowhere else on the whole grid.

use super::trace_cost::{Fluids, corner_pair};
use crate::fim::flux::cell_evaluation_count;

#[test]
fn a_cpr_step_evaluates_cells_only_in_the_assembler() {
    for fluids in [Fluids::Water, Fluids::Gas] {
        // 14 x 14 is above the direct-solve limit, so CPR needs its pressure weights.
        let mut sim = corner_pair(fluids, 14, 14, true);
        cell_evaluation_count::take();
        sim.step(0.001);
        let stats = sim.last_fim_step_stats_ref().expect("a FIM step has stats");
        assert!(
            stats.linear_preconditioner_ms.unwrap() > 0.0,
            "{fluids:?}: CPR did not run"
        );
        let [face_props, separate_accumulation] = cell_evaluation_count::take();
        assert!(face_props > 0, "{fluids:?}");
        assert_eq!(separate_accumulation, 0, "{fluids:?}");
    }
}
