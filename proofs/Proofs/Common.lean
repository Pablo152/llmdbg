/-
Shared proof infrastructure for the core crates: import this (directly or through
`Proofs.LdbBytes.Read`) in every proof file. Nothing here depends on a particular crate.
`docs/proof-guide.md` explains when to use what.

* `Proofs.Common.Basic`: the Aeneas model of `?` (`from_residual_FromSame_spec`,
  `ok_of_branch`, `err_of_branch`; `branch_ok`, `branch_err`, `from_residual_same` for exact
  computation), `ite_bind`, `ite_ok`, `or_shl_eq_add`, `exists_ok_of_spec`, `ok_post`,
  `spec_self_eq`, and the `usize` width facts (`two_pow_usize_bits`,
  `U64.cast_Usize_val_of_le`, `Usize.MAX_cast_U64_val`, `take_drop_infix`).
* `Proofs.Common.Arith`: cast, platform-width, shift, bit and `u64` lemmas, and the
  `grind`/`agrind` registrations of the library's cast lemmas.
* `Proofs.Common.List`: reading back array updates, byte-indexed table lookups
  (`table_index_u8`), and a stack held as an array plus a length (`take_set_push`, …).
* `Proofs.Common.Spec`: `LoopPost`/`loop_spec` (loop bodies) and `Total`/`total_of_spec`
  (plain L1 statements).
* `Proofs.Common.Tactics`: `step_auto` (the standard stepping tactic), `step_fast`,
  `step_split`, `case_pair`, `split_pairs`, `resolve_branches`, `case_result`,
  `finish_results`, `finish_auto`.

The axiom check `AxiomCheck/LdbBytes.lean` sweeps every module under `Proofs.Common`.
-/
import Proofs.Common.Basic
import Proofs.Common.Arith
import Proofs.Common.List
import Proofs.Common.Spec
import Proofs.Common.Tactics
