/-
Axiom check for `ldb-expr` (run by `lake build`, so by `scripts/check.sh`): every theorem
listed, and every declaration of the proof modules under `Proofs.LdbExpr`, depends only on
`propext`, `Classical.choice` and `Quot.sound`; otherwise this file fails to build.
-/
import AxiomCheck.Tool
import Proofs.LdbExpr.Total
import Proofs.LdbExpr.Semantics

-- Main results (Proofs/LdbExpr/Total.lean)
#assert_standard_axioms
  ldb_core.ldb_expr.op_at_bounds
  ldb_core.ldb_expr.location_inv
  ldb_core.ldb_expr.value_inv
  ldb_core.ldb_expr.with_value_inv
  ldb_core.ldb_expr.step_inv
  ldb_core.ldb_expr.push_overflow
  ldb_core.ldb_expr.step_not_out_of_fuel
  ldb_core.ldb_expr.run_out_of_fuel
  ldb_core.ldb_expr.run_result
  ldb_core.ldb_expr.run_inv
  ldb_core.ldb_expr.op_at_total
  ldb_core.ldb_expr.step_total
  ldb_core.ldb_expr.run_total
  ldb_core.ldb_expr.eval.step.spec
  ldb_core.ldb_expr.eval.run.spec
  ldb_core.ldb_expr.op.op_at.spec

-- Functional correctness of the pure stack and arithmetic operations (Proofs/LdbExpr/Semantics.lean)
#assert_standard_axioms
  ldb_core.ldb_expr.eval.exec_spec
  ldb_core.ldb_expr.eval.binary_generic
  ldb_core.ldb_expr.eval.unary_generic
  ldb_core.ldb_expr.eval.arith_generic
  ldb_core.ldb_expr.eval.comparison_generic
  ldb_core.ldb_expr.eval.sext_val

#assert_standard_axioms_in_modules Proofs.LdbExpr
