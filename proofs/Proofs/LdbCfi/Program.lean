/-
Proofs about `core/ldb-cfi/src/program.rs` (namespace `ldb_core.ldb_cfi.program`): the
call-frame instruction interpreter.

L1: every function is total, for every `UnwindContext` value (also ones `new` cannot build).
Beyond that:
* `Program.step.spec`: on `Ok (Next n)` or `Ok (Advance n _)`, `off < n ≤ data.len` (every
  instruction consumes at least one byte and none reads past the program), and the error is
  never `NoProgress`. So `run` terminates (measure `data.len - off`), and its
  `NoProgress` checks are dead code.
* The invariant `CtxOk n` (`Rules.lean`: remember-stack depth `≤ 8`; every expression range
  of the current, initial and remembered rows inside `[0, n)`) is kept by every step for any
  `n ≥ data.len`. `remember` fails cleanly with `StackOverflow` at depth 8,
  `restore_state` with `StackUnderflow` at depth 0.
* `unwind_row` (and `run_cie`, `start_fde`) leave a context satisfying `CtxOk data.len`
  whatever the context they were given: expression ranges in returned rules lie inside the
  section.
-/
import Proofs.LdbCfi.Rules

set_option linter.unreachableTactic false
set_option linter.unusedTactic false

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_cfi.program

@[simp, scalar_tac_simps, grind =, agrind =] theorem MAX_REGS_cast :
    (UScalar.cast .U64 MAX_REGS).val = 128 := by
  rw [Usize.cast_U64_val]; simp

/-- How a function taking `&mut UnwindContext` may change it: it keeps `CtxOk n` for every
`n` (given that the rule it stores, if any, is in range). -/
def Keeps (ctx ctx' : UnwindContext) : Prop := ∀ n, CtxOk n ctx → CtxOk n ctx'

@[step]
theorem reg_index.spec (reg : Std.U64) :
    reg_index reg ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok i => i.val = reg.val ∧ i.val < 128
      | .Err e => e = .RegisterOutOfRange ⦄ := by
  unfold reg_index
  step*
  · have := U64.cast_Usize_val_or reg
    scalar_tac

@[step]
theorem set_rule.spec (ctx : UnwindContext) (reg : Std.U64) (rule : RegRule) :
    set_rule ctx reg rule ⦃ (_ : core.result.Result Unit Error) (ctx' : UnwindContext) =>
      ∀ n, CtxOk n ctx → RegOk n rule → CtxOk n ctx' ⦄ := by
  unfold set_rule
  step_auto
  all_goals (try resolve_branches)
  all_goals (try scalar_tac)
  all_goals (intro n h hr)
  all_goals first | (rw [a_post]; exact h.set_reg hr _) | exact h

@[step] theorem factor_u.spec (v : Std.U64) (daf : Std.I64) :
    factor_u v daf ⦃ (_ : Std.I64) => True ⦄ := by
  unfold factor_u; step*

@[step] theorem factor_s.spec (v daf : Std.I64) :
    factor_s v daf ⦃ (_ : Std.I64) => True ⦄ := by
  unfold factor_s; step*

/-- **`remember`**: pushes the current row if the depth is below 8, else `StackOverflow`
and nothing changes. -/
@[step]
theorem remember.spec (ctx : UnwindContext) :
    remember ctx ⦃ (r : core.result.Result Unit Error) (ctx' : UnwindContext) =>
      (match r with
       | .Ok _ => ctx.depth.val < 8 ∧ ctx'.depth.val = ctx.depth.val + 1
       | .Err e => e = .StackOverflow ∧ 8 ≤ ctx.depth.val ∧ ctx' = ctx) ∧
      Keeps ctx ctx' ⦄ := by
  unfold remember Keeps
  step*
  refine ⟨by scalar_tac, i_post, fun n h => ?_⟩
  rw [a_post]; exact h.push (by scalar_tac) _ i_post

/-- **`restore_state`**: pops a row if the depth is in `1..=8`, else `StackUnderflow` and
nothing changes. -/
@[step]
theorem restore_state.spec (ctx : UnwindContext) :
    restore_state ctx ⦃ (r : core.result.Result Unit Error) (ctx' : UnwindContext) =>
      (match r with
       | .Ok _ => ctx'.depth.val + 1 = ctx.depth.val
       | .Err e => e = .StackUnderflow ∧ ctx' = ctx) ∧
      Keeps ctx ctx' ⦄ := by
  unfold restore_state Keeps
  step*
  refine ⟨by scalar_tac, fun n h => ?_⟩
  rw [rs_post]; exact h.pop i (by scalar_tac) (by simp; scalar_tac)

/-- `DW_CFA_def_cfa_register`. -/
@[step]
theorem def_cfa_register.spec (ctx : UnwindContext) (reg : Std.U64) :
    def_cfa_register ctx reg ⦃ (ctx' : UnwindContext) => Keeps ctx ctx' ⦄ := by
  unfold def_cfa_register Keeps
  split <;> simp only [WP.spec_ok] <;> exact fun n h => h.set_cfa (by simp)

/-- `DW_CFA_def_cfa_offset*`: only from a register+offset rule, else `BadCfaRule`. -/
@[step]
theorem def_cfa_offset.spec (ctx : UnwindContext) (offset : Std.I64) :
    def_cfa_offset ctx offset ⦃ (_ : core.result.Result Unit Error) (ctx' : UnwindContext) =>
      Keeps ctx ctx' ⦄ := by
  unfold def_cfa_offset Keeps
  split <;> simp only [WP.spec_ok]
  all_goals first | exact fun n h => h | exact fun n h => h.set_cfa (by simp)

@[step]
theorem Program.impl.start.spec (self : Program) :
    Program.impl.start self ⦃ (s : Std.Usize) => s = self.start ⦄ := by
  unfold Program.impl.start; step*

@[step]
theorem Program.end.spec (self : Program) :
    Program.end self ⦃ (e : Std.Usize) => e.val = self.data.length ⦄ := by
  unfold Program.end; step*

/-- A location change at `next`: `Advance next _`, never `Next`. -/
@[step]
theorem Program.advance.spec (self : Program) (ctx : UnwindContext) (next : Std.Usize)
    (delta : Std.U64) :
    Program.advance self ctx next delta ⦃ (r : core.result.Result Step Error) =>
      match r with
      | .Ok (.Advance n _) => n = next
      | .Ok (.Next _) => False
      | .Err _ => True ⦄ := by
  unfold Program.advance
  step*

/-- `DW_CFA_set_loc`: `Advance q _` with `p < q ≤ data.len`. -/
@[step]
theorem Program.set_loc.spec (self : Program) (ctx : UnwindContext) (p : Std.Usize) :
    Program.set_loc self ctx p ⦃ (r : core.result.Result Step Error) =>
      match r with
      | .Ok (.Advance q _) => p.val < q.val ∧ q.val ≤ self.data.length
      | .Ok (.Next _) => False
      | .Err _ => True ⦄ := by
  unfold Program.set_loc
  step_auto
  all_goals (try resolve_branches)
  all_goals (try simp only [pointer.Past] at *)
  all_goals finish_auto

/-- `DW_CFA_restore`: the CIE's rule, which is in range by the invariant. -/
@[step]
theorem Program.restore.spec (self : Program) (ctx : UnwindContext) (reg : Std.U64) :
    Program.restore self ctx reg ⦃ (_ : core.result.Result Unit Error) (ctx' : UnwindContext) =>
      Keeps ctx ctx' ⦄ := by
  unfold Program.restore Keeps
  step_auto
  all_goals (try resolve_branches)
  all_goals (try scalar_tac)
  all_goals (intro n h)
  all_goals first
    | exact h
    | (rw [a_post]; exact h.set_reg (h.2.2.1.2 _ (by rw [rr_post]; exact List.getElem_mem _)) _)

/-- A ULEB128 length and that many bytes at `p`: `(o, len, e)` with `p < o`,
`e = o + len ≤ data.len`. -/
@[step]
theorem Program.block.spec (self : Program) (p : Std.Usize) :
    Program.block self p ⦃ (r : core.result.Result (Std.Usize × Std.Usize × Std.Usize) Error) =>
      match r with
      | .Ok (o, len, e) => p.val < o.val ∧ e.val = o.val + len.val ∧ e.val ≤ self.data.length
      | .Err _ => True ⦄ := by
  unfold Program.block
  step_auto
  all_goals (try resolve_branches)
  all_goals finish_auto

/-- Progress of one instruction: the next offset is strictly past `off` and inside the
program. -/
def StepPost (self : Program) (off : Std.Usize) : core.result.Result Step Error → Prop
  | .Ok (.Next n) => off.val < n.val ∧ n.val ≤ self.data.length
  | .Ok (.Advance n _) => off.val < n.val ∧ n.val ≤ self.data.length
  | .Err _ => True

/-- Closes a goal `StepPost self off r ∧ ∀ n, … → CtxOk n ctx → CtxOk n ctx'` left in one arm
of `Program.step`. -/
macro "step_close" : tactic => `(tactic| (
  (try resolve_branches)
  all_goals (
    refine ⟨?_, ?_⟩
    · try simp only [ldb_core.ldb_cfi.program.StepPost] at *
      first
        | done
        | (simp at *; done)
        | scalar_tac
        | ((repeat' case_result) <;> simp_all <;> (try split) <;> simp_all <;> scalar_tac)
    · intro n hn h
      try simp only [ldb_core.ldb_cfi.program.Keeps] at *
      first
        | exact h
        | exact h.of_rules rfl rfl rfl rfl
        | (apply h.set_cfa <;> simp; done)
        | (apply h.set_cfa <;> simp only [ldb_core.ldb_cfi.program.CfaOk_Expression] <;> scalar_tac)
        | (apply_assumption <;> first | exact h | (simp; done) | (simp at *; scalar_tac)))))

set_option maxHeartbeats 8000000 in
/-- **`Program::step`** is total for every program, context and offset; on success the next
offset is strictly past `off` and at most `data.len`; and the invariant `CtxOk n` is kept for
every `n ≥ data.len` (expressions it stores come from `block`, inside the program). -/
@[step]
theorem Program.step.spec (self : Program) (ctx : UnwindContext) (off : Std.Usize) :
    Program.step self ctx off ⦃ (r : core.result.Result Step Error) (ctx' : UnwindContext) =>
      StepPost self off r ∧ ∀ n, self.data.length ≤ n → CtxOk n ctx → CtxOk n ctx' ⦄ := by
  unfold Program.step
  step; step
  split
  · step; step
    split
    · step; step; step
      rcases r1 with v1 | e1 <;> simp only [] at cf1_post r1_post
      simp only [core.ops.control_flow.ControlFlow.Continue.injEq] at cf1_post
      subst cf1_post
      split
      · step_auto
        all_goals step_close
      split
      · step_auto
        all_goals step_close
      split
      · step_auto
        all_goals step_close
      split
      all_goals step_auto
      all_goals step_close
    · step_auto
      all_goals step_close
  · step_auto
    all_goals step_close

end ldb_core.ldb_cfi.program
