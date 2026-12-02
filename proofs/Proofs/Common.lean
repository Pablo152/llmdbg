/-
Shared proof infrastructure for the core crates: import this (directly or through
`Proofs.LdbBytes.Read`) in every proof file. Nothing here mentions a particular crate.
`docs/proof-guide.md` explains when to use what.

* `Proofs.Common.Basic`: the Aeneas model of `?` (`from_residual_FromSame_spec`,
  `ok_of_branch`, `err_of_branch`), `ite_bind`, `or_shl_eq_add`, `exists_ok_of_spec`, and the
  `usize` width facts (`two_pow_usize_bits`, `U64.cast_Usize_val_of_le`,
  `Usize.MAX_cast_U64_val`, `take_drop_infix`).
* `Proofs.Common.Arith`: cast, platform-width, shift and list/array lemmas, and the
  `grind`/`agrind` registrations of the library's cast lemmas.
* `Proofs.Common.Spec`: `LoopPost`/`loop_spec` (loop bodies) and `Total`/`total_of_spec`
  (plain L1 statements).
* `Proofs.Common.Tactics`: `step_auto` (the standard stepping tactic), `case_pair`,
  `split_pairs`, `resolve_branches`, `case_result`, `finish_results`.

The axiom check `AxiomCheck/LdbBytes.lean` sweeps every module under `Proofs.Common`.
-/
import Proofs.Common.Basic
import Proofs.Common.Arith
import Proofs.Common.Spec
import Proofs.Common.Tactics
