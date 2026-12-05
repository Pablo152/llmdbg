/-
Proofs about the drivers of `core/ldb-cfi/src/program.rs` (namespace
`ldb_core.ldb_cfi.program`): `Program::run` (the interpreter loop), the `UnwindContext`
accessors, and `cie_program`, `fde_program`, `run_cie`, `start_fde`, `unwind_row`.

* `run` terminates for the stated reason: by `Program.step.spec` every step moves the offset
  strictly forward and inside the program, so `data.len - off` decreases; the loop's
  `n <= off` checks never fire.
* `run`, `run_cie`, `start_fde` and `unwind_row` keep / establish the invariant `CtxOk`:
  after `unwind_row` (or `run_cie`/`start_fde`) succeeds, for any context it was given, the
  depth is at most 8 and every expression range of the current, initial and remembered rows
  lies inside the section (`CtxOk self.data.length`).
-/
import Proofs.LdbCfi.Program

set_option linter.unreachableTactic false
set_option linter.unusedTactic false

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_cfi.program

/-! ## `UnwindContext` -/

@[step]
theorem UnwindContext.new.spec :
    UnwindContext.new ⦃ (ctx : UnwindContext) => ∀ n, CtxOk n ctx ⦄ := by
  unfold UnwindContext.new
  simp only [WP.spec_ok]
  intro n
  exact CtxOk.of_reset n _ rfl rfl rfl

@[step]
theorem UnwindContext.Insts.CoreDefaultDefault.default.spec :
    UnwindContext.Insts.CoreDefaultDefault.default ⦃ (ctx : UnwindContext) => ∀ n, CtxOk n ctx ⦄ := by
  unfold UnwindContext.Insts.CoreDefaultDefault.default
  exact UnwindContext.new.spec

@[step]
theorem UnwindContext.reset.spec (self : UnwindContext) :
    UnwindContext.reset self ⦃ (ctx : UnwindContext) => ∀ n, CtxOk n ctx ⦄ := by
  unfold UnwindContext.reset
  simp only [WP.spec_ok]
  intro n
  exact CtxOk.of_reset n _ rfl rfl rfl

@[step]
theorem UnwindContext.set_location.spec (self : UnwindContext) (loc : Std.U64) :
    UnwindContext.set_location self loc ⦃ (ctx : UnwindContext) => Keeps self ctx ⦄ := by
  unfold UnwindContext.set_location Keeps
  simp only [WP.spec_ok]
  exact fun n h => h.of_rules rfl rfl rfl rfl

@[step] theorem UnwindContext.impl.location.spec (self : UnwindContext) :
    UnwindContext.impl.location self ⦃ (x : Std.U64) => x = self.location ⦄ := by
  unfold UnwindContext.impl.location; step*
@[step] theorem UnwindContext.impl.end.spec (self : UnwindContext) :
    UnwindContext.impl.end self ⦃ (x : Std.U64) => x = self.end ⦄ := by
  unfold UnwindContext.impl.end; step*
@[step] theorem UnwindContext.cfa.spec (self : UnwindContext) :
    UnwindContext.cfa self ⦃ (x : CfaRule) => x = self.current.cfa ⦄ := by
  unfold UnwindContext.cfa; step*
@[step] theorem UnwindContext.rules.spec (self : UnwindContext) :
    UnwindContext.rules self ⦃ (x : RuleSet) => x = self.current ⦄ := by
  unfold UnwindContext.rules; step*
@[step] theorem UnwindContext.impl.args_size.spec (self : UnwindContext) :
    UnwindContext.impl.args_size self ⦃ (x : Std.U64) => x = self.args_size ⦄ := by
  unfold UnwindContext.impl.args_size; step*
@[step] theorem UnwindContext.stack_depth.spec (self : UnwindContext) :
    UnwindContext.stack_depth self ⦃ (x : Std.Usize) => x = self.depth ⦄ := by
  unfold UnwindContext.stack_depth; step*

/-- **`rule`**: a rule of the current row (so in range when `CtxOk n self`), or
`Unspecified` past `MAX_REGS`. -/
@[step]
theorem UnwindContext.rule.spec (self : UnwindContext) (reg : Std.U64) :
    UnwindContext.rule self reg ⦃ (r : RegRule) =>
      r ∈ self.current.regs.val ∨ r = .Unspecified ⦄ := by
  unfold UnwindContext.rule
  step* by (subst_vars; have := U64.cast_Usize_val_or reg; simp at *; scalar_tac)
  all_goals first | (right; rfl) | (left; subst_vars; exact List.getElem_mem _) | (left; simp_all [List.getElem_mem])

@[step]
theorem UnwindContext.initial_rule.spec (self : UnwindContext) (reg : Std.U64) :
    UnwindContext.initial_rule self reg ⦃ (r : RegRule) =>
      r ∈ self.initial.regs.val ∨ r = .Unspecified ⦄ := by
  unfold UnwindContext.initial_rule
  step* by (subst_vars; have := U64.cast_Usize_val_or reg; simp at *; scalar_tac)
  all_goals first | (right; rfl) | (left; subst_vars; exact List.getElem_mem _) | (left; simp_all [List.getElem_mem])

/-! ## `run` -/

/-- Loop invariant of `run`: the invariant of the starting context is kept. -/
def RunInv (len : Nat) (ctx0 : UnwindContext) (st : UnwindContext × Std.Usize) : Prop :=
  ∀ n, len ≤ n → CtxOk n ctx0 → CtxOk n st.1

def RunPost (len : Nat) (ctx0 : UnwindContext)
    (res : core.result.Result Unit Error × UnwindContext) : Prop :=
  ∀ n, len ≤ n → CtxOk n ctx0 → CtxOk n res.2

set_option maxHeartbeats 1000000 in
theorem Program.run_loop.body.spec (s : Slice Std.U8) (off : Std.Usize) (i : Std.U64)
    (i1 : Std.I64) (i2 : Std.U8) (pc : pointer.PointerContext) (b : Bool) (pc1 : Std.U64)
    (ctx0 ctx : UnwindContext) (off1 : Std.Usize) (hinv : RunInv s.length ctx0 (ctx, off1)) :
    Program.run_loop.body s off i i1 i2 pc b pc1 ctx off1
    ⦃ LoopPost (RunPost s.length ctx0) (RunInv s.length ctx0)
      (fun st => s.length - st.2.val) (ctx, off1) ⦄ := by
  unfold RunInv at hinv
  unfold Program.run_loop.body LoopPost RunPost RunInv
  step_auto
  all_goals (try resolve_branches)
  all_goals first
    | (refine ⟨fun n hn h0 => ?_, ?_⟩
       · first
           | exact r_post1 n hn (hinv n hn h0)
           | exact (r_post1 n hn (hinv n hn h0)).of_rules rfl rfl rfl rfl
       · subst_vars; simp only [StepPost] at r_post; scalar_tac)
    | (intro n hn h0
       first
         | exact r_post1 n hn (hinv n hn h0)
         | exact (r_post1 n hn (hinv n hn h0)).of_rules rfl rfl rfl rfl
         | exact hinv n hn h0)

/-- **`run`** terminates on every program and context (measure `data.len - off`, by
`Program.step.spec`), and keeps `CtxOk n` for every `n ≥ data.len`. -/
@[step]
theorem Program.run.spec (self : Program) (ctx : UnwindContext) (pc : Std.U64) :
    Program.run self ctx pc ⦃ (_ : core.result.Result Unit Error) (ctx' : UnwindContext) =>
      ∀ n, self.data.length ≤ n → CtxOk n ctx → CtxOk n ctx' ⦄ := by
  unfold Program.run Program.run_loop
  apply WP.spec_mono (loop_spec (fun st => self.data.length - st.2.val)
    (RunInv self.data.length ctx) (RunPost self.data.length ctx) _ (ctx, self.start) ?_
    (fun n _ h => h))
  · rintro ⟨r, c⟩ h
    exact h
  · rintro ⟨c, o⟩ hst
    exact Program.run_loop.body.spec _ _ _ _ _ _ _ _ ctx c o hst

/-! ## Programs of a section -/

@[step]
theorem FrameSection.cie_program.spec (self : FrameSection) (cie : Cie) :
    FrameSection.cie_program self cie ⦃ (p : Program) => p.data.length ≤ self.data.length ⦄ := by
  unfold FrameSection.cie_program
  step_auto
  all_goals finish_auto

@[step]
theorem FrameSection.fde_program.spec (self : FrameSection) (cie : Cie) (fde : Fde) :
    FrameSection.fde_program self cie fde ⦃ (p : Program) => p.data.length ≤ self.data.length ⦄ := by
  unfold FrameSection.fde_program
  step_auto
  all_goals finish_auto

/-- **`run_cie`**: whatever context it is given, it leaves one satisfying
`CtxOk self.data.length` (it resets the context first). -/
@[step]
theorem FrameSection.run_cie.spec (self : FrameSection) (cie : Cie) (ctx : UnwindContext) :
    FrameSection.run_cie self cie ctx ⦃ (_ : core.result.Result Unit Error) (ctx' : UnwindContext) =>
      ∀ n, self.data.length ≤ n → CtxOk n ctx' ⦄ := by
  unfold FrameSection.run_cie
  step_auto
  all_goals (try resolve_branches)
  all_goals (intro n hn)
  all_goals first
    | exact (r_post n (by omega) ((ctx1_post n).of_rules rfl rfl rfl rfl)).set_initial_current
    | exact (r_post n (by omega) ((ctx1_post n).of_rules rfl rfl rfl rfl))

/-- **`start_fde`**: as `run_cie`. -/
@[step]
theorem FrameSection.start_fde.spec (self : FrameSection) (cie : Cie) (fde : Fde)
    (ctx : UnwindContext) :
    FrameSection.start_fde self cie fde ctx ⦃ (_ : core.result.Result Unit Error)
      (ctx' : UnwindContext) => ∀ n, self.data.length ≤ n → CtxOk n ctx' ⦄ := by
  unfold FrameSection.start_fde
  step_auto
  all_goals (try resolve_branches)
  all_goals (intro n hn)
  all_goals first
    | exact (r_post n hn).of_rules rfl rfl rfl rfl
    | exact r_post n hn

/-- **`unwind_row`**: total for every section, CIE, FDE, PC and context; on success the
context satisfies `CtxOk self.data.length`: remember-stack depth at most 8, and every
expression range (`Expression`/`ValExpression` register rules, `Expression` CFA rule) of the
current, initial and remembered rows lies inside the section. -/
@[step]
theorem FrameSection.unwind_row.spec (self : FrameSection) (cie : Cie) (fde : Fde)
    (pc : Std.U64) (ctx : UnwindContext) :
    FrameSection.unwind_row self cie fde pc ctx ⦃ (r : core.result.Result Unit Error)
      (ctx' : UnwindContext) =>
      match r with
      | .Ok _ => CtxOk self.data.length ctx'
      | .Err _ => True ⦄ := by
  unfold FrameSection.unwind_row
  step_auto
  all_goals (try resolve_branches)

end ldb_core.ldb_cfi.program
