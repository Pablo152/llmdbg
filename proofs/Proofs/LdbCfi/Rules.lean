/-
The invariant of the call-frame interpreter's state (`core/ldb-cfi/src/program.rs`,
namespace `ldb_core.ldb_cfi.program`), and how the state updates of `program.rs` keep it.

`CtxOk n ctx`: the remember-stack depth is at most `MAX_STACK = 8`, and every rule of the
current row, of the initial (CIE) row and of the remembered rows below the depth has its
expression range `(off, len)` inside `[0, n)`: `off + len ≤ n`. The stale rows above the
depth are not constrained (`reset` does not clear them; they are only ever overwritten by
`remember` before `restore_state` can read them).
-/
import Proofs.LdbCfi.Entry

set_option linter.unreachableTactic false
set_option linter.unusedTactic false

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_cfi.program

/-- A register rule whose expression (if any) lies in `[0, n)`. -/
def RegOk (n : Nat) : RegRule → Prop
  | .Expression o l => o.val + l.val ≤ n
  | .ValExpression o l => o.val + l.val ≤ n
  | _ => True

/-- A CFA rule whose expression (if any) lies in `[0, n)`. -/
def CfaOk (n : Nat) : CfaRule → Prop
  | .Expression o l => o.val + l.val ≤ n
  | _ => True

@[simp] theorem RegOk_Unspecified (n : Nat) : RegOk n .Unspecified := trivial
@[simp] theorem RegOk_Undefined (n : Nat) : RegOk n .Undefined := trivial
@[simp] theorem RegOk_SameValue (n : Nat) : RegOk n .SameValue := trivial
@[simp] theorem RegOk_Offset (n : Nat) (x : Std.I64) : RegOk n (.Offset x) := trivial
@[simp] theorem RegOk_ValOffset (n : Nat) (x : Std.I64) : RegOk n (.ValOffset x) := trivial
@[simp] theorem RegOk_Register (n : Nat) (x : Std.U64) : RegOk n (.Register x) := trivial
@[simp] theorem RegOk_Architectural (n : Nat) : RegOk n .Architectural := trivial
@[simp] theorem RegOk_Expression (n : Nat) (o l : Std.Usize) :
    RegOk n (.Expression o l) ↔ o.val + l.val ≤ n := Iff.rfl
@[simp] theorem RegOk_ValExpression (n : Nat) (o l : Std.Usize) :
    RegOk n (.ValExpression o l) ↔ o.val + l.val ≤ n := Iff.rfl
@[simp] theorem CfaOk_Unspecified (n : Nat) : CfaOk n .Unspecified := trivial
@[simp] theorem CfaOk_RegisterOffset (n : Nat) (r : Std.U64) (o : Std.I64) :
    CfaOk n (.RegisterOffset r o) := trivial
@[simp] theorem CfaOk_Expression (n : Nat) (o l : Std.Usize) :
    CfaOk n (.Expression o l) ↔ o.val + l.val ≤ n := Iff.rfl

theorem RegOk.mono {n m : Nat} {r : RegRule} (h : RegOk n r) (hm : n ≤ m) : RegOk m r := by
  cases r <;> simp_all [RegOk] <;> omega

theorem CfaOk.mono {n m : Nat} {r : CfaRule} (h : CfaOk n r) (hm : n ≤ m) : CfaOk m r := by
  cases r <;> simp_all [CfaOk] <;> omega

/-- Every rule of a row lies in `[0, n)`. -/
def RulesOk (n : Nat) (rs : RuleSet) : Prop :=
  CfaOk n rs.cfa ∧ ∀ r ∈ rs.regs.val, RegOk n r

theorem RulesOk.mono {n m : Nat} {rs : RuleSet} (h : RulesOk n rs) (hm : n ≤ m) :
    RulesOk m rs :=
  ⟨h.1.mono hm, fun r hr => (h.2 r hr).mono hm⟩

/-- The interpreter invariant (see the module comment). -/
def CtxOk (n : Nat) (ctx : UnwindContext) : Prop :=
  ctx.depth.val ≤ 8 ∧ RulesOk n ctx.current ∧ RulesOk n ctx.initial ∧
    ∀ rs ∈ ctx.stack.val.take ctx.depth.val, RulesOk n rs

theorem CtxOk.mono {n m : Nat} {ctx : UnwindContext} (h : CtxOk n ctx) (hm : n ≤ m) :
    CtxOk m ctx :=
  ⟨h.1, h.2.1.mono hm, h.2.2.1.mono hm, fun rs hr => (h.2.2.2 rs hr).mono hm⟩

theorem EMPTY_RULES_ok (n : Nat) : RulesOk n EMPTY_RULES := by
  unfold EMPTY_RULES RulesOk
  refine ⟨by simp, ?_⟩
  intro r hr
  simp only [Array.repeat_val, List.mem_replicate] at hr
  rw [hr.2]; simp

/-! ## The state updates of `program.rs` -/

theorem mem_set_of_mem {α : Type} {l : List α} {i : Nat} {x y : α} (h : y ∈ l.set i x) :
    y ∈ l ∨ y = x := by
  rcases List.mem_or_eq_of_mem_set h with h | h
  · exact Or.inl h
  · exact Or.inr h

theorem RulesOk.set_reg {n : Nat} {rs : RuleSet} (h : RulesOk n rs) {r : RegRule}
    (hr : RegOk n r) (i : Std.Usize) : RulesOk n { rs with regs := rs.regs.set i r } := by
  refine ⟨h.1, fun y hy => ?_⟩
  rw [Array.set_val_eq] at hy
  rcases mem_set_of_mem hy with hy | hy
  · exact h.2 y hy
  · rw [hy]; exact hr

theorem CtxOk.set_reg {n : Nat} {ctx : UnwindContext} (h : CtxOk n ctx) {r : RegRule}
    (hr : RegOk n r) (i : Std.Usize) :
    CtxOk n { ctx with current := { ctx.current with regs := ctx.current.regs.set i r } } :=
  ⟨h.1, h.2.1.set_reg hr i, h.2.2.1, h.2.2.2⟩

theorem CtxOk.set_cfa {n : Nat} {ctx : UnwindContext} (h : CtxOk n ctx) {c : CfaRule}
    (hc : CfaOk n c) : CtxOk n { ctx with current := { ctx.current with cfa := c } } :=
  ⟨h.1, ⟨hc, h.2.1.2⟩, h.2.2.1, h.2.2.2⟩

theorem CtxOk.set_current {n : Nat} {ctx : UnwindContext} (h : CtxOk n ctx) {rs : RuleSet}
    (hc : RulesOk n rs) : CtxOk n { ctx with current := rs } :=
  ⟨h.1, hc, h.2.2.1, h.2.2.2⟩

theorem CtxOk.set_initial_current {n : Nat} {ctx : UnwindContext} (h : CtxOk n ctx) :
    CtxOk n { ctx with initial := ctx.current } :=
  ⟨h.1, h.2.1, h.2.1, h.2.2.2⟩

/-- Changing `location`, `end` or `args_size` keeps the invariant (it does not mention them). -/
theorem CtxOk.of_rules {n : Nat} {ctx ctx' : UnwindContext} (h : CtxOk n ctx)
    (h1 : ctx'.depth = ctx.depth) (h2 : ctx'.current = ctx.current)
    (h3 : ctx'.initial = ctx.initial) (h4 : ctx'.stack = ctx.stack) : CtxOk n ctx' := by
  unfold CtxOk at *; rw [h1, h2, h3, h4]; exact h

/-- `remember`: push the current row. -/
theorem CtxOk.push {n : Nat} {ctx : UnwindContext} (h : CtxOk n ctx) (hd : ctx.depth.val < 8)
    (d : Std.Usize) (hdv : d.val = ctx.depth.val + 1) :
    CtxOk n { ctx with stack := ctx.stack.set ctx.depth ctx.current, depth := d } := by
  refine ⟨by simp only; omega, h.2.1, h.2.2.1, fun rs hrs => ?_⟩
  simp only [Array.set_val_eq, hdv] at hrs
  have hlen : ctx.depth.val < ctx.stack.val.length := by simp; omega
  rw [List.take_add_one, List.getElem?_set_self hlen, List.take_set_of_le (le_refl _)] at hrs
  rcases List.mem_append.mp hrs with hrs | hrs
  · exact h.2.2.2 rs hrs
  · simp at hrs; rw [hrs]; exact h.2.1

/-- `restore_state`: pop a row. -/
theorem CtxOk.pop {n : Nat} {ctx : UnwindContext} (h : CtxOk n ctx) (d : Std.Usize)
    (hd : d.val + 1 = ctx.depth.val) (hl : d.val < ctx.stack.val.length) :
    CtxOk n { ctx with current := ctx.stack.val[d.val], depth := d } := by
  have h1 := h.1
  refine ⟨by simp only; omega, ?_, h.2.2.1, fun rs hrs => ?_⟩
  · apply h.2.2.2
    rw [← hd]
    have hm := List.getElem_mem (l := ctx.stack.val.take (d.val + 1)) (n := d.val)
      (by simp; omega)
    simpa [List.getElem_take] using hm
  · apply h.2.2.2
    simp only at hrs
    exact (List.take_subset_take_left _ (by omega)) hrs

/-- `reset`: any context with depth 0 and empty current and initial rows. -/
theorem CtxOk.of_reset (n : Nat) (ctx : UnwindContext) (h1 : ctx.depth.val = 0)
    (h2 : ctx.current = EMPTY_RULES) (h3 : ctx.initial = EMPTY_RULES) : CtxOk n ctx :=
  ⟨by omega, h2 ▸ EMPTY_RULES_ok n, h3 ▸ EMPTY_RULES_ok n, by simp [h1]⟩

end ldb_core.ldb_cfi.program
