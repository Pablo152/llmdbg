/-
Proofs about the integer helpers and small state functions of `core/ldb-expr/src/eval.rs`:
`mask` (with its value), `sext`, `negate`, `sdiv`, `srem`, `class`, `signed_for`, `integral`,
`widen`, `same_type`, the shifts, `generic_type`, `push_generic`, `proceed`, `need`, and the
public accessors and constructors of `State`.

L1: each `@[step]` theorem is a total-correctness triple with no precondition.
-/
import Proofs.LdbExpr.Stack

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_expr.eval

/-- `1 << k` in `u64` for `k < 64`. -/
theorem one_shl_u64 (k : Nat) (h : k < 64) : 1 <<< k % U64.size = 2^k := by
  rw [Nat.one_shiftLeft, U64.size, U64.numBits]
  exact Nat.mod_eq_of_lt (Nat.pow_lt_pow_right (by decide) h)

/-- The value of `mask`: the low `size` bytes. -/
def maskN (bits size : Nat) : Nat := if 8 ≤ size then bits else bits % 2^(8*size)

theorem maskN_le (bits size : Nat) : maskN bits size ≤ bits := by
  unfold maskN; split
  · exact le_refl _
  · exact Nat.mod_le _ _

/-- **`mask`**: `bits mod 2^(8·size)` for `size < 8`, all the bits otherwise. -/
@[step]
theorem mask.spec (bits : Std.U64) (size : Std.U8) :
    mask bits size ⦃ (r : Std.U64) => r.val = maskN bits.val size.val ⦄ := by
  unfold mask maskN
  split
  · simp_all
  · have h8 : size.val < 8 := by scalar_tac
    have h1 := one_shl_u64 (size.val * 8) (by omega)
    step*
    all_goals have hn : n.val = size.val * 8 := by rw [n_post, i_post]; simp
    all_goals have hi1 : i1.val = 2^(size.val * 8) := by rw [i1_post, hn, h1]
    · rw [hi1]; simp
    · simp only [show ¬ 8 ≤ size.val by omega, ite_false]
      rw [UScalar.val_and, i2_post, hi1, Nat.mul_comm, Nat.and_two_pow_sub_one_eq_mod]

/-- The generic type of a state: DIE 0, the address size, no encoding. -/
def gty (st : State) : «Type» := { die := 0#u64, size := st.enc.address_size, encoding := 0#u8 }

@[step]
theorem generic_type.spec (st : State) : generic_type st ⦃ (t : «Type») => t = gty st ⦄ := by
  unfold generic_type gty; simp

/-- **`push_generic`**: pushes `bits` masked to the address size, with the generic type. -/
@[step]
theorem push_generic.spec (st : State) (bits : Std.U64) :
    push_generic st bits ⦃ (r : core.result.Result State Error) =>
      match r with
      | .Ok s => st.len.val < 64 ∧ s.len.val = st.len.val + 1 ∧ s.depth = st.depth ∧
          frame s = frame st ∧
          ∃ m : Std.U64, m.val = maskN bits.val st.enc.address_size.val ∧
            stk s = ⟨m, gty st⟩ :: stk st
      | .Err e => e = .StackOverflow ∧ 64 ≤ st.len.val ⦄ := by
  unfold push_generic
  step*
  try subst ty_post
  cases r with
  | Ok s =>
    obtain ⟨h1, h2, h3, h4, h5⟩ := r_post
    exact ⟨h1, h2, h3, h4, i, i_post, h5⟩
  | Err e => exact r_post

@[step]
theorem State.with_value.spec (st : State) (v : Std.U64) :
    State.with_value st v ⦃ (r : core.result.Result State Error) =>
      match r with
      | .Ok s => st.len.val < 64 ∧ s.len.val = st.len.val + 1 ∧ s.depth = st.depth ∧
          frame s = frame st ∧
          ∃ m : Std.U64, m.val = maskN v.val st.enc.address_size.val ∧
            stk s = ⟨m, gty st⟩ :: stk st
      | .Err e => e = .StackOverflow ∧ 64 ≤ st.len.val ⦄ := by
  unfold State.with_value
  step*

@[step]
theorem negate.spec (x : Std.U64) :
    negate x ⦃ (r : Std.U64) => r.val = (2^64 - x.val) % 2^64 ⦄ := by
  unfold negate
  step*
  simp [U64.size, U64.numBits]

theorem negate_ne_zero (x r : Std.U64) (hx : x.val ≠ 0) (h : r.val = (2^64 - x.val) % 2^64) :
    r.val ≠ 0 := by
  have : x.val < 2^64 := by scalar_tac
  rw [h, Nat.mod_eq_of_lt (by omega)]; omega

@[step]
theorem is_negative.spec (x : Std.U64) :
    is_negative x ⦃ (b : Bool) => b = decide (2^63 ≤ x.val) ⦄ := by
  unfold is_negative
  step*

/-- **`sdiv`**: `DivisionByZero` iff the divisor is 0. -/
@[step]
theorem sdiv.spec (a b : Std.U64) :
    sdiv a b ⦃ (r : core.result.Result Std.U64 Error) =>
      match r with
      | .Ok _ => True
      | .Err e => e = .DivisionByZero ∧ b.val = 0 ⦄ := by
  unfold sdiv
  step_auto

/-- **`srem`**: `DivisionByZero` iff the divisor is 0. -/
@[step]
theorem srem.spec (a b : Std.U64) :
    srem a b ⦃ (r : core.result.Result Std.U64 Error) =>
      match r with
      | .Ok _ => True
      | .Err e => e = .DivisionByZero ∧ b.val = 0 ⦄ := by
  unfold srem
  step_auto

@[step]
theorem sext.spec (bits : Std.U64) (size : Std.U8) :
    sext bits size ⦃ (_ : Std.U64) => True ⦄ := by
  unfold sext
  step_auto

@[step]
theorem class.spec (ty : «Type») : «class» ty ⦃ (_ : Class) => True ⦄ := by
  unfold «class»
  split_ifs <;> simp

@[step]
theorem signed_for.spec (ty : «Type») (g : Bool) (code : Std.U8) :
    signed_for ty g code ⦃ NoFuel ⦄ := by
  unfold signed_for
  step* <;> simp

@[step]
theorem integral.spec (v : Value) :
    integral v ⦃ NoFuel ⦄ := by
  unfold integral
  step* <;> simp

@[step]
theorem widen.spec (v : Value) (signed : Bool) :
    widen v signed ⦃ (_ : Std.U64) => True ⦄ := by
  unfold widen
  step_auto

@[step]
theorem same_type.spec (a b : «Type») :
    same_type a b ⦃ (r : Bool) => (r = true ↔ a = b) ⦄ := by
  unfold same_type
  obtain ⟨d1, s1, e1⟩ := a
  obtain ⟨d2, s2, e2⟩ := b
  split_ifs <;> simp_all

@[step]
theorem shift_left.spec (x n w : Std.U64) :
    shift_left x n w ⦃ (r : Std.U64) =>
      r.val = if w.val ≤ n.val ∨ 64 ≤ n.val then 0 else x.val * 2^n.val % 2^64 ⦄ := by
  unfold shift_left
  step_auto

@[step]
theorem shift_right.spec (x n w : Std.U64) :
    shift_right x n w ⦃ (r : Std.U64) =>
      r.val = if w.val ≤ n.val ∨ 64 ≤ n.val then 0 else x.val / 2^n.val ⦄ := by
  unfold shift_right
  step_auto

@[step]
theorem shift_right_arith.spec (x n w : Std.U64) :
    shift_right_arith x n w ⦃ (_ : Std.U64) => True ⦄ := by
  unfold shift_right_arith
  step_auto

/-! ## Constructors, accessors, `proceed`, `need` -/

/-- **`State::new`**: fails exactly on an invalid encoding; the new state satisfies `Inv`, has an
empty stack, call depth 0, step count 0, and no outstanding request. -/
@[step]
theorem State.new.spec (enc : Encoding) (mode : Mode) (load_bias : Std.U64) :
    State.new enc mode load_bias ⦃ (r : core.result.Result State Error) =>
      match r with
      | .Ok s => Inv s ∧ stk s = [] ∧ s.depth.val = 0 ∧ s.steps.val = 0 ∧ s.mode = mode ∧
          s.enc = enc ∧ s.pending = .Nothing ∧ s.pc.val = 0
      | .Err e => e = .BadEncoding ⦄ := by
  unfold State.new
  step*
  simp [Inv, stk]

@[step]
theorem State.location.spec (enc : Encoding) (load_bias : Std.U64) :
    State.location enc load_bias ⦃ (r : core.result.Result State Error) =>
      match r with
      | .Ok s => Inv s ∧ stk s = [] ∧ s.depth.val = 0 ∧ s.steps.val = 0 ∧
          s.mode = .Location ∧ s.enc = enc ∧ s.pending = .Nothing ∧ s.pc.val = 0
      | .Err e => e = .BadEncoding ⦄ := by
  unfold State.location
  step*

@[step]
theorem State.value.spec (enc : Encoding) (load_bias : Std.U64) :
    State.value enc load_bias ⦃ (r : core.result.Result State Error) =>
      match r with
      | .Ok s => Inv s ∧ stk s = [] ∧ s.depth.val = 0 ∧ s.steps.val = 0 ∧
          s.mode = .Value ∧ s.enc = enc ∧ s.pending = .Nothing ∧ s.pc.val = 0
      | .Err e => e = .BadEncoding ⦄ := by
  unfold State.value
  step*

@[step] theorem State.impl.mode.spec (st : State) :
    State.impl.mode st ⦃ (m : Mode) => m = st.mode ⦄ := by simp [State.impl.mode]
@[step] theorem State.encoding.spec (st : State) :
    State.encoding st ⦃ (e : Encoding) => e = st.enc ⦄ := by simp [State.encoding]
@[step] theorem State.impl.pc.spec (st : State) :
    State.impl.pc st ⦃ (x : Std.Usize) => x = st.pc ⦄ := by simp [State.impl.pc]
@[step] theorem State.impl.depth.spec (st : State) :
    State.impl.depth st ⦃ (x : Std.Usize) => x = st.depth ⦄ := by simp [State.impl.depth]
@[step] theorem State.impl.steps.spec (st : State) :
    State.impl.steps st ⦃ (x : Std.U64) => x = st.steps ⦄ := by simp [State.impl.steps]
@[step] theorem State.stack_len.spec (st : State) :
    State.stack_len st ⦃ (x : Std.Usize) => x = st.len ⦄ := by simp [State.stack_len]

@[step]
theorem State.stack_value.spec (st : State) (i : Std.Usize) :
    State.stack_value st i ⦃ (r : Option Value) =>
      st.len.val ≤ 64 → r = (stk st)[i.val]? ⦄ := by
  unfold State.stack_value
  step*
  intro h
  subst_vars
  simp only at r_post
  rw [List.getElem?_eq_none]; rw [stk_length _ h]; omega

/-- **`waiting`**: true iff a request is outstanding. -/
@[step]
theorem State.waiting.spec (st : State) :
    State.waiting st ⦃ (b : Bool) => (b = true ↔ st.pending ≠ .Nothing) ⦄ := by
  unfold State.waiting
  cases h : st.pending <;> simp

@[step]
theorem proceed.spec (st : State) :
    proceed st ⦃ (r : core.result.Result Outcome Error) => r = .Ok (.Continue st) ⦄ := by
  simp [proceed]

@[step]
theorem need.spec (st : State) (p : Pending) (q : Request) :
    need st p q ⦃ (r : core.result.Result Outcome Error) =>
      r = .Ok (.Need { st with pending := p } q) ⦄ := by
  simp [need]

end ldb_core.ldb_expr.eval
