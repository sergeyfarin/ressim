//! Exact solve of the small CPR coarse pressure system by sparse LU.

use faer::dyn_stack::{MemBuffer, MemStack};
use faer::mat::MatMut;
use faer::sparse::linalg::SupernodalThreshold;
use faer::sparse::linalg::lu::{
    LuRef, LuSymbolicParams, NumericLu, SymbolicLu, factorize_symbolic_lu,
};
use faer::sparse::{SparseColMat, SymbolicSparseColMat};
use faer::{Conj, Par};
use nalgebra::DVector;

/// Sparse LU factors, with row pivoting, of one coarse pressure matrix.
#[derive(Clone, Debug)]
pub(super) struct CoarsePressureLu {
    symbolic: SymbolicLu<usize>,
    numeric: NumericLu<usize, f64>,
}

impl CoarsePressureLu {
    /// Factorizes the square matrix whose row `i` holds the `(column, value)` pairs `rows[i]`,
    /// each column at most once. Returns `None` when the matrix is empty or singular, so the
    /// caller can fall back to the iterative coarse solve.
    pub(super) fn factorize(rows: &[Vec<(usize, f64)>]) -> Option<Self> {
        let n = rows.len();
        if n == 0 {
            return None;
        }

        let mut col_ptr = vec![0usize; n + 1];
        for &(col, _) in rows.iter().flatten() {
            col_ptr[col + 1] += 1;
        }
        for col in 0..n {
            col_ptr[col + 1] += col_ptr[col];
        }
        let mut next = col_ptr.clone();
        let mut row_idx = vec![0usize; col_ptr[n]];
        let mut values = vec![0.0; col_ptr[n]];
        for (row, entries) in rows.iter().enumerate() {
            for &(col, value) in entries {
                row_idx[next[col]] = row;
                values[next[col]] = value;
                next[col] += 1;
            }
        }
        let matrix = SparseColMat::new(
            SymbolicSparseColMat::new_checked(n, n, col_ptr, None, row_idx),
            values,
        );

        // Simplicial, never supernodal: the supernodal kernels pick SIMD and FMA instructions at
        // run time, which would let native and wasm differ in the last bit (#62). faer's own
        // heuristic also chooses simplicial for grids of this size, but it is only a heuristic.
        let params = LuSymbolicParams {
            supernodal_flop_ratio_threshold: SupernodalThreshold::FORCE_SIMPLICIAL,
            ..LuSymbolicParams::default()
        };
        let symbolic = factorize_symbolic_lu(matrix.symbolic(), params).ok()?;
        let mut numeric = NumericLu::new();
        let mut memory = MemBuffer::try_new(
            symbolic.factorize_numeric_lu_scratch::<f64>(Par::Seq, Default::default()),
        )
        .ok()?;
        symbolic
            .factorize_numeric_lu(
                &mut numeric,
                matrix.as_ref(),
                Par::Seq,
                MemStack::new(&mut memory),
                Default::default(),
            )
            .ok()?;

        // The simplicial LU divides by a zero pivot and still returns `Ok`. A zero pivot makes
        // its own unknown non-finite for every right-hand side, so one solve finds it.
        let factors = Self { symbolic, numeric };
        factors
            .solve(&DVector::from_element(n, 1.0))
            .iter()
            .all(|value| value.is_finite())
            .then_some(factors)
    }

    pub(super) fn solve(&self, rhs: &DVector<f64>) -> DVector<f64> {
        let n = rhs.len();
        let mut solution = rhs.clone();
        let mut memory = MemBuffer::new(self.symbolic.solve_in_place_scratch::<f64>(1, Par::Seq));
        LuRef::new_unchecked(&self.symbolic, &self.numeric).solve_in_place_with_conj(
            Conj::No,
            MatMut::from_column_major_slice_mut(solution.as_mut_slice(), n, 1),
            Par::Seq,
            MemStack::new(&mut memory),
        );
        solution
    }
}

#[cfg(test)]
mod tests {
    use nalgebra::DMatrix;

    use super::*;

    fn to_dense(rows: &[Vec<(usize, f64)>]) -> DMatrix<f64> {
        let mut dense = DMatrix::zeros(rows.len(), rows.len());
        for (row, entries) in rows.iter().enumerate() {
            for &(col, value) in entries {
                dense[(row, col)] = value;
            }
        }
        dense
    }

    /// Seven-point stencil with direction-dependent, unsymmetric couplings.
    fn unsymmetric_stencil(nx: usize, ny: usize, nz: usize) -> Vec<Vec<(usize, f64)>> {
        let id = |i: usize, j: usize, k: usize| i + nx * (j + ny * k);
        let mut rows = Vec::new();
        for k in 0..nz {
            for j in 0..ny {
                for i in 0..nx {
                    let row = id(i, j, k);
                    let mut entries = Vec::new();
                    if k > 0 {
                        entries.push((id(i, j, k - 1), -0.03));
                    }
                    if j > 0 {
                        entries.push((id(i, j - 1, k), -0.9));
                    }
                    if i > 0 {
                        entries.push((id(i - 1, j, k), -1.7));
                    }
                    entries.push((row, 4.0 + (row % 7) as f64));
                    if i + 1 < nx {
                        entries.push((id(i + 1, j, k), -0.4));
                    }
                    if j + 1 < ny {
                        entries.push((id(i, j + 1, k), -1.1));
                    }
                    if k + 1 < nz {
                        entries.push((id(i, j, k + 1), -0.2));
                    }
                    rows.push(entries);
                }
            }
        }
        rows
    }

    #[test]
    fn coarse_lu_matches_a_dense_solve_on_an_unsymmetric_3d_stencil_that_needs_pivoting() {
        let mut rows = unsymmetric_stencil(8, 8, 4);
        // Swapping two coupled rows leaves zeros on the diagonal, so pivoting is required.
        rows.swap(100, 101);
        rows[100].retain(|&(col, _)| col != 100);
        let n = rows.len();
        let rhs = DVector::from_fn(n, |row, _| ((row * 37) % 11) as f64 - 5.0);

        let lu = CoarsePressureLu::factorize(&rows).expect("the matrix is regular");
        let solution = lu.solve(&rhs);
        let dense = to_dense(&rows);
        let expected = dense
            .clone()
            .lu()
            .solve(&rhs)
            .expect("the matrix is regular");

        assert_eq!(dense[(100, 100)], 0.0);
        assert!((&dense * &solution - &rhs).norm() <= 1e-13 * rhs.norm());
        assert!((&solution - &expected).norm() <= 1e-12 * expected.norm());
    }

    /// The supernodal kernels round differently on native and wasm, so the route must not follow
    /// faer's heuristic. faer has no accessor for the route it took; its `Debug` output names it.
    #[test]
    fn coarse_lu_stays_simplicial_where_faer_would_choose_supernodal() {
        // Dense, because faer goes supernodal above 40 flops per factor entry, about n / 3 here.
        let n = 150;
        let rows: Vec<Vec<(usize, f64)>> = (0..n)
            .map(|row| {
                (0..n)
                    .map(|col| (col, if row == col { 2.0 * n as f64 } else { -1.0 }))
                    .collect()
            })
            .collect();
        let col_ptr = (0..=n).map(|col| col * n).collect();
        let row_idx = (0..n * n).map(|entry| entry % n).collect();
        let pattern = SymbolicSparseColMat::new_checked(n, n, col_ptr, None, row_idx);
        let automatic = factorize_symbolic_lu(pattern.as_ref(), LuSymbolicParams::default())
            .expect("the pattern is valid");
        let lu = CoarsePressureLu::factorize(&rows).expect("the matrix is regular");

        assert!(format!("{automatic:?}").contains("raw: Supernodal"));
        assert!(format!("{:?}", lu.symbolic).contains("raw: Simplicial"));
    }

    #[test]
    fn coarse_lu_rejects_singular_matrices() {
        // Exact cancellation: the second pivot is 1 - 0.5 * 2 = 0.
        let zero_pivot = vec![vec![(0, 2.0), (1, 2.0)], vec![(0, 1.0), (1, 1.0)]];
        // The zero pivot is not the last one, and its row still couples to the others.
        let inner_zero_pivot = vec![
            vec![(0, 2.0), (1, 2.0), (2, 1.0)],
            vec![(0, 1.0), (1, 1.0), (2, 3.0)],
            vec![(0, 4.0), (1, 4.0), (2, 5.0)],
        ];
        let empty_row = vec![vec![(0, 2.0), (1, 1.0)], vec![]];
        let not_finite = vec![vec![(0, f64::NAN), (1, 1.0)], vec![(0, 1.0), (1, 2.0)]];

        for rows in [zero_pivot, inner_zero_pivot, empty_row, not_finite, vec![]] {
            assert!(
                CoarsePressureLu::factorize(&rows).is_none(),
                "accepted {rows:?}"
            );
        }
    }
}
