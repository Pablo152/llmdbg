/-
Functional correctness (L3, first slice) of the evaluator's pure stack, arithmetic and
comparison operations on generic values, against a small Lean specification: `lit`/`const*`,
`dup`, `drop`, `over`, `pick`, `swap`, `rot`, `neg`, `not`, `plus_uconst`, `and`, `or`,
`xor`, `plus`, `minus`, `mul`, `shl`, `shr`, `eq`, `ne`, `lt`, `gt`, `le`, `ge`. Not covered:
`shra`, `abs`, `div`, `mod` (signed arithmetic beyond comparisons) and typed values.
Comparisons compare the signed values (`sgn`), as the evaluator does for the generic type.

The specification works on the stack as a list of naturals, top first. Generic values (the
type of DIE 0, of the address size `a`) are integers of `W a` bits: `W a = 8·a` for `a < 8`,
`64` otherwise (`mask` keeps the low `a` bytes, all 64 bits from 8 bytes on). `spec a op l`
is the stack after `op`, or `none` when the operation fails (too few values, or a push onto
a full stack of 64).

`exec_spec`: on a state whose stack holds only generic values of the state's address size
(`Generic`) and has at most 64 entries, `exec` of a pure operation returns `Continue s`
with `s` differing from the input only in its stack, the stack still generic, and its values
equal to `spec`; or an error exactly when `spec` gives `none`.
-/
import Proofs.LdbExpr.Total

open Aeneas Aeneas.Std Result

namespace ldb_core.ldb_expr.eval

open op

/-! ## The specification -/

/-- Width in bits of a generic value for address size `a`. -/
def W (a : Nat) : Nat := if 8 ≤ a then 64 else 8 * a

/-- The binary arithmetic operations on generic values of `w` bits: `x` is the second entry,
`y` the top. -/
def binSpec (w : Nat) : Bin → Nat → Nat → Nat
  | .And, x, y => x &&& y
  | .Or, x, y => x ||| y
  | .Xor, x, y => x ^^^ y
  | .Plus, x, y => (x + y) % 2^w
  | .Minus, x, y => (x + 2^w - y) % 2^w
  | .Mul, x, y => x * y % 2^w
  | .Shl, x, y => if w ≤ y then 0 else x * 2^y % 2^w
  | .Shr, x, y => if w ≤ y then 0 else x / 2^y
  | _, _, _ => 0

/-- The unary arithmetic operations on generic values of `w` bits. -/
def unSpec (w : Nat) : Un → Nat → Nat
  | .Neg, x => (2^w - x) % 2^w
  | .Not, x => 2^w - 1 - x
  | .PlusUconst c, x => (x + c.val) % 2^w
  | .Abs, x => x

/-- The comparisons, on the signed values. -/
def cmpSpec : Cmp → Int → Int → Bool
  | .Eq, p, q => decide (p = q)
  | .Ne, p, q => decide (p ≠ q)
  | .Lt, p, q => decide (p < q)
  | .Gt, p, q => decide (p > q)
  | .Le, p, q => decide (p ≤ q)
  | .Ge, p, q => decide (p ≥ q)

/-- The signed value of a `w`-bit generic value (DWARF treats generic values as signed in
comparisons). -/
def sgn (w x : Nat) : Int := if 0 < w ∧ 2^(w-1) ≤ x then (x : Int) - 2^w else x

/-- The result of a comparison: 1 or 0, as a generic value. -/
def cmpRes (w : Nat) (c : Cmp) (x y : Nat) : Nat :=
  (if cmpSpec c (sgn w x) (sgn w y) then 1 else 0) % 2^w

/-- The stack after a pure operation, top first; `none` if it fails. -/
def spec (a : Nat) : Op → List Nat → Option (List Nat)
  | .Const c, l => if l.length < 64 then some (c.val % 2^(W a) :: l) else none
  | .Dup, x :: l => if l.length + 1 < 64 then some (x :: x :: l) else none
  | .Drop, _ :: l => some l
  | .Over, x :: y :: l => if l.length + 2 < 64 then some (y :: x :: y :: l) else none
  | .Pick i, l =>
    match l[i.val]? with
    | some x => if l.length < 64 then some (x :: l) else none
    | none => none
  | .Swap, x :: y :: l => some (y :: x :: l)
  | .Rot, x :: y :: z :: l => some (y :: z :: x :: l)
  | .Neg, x :: l => some (unSpec (W a) .Neg x :: l)
  | .Not, x :: l => some (unSpec (W a) .Not x :: l)
  | .PlusUconst c, x :: l => some (unSpec (W a) (.PlusUconst c) x :: l)
  | .And, y :: x :: l => some (binSpec (W a) .And x y :: l)
  | .Or, y :: x :: l => some (binSpec (W a) .Or x y :: l)
  | .Xor, y :: x :: l => some (binSpec (W a) .Xor x y :: l)
  | .Plus, y :: x :: l => some (binSpec (W a) .Plus x y :: l)
  | .Minus, y :: x :: l => some (binSpec (W a) .Minus x y :: l)
  | .Mul, y :: x :: l => some (binSpec (W a) .Mul x y :: l)
  | .Shl, y :: x :: l => some (binSpec (W a) .Shl x y :: l)
  | .Shr, y :: x :: l => some (binSpec (W a) .Shr x y :: l)
  | .Eq, y :: x :: l => some (cmpRes (W a) .Eq x y :: l)
  | .Ne, y :: x :: l => some (cmpRes (W a) .Ne x y :: l)
  | .Lt, y :: x :: l => some (cmpRes (W a) .Lt x y :: l)
  | .Gt, y :: x :: l => some (cmpRes (W a) .Gt x y :: l)
  | .Le, y :: x :: l => some (cmpRes (W a) .Le x y :: l)
  | .Ge, y :: x :: l => some (cmpRes (W a) .Ge x y :: l)
  | _, _ => none

/-- The operations `spec` covers. -/
def IsPure : Op → Prop
  | .Const _ | .Dup | .Drop | .Over | .Pick _ | .Swap | .Rot => True
  | .Neg | .Not | .PlusUconst _ => True
  | .And | .Or | .Xor | .Plus | .Minus | .Mul | .Shl | .Shr => True
  | .Eq | .Ne | .Lt | .Gt | .Le | .Ge => True
  | _ => False

/-! ## Relating states to the specification -/

/-- The values on the stack, top first. -/
def vals (s : State) : List Nat := (stk s).map (fun v => v.bits.val)

/-- Every value in `l` has type `t` and fits in `w` bits. -/
def GenericL (t : «Type») (w : Nat) (l : List Value) : Prop :=
  ∀ v ∈ l, v.ty = t ∧ v.bits.val < 2^w

/-- The stack of `s` holds only generic values of its address size. -/
def Generic (s : State) : Prop := GenericL (gty s) (W s.enc.address_size.val) (stk s)

/-- What `exec` returns for a pure operation, given the specified stack `res`. -/
def ExecPost (st : State) (res : Option (List Nat)) (r : core.result.Result Outcome Error) :
    Prop :=
  match res with
  | some l => ∃ s, r = .Ok (.Continue s) ∧ frame s = frame st ∧
      GenericL (gty st) (W st.enc.address_size.val) (stk s) ∧ vals s = l
  | none => ∃ e, r = .Err e

/-! ## Equation forms of the stack primitives -/

theorem ok_post' {α : Type} {m : Result α} {p : α → Prop} (h : m ⦃ p ⦄) :
    ∃ x, m = ok x ∧ p x := exists_ok_of_spec h

theorem peek_ok (st : State) (i : Std.Usize) (v : Value) (h : st.len.val ≤ 64)
    (hv : (stk st)[i.val]? = some v) : peek st i = ok (.Ok v) := by
  obtain ⟨x, hx, hp⟩ := ok_post' (peek.spec st i)
  rw [hx]
  cases x with
  | Ok w => rw [hv] at hp; simp_all
  | Err e =>
    have := (List.getElem?_eq_some_iff.mp hv).1
    rw [stk_length _ h] at this
    simp at hp; omega

theorem peek_none (st : State) (i : Std.Usize) (h : st.len.val ≤ 64)
    (hv : (stk st)[i.val]? = none) : peek st i = ok (.Err .StackUnderflow) := by
  obtain ⟨x, hx, hp⟩ := ok_post' (peek.spec st i)
  rw [hx]
  cases x with
  | Ok w => simp_all
  | Err e => simp_all

theorem push_ok (st : State) (v : Value) (h : st.len.val < 64) :
    ∃ s, push st v = ok (.Ok s) ∧ s.len.val = st.len.val + 1 ∧ frame s = frame st ∧
      stk s = v :: stk st := by
  obtain ⟨x, hx, hp⟩ := ok_post' (push.spec st v)
  cases x with
  | Ok s => exact ⟨s, hx, hp.2.1, hp.2.2.2.1, hp.2.2.2.2⟩
  | Err e => simp at hp; omega

theorem push_full (st : State) (v : Value) (h : 64 ≤ st.len.val) :
    push st v = ok (.Err .StackOverflow) := push_overflow st v h

theorem pop_ok (st : State) (v : Value) (l : List Value) (h : st.len.val ≤ 64)
    (hs : stk st = v :: l) :
    ∃ s, pop st = ok (.Ok (s, v)) ∧ s.len.val = st.len.val - 1 ∧ frame s = frame st ∧
      stk s = l := by
  obtain ⟨x, hx, hp⟩ := ok_post' (pop.spec st)
  cases x with
  | Ok p =>
    obtain ⟨s, w⟩ := p
    obtain ⟨_, _, h3, _, h5, h6⟩ := hp
    rw [hs] at h6
    simp only [List.cons.injEq] at h6
    obtain ⟨rfl, h6⟩ := h6
    exact ⟨s, hx, h3, h5, h6.symm⟩
  | Err e =>
    have := stk_length st h
    rw [hs] at this
    simp at hp this; omega

theorem pop_nil (st : State) (h : st.len.val ≤ 64) (hs : stk st = []) :
    ∃ e, pop st = ok (.Err e) := by
  obtain ⟨x, hx, hp⟩ := ok_post' (pop.spec st)
  cases x with
  | Ok p =>
    obtain ⟨s, w⟩ := p
    have := stk_length st h
    rw [hs] at this
    simp at hp this; omega
  | Err e => exact ⟨e, hx⟩

theorem poke_ok (st : State) (i : Std.Usize) (v : Value) (h : st.len.val ≤ 64)
    (hi : i.val < st.len.val) :
    ∃ s, poke st i v = ok (.Ok s) ∧ s.len = st.len ∧ frame s = frame st ∧
      stk s = (stk st).set i.val v := by
  obtain ⟨x, hx, hp⟩ := ok_post' (poke.spec st i v)
  cases x with
  | Ok s => exact ⟨s, hx, hp.2.2.1, hp.2.2.2.2.1, hp.2.2.2.2.2⟩
  | Err e => simp at hp; omega

/-! ## Simplification of `?` -/

@[simp] theorem branch_ok {T E : Type} (v : T) :
    core.result.Result.Insts.CoreOpsTry.branch (core.result.Result.Ok v : core.result.Result T E)
      = ok (.Continue v) := rfl
@[simp] theorem branch_err {T E : Type} (e : E) :
    core.result.Result.Insts.CoreOpsTry.branch (core.result.Result.Err e : core.result.Result T E)
      = ok (.Break (.Err e)) := rfl
@[simp] theorem from_residual_same {T E : Type} (e : E) :
    core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual T
      (core.convert.FromSame E) (.Err e) = ok (.Err e) := by
  simp [core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual]
@[simp] theorem proceed_eq (st : State) : proceed st = ok (.Ok (.Continue st)) := rfl

/-! ## Generic stacks -/

theorem GenericL.cons {t : «Type»} {w : Nat} {v : Value} {l : List Value}
    (hv : v.ty = t ∧ v.bits.val < 2^w) (h : GenericL t w l) : GenericL t w (v :: l) := by
  intro x hx
  rcases List.mem_cons.mp hx with rfl | hx
  · exact hv
  · exact h x hx

theorem GenericL.of_cons {t : «Type»} {w : Nat} {v : Value} {l : List Value}
    (h : GenericL t w (v :: l)) : (v.ty = t ∧ v.bits.val < 2^w) ∧ GenericL t w l :=
  ⟨h v (by simp), fun x hx => h x (by simp [hx])⟩

theorem GenericL.set {t : «Type»} {w : Nat} {l : List Value} (i : Nat) {v : Value}
    (h : GenericL t w l) (hv : v.ty = t ∧ v.bits.val < 2^w) : GenericL t w (l.set i v) := by
  intro x hx
  rcases List.mem_or_eq_of_mem_set hx with hx | rfl
  · exact h x hx
  · exact hv

set_option linter.unusedSimpArgs false

theorem vals_length (st : State) (h : st.len.val ≤ 64) : (vals st).length = st.len.val := by
  simp [vals, stk_length st h]

/-! ## The stack operations -/

theorem exec_const (expr : Slice Std.U8) (st : State) (code : Std.U8) (c : Std.U64)
    (hl : st.len.val ≤ 64) (hG : Generic st) :
    ∃ r, exec expr st code (.Const c) = ok r ∧
      ExecPost st (spec st.enc.address_size.val (.Const c) (vals st)) r := by
  obtain ⟨x, hx, hp⟩ := ok_post' (push_generic.spec st c)
  have hlen := vals_length st hl
  cases x with
  | Ok s =>
    obtain ⟨h1, _, _, h4, m, hm, h5⟩ := hp
    refine ⟨_, by simp only [exec, hx, branch_ok, branch_err, from_residual_same, Std.bind_ok, proceed_eq]; rfl, ?_⟩
    simp only [ExecPost, spec, hlen, h1, ite_true]
    refine ⟨s, rfl, h4, ?_, ?_⟩
    · rw [h5]
      refine GenericL.cons ⟨rfl, ?_⟩ hG
      rw [hm]; unfold maskN W; split <;> [scalar_tac; exact Nat.mod_lt _ (by positivity)]
    · simp only [vals, h5, List.map_cons, hm]
      congr 1
      unfold maskN W; split
      · rw [Nat.mod_eq_of_lt (by scalar_tac)]
      · rfl
  | Err e =>
    obtain ⟨rfl, h1⟩ := hp
    refine ⟨_, by simp only [exec, hx, branch_ok, branch_err, from_residual_same, Std.bind_ok, proceed_eq]; rfl, ?_⟩
    simp [ExecPost, spec, hlen, show ¬ st.len.val < 64 by omega]

theorem exec_dup (expr : Slice Std.U8) (st : State) (code : Std.U8)
    (hl : st.len.val ≤ 64) (hG : Generic st) :
    ∃ r, exec expr st code .Dup = ok r ∧
      ExecPost st (spec st.enc.address_size.val .Dup (vals st)) r := by
  have hlen := stk_length st hl
  rcases hs : stk st with _ | ⟨v, l⟩
  · refine ⟨_, by simp only [exec, peek_none st 0#usize hl (by simp [hs]), branch_err, from_residual_same, Std.bind_ok]; rfl, ?_⟩
    simp [ExecPost, spec, vals, hs]
  · rw [hs] at hlen
    have hv : (stk st)[(0#usize).val]? = some v := by simp [hs]
    by_cases hfull : st.len.val < 64
    · obtain ⟨s, hp, _, h2, h3⟩ := push_ok st v hfull
      refine ⟨_, by simp only [exec, peek_ok st _ v hl hv, hp, branch_ok, branch_err, from_residual_same, Std.bind_ok, proceed_eq]; rfl, ?_⟩
      simp only [ExecPost, spec, vals, hs, List.map_cons]
      simp only [List.length_map, show l.length + 1 < 64 by simp at hlen; omega, ite_true]
      refine ⟨s, rfl, h2, ?_, by simp [h3, hs]⟩
      have hG' : GenericL (gty st) (W st.enc.address_size.val) (v :: l) :=
        by have := hG; unfold Generic at this; rwa [hs] at this
      rw [h3, hs]
      exact GenericL.cons hG'.of_cons.1 hG'
    · refine ⟨_, by simp only [exec, peek_ok st _ v hl hv, push_full st v (by omega), branch_ok, branch_err, from_residual_same, Std.bind_ok, proceed_eq]; rfl, ?_⟩
      simp only [ExecPost, spec, vals, hs, List.map_cons]
      simp only [List.length_map, show ¬ l.length + 1 < 64 by simp at hlen; omega, ite_false]
      exact ⟨_, rfl⟩

theorem exec_drop (expr : Slice Std.U8) (st : State) (code : Std.U8)
    (hl : st.len.val ≤ 64) (hG : Generic st) :
    ∃ r, exec expr st code .Drop = ok r ∧
      ExecPost st (spec st.enc.address_size.val .Drop (vals st)) r := by
  rcases hs : stk st with _ | ⟨v, l⟩
  · obtain ⟨e, he⟩ := pop_nil st hl hs
    refine ⟨_, by simp only [exec, he, branch_ok, branch_err, from_residual_same, Std.bind_ok, proceed_eq]; rfl, ?_⟩
    simp [ExecPost, spec, vals, hs]
  · obtain ⟨s, hp, _, h2, h3⟩ := pop_ok st v l hl hs
    refine ⟨_, by simp only [exec, hp, branch_ok, branch_err, from_residual_same, Std.bind_ok, proceed_eq]; rfl, ?_⟩
    simp only [ExecPost, spec, vals, hs, List.map_cons]
    have hG' : GenericL (gty st) (W st.enc.address_size.val) (v :: l) :=
        by have := hG; unfold Generic at this; rwa [hs] at this
    exact ⟨s, rfl, h2, h3 ▸ hG'.of_cons.2, by simp [h3]⟩

theorem genOf {st : State} {L : List Value} (hG : Generic st) (hs : stk st = L) :
    GenericL (gty st) (W st.enc.address_size.val) L := by
  unfold Generic at hG; rwa [hs] at hG

theorem exec_over (expr : Slice Std.U8) (st : State) (code : Std.U8)
    (hl : st.len.val ≤ 64) (hG : Generic st) :
    ∃ r, exec expr st code .Over = ok r ∧
      ExecPost st (spec st.enc.address_size.val .Over (vals st)) r := by
  have hlen := stk_length st hl
  rcases hs : stk st with _ | ⟨x, _ | ⟨y, l⟩⟩
  · refine ⟨_, by simp only [exec, peek_none st 1#usize hl (by simp [hs]), branch_err,
      from_residual_same, Std.bind_ok]; rfl, ?_⟩
    simp [ExecPost, spec, vals, hs]
  · refine ⟨_, by simp only [exec, peek_none st 1#usize hl (by simp [hs]), branch_err,
      from_residual_same, Std.bind_ok]; rfl, ?_⟩
    simp [ExecPost, spec, vals, hs]
  · rw [hs] at hlen
    have hv : (stk st)[(1#usize).val]? = some y := by simp [hs]
    have hG' := genOf hG hs
    by_cases hfull : st.len.val < 64
    · obtain ⟨s, hp, _, h2, h3⟩ := push_ok st y hfull
      refine ⟨_, by simp only [exec, peek_ok st _ y hl hv, hp, branch_ok, Std.bind_ok,
        proceed_eq]; rfl, ?_⟩
      simp only [ExecPost, spec, vals, hs, List.map_cons]
      simp only [List.length_map, show l.length + 2 < 64 by simp at hlen; omega, ite_true]
      refine ⟨s, rfl, h2, ?_, by simp [h3, hs]⟩
      rw [h3, hs]
      exact GenericL.cons hG'.of_cons.2.of_cons.1 hG'
    · refine ⟨_, by simp only [exec, peek_ok st _ y hl hv, push_full st y (by omega), branch_ok,
        branch_err, from_residual_same, Std.bind_ok]; rfl, ?_⟩
      simp only [ExecPost, spec, vals, hs, List.map_cons]
      simp only [List.length_map, show ¬ l.length + 2 < 64 by simp at hlen; omega, ite_false]
      exact ⟨_, rfl⟩

theorem exec_pick (expr : Slice Std.U8) (st : State) (code : Std.U8) (i : Std.U8)
    (hl : st.len.val ≤ 64) (hG : Generic st) :
    ∃ r, exec expr st code (.Pick i) = ok r ∧
      ExecPost st (spec st.enc.address_size.val (.Pick i) (vals st)) r := by
  have hlen := stk_length st hl
  have hi : (UScalar.cast .Usize i).val = i.val := by simp
  have hcast : (lift (UScalar.cast .Usize i) : Result Std.Usize) = ok (UScalar.cast .Usize i) :=
    rfl
  rcases hv : (stk st)[i.val]? with _ | v
  · refine ⟨_, by simp only [exec, hcast, peek_none st _ hl (by rw [hi]; exact hv), branch_err,
      from_residual_same, Std.bind_ok]; rfl, ?_⟩
    simp [ExecPost, spec, vals, hv]
  · have hv' : (stk st)[(UScalar.cast .Usize i : Std.Usize).val]? = some v := by rw [hi]; exact hv
    have hG' := hG
    unfold Generic at hG'
    have hmem : v ∈ stk st := List.mem_of_getElem? hv
    by_cases hfull : st.len.val < 64
    · obtain ⟨s, hp, _, h2, h3⟩ := push_ok st v hfull
      refine ⟨_, by simp only [exec, hcast, peek_ok st _ v hl hv', hp, branch_ok, Std.bind_ok,
        proceed_eq]; rfl, ?_⟩
      simp only [ExecPost, spec, vals, List.getElem?_map, hv, Option.map_some,
        List.length_map, hlen, hfull, ite_true]
      refine ⟨s, rfl, h2, ?_, by simp [h3, vals]⟩
      rw [h3]
      exact GenericL.cons (hG' v hmem) hG'
    · refine ⟨_, by simp only [exec, hcast, peek_ok st _ v hl hv', push_full st v (by omega),
        branch_ok, branch_err, from_residual_same, Std.bind_ok]; rfl, ?_⟩
      simp only [ExecPost, spec, vals, List.getElem?_map, hv, Option.map_some,
        List.length_map, hlen, hfull, ite_false]
      exact ⟨_, rfl⟩

theorem exec_swap (expr : Slice Std.U8) (st : State) (code : Std.U8)
    (hl : st.len.val ≤ 64) (hG : Generic st) :
    ∃ r, exec expr st code .Swap = ok r ∧
      ExecPost st (spec st.enc.address_size.val .Swap (vals st)) r := by
  have hlen := stk_length st hl
  rcases hs : stk st with _ | ⟨x, _ | ⟨y, l⟩⟩
  · refine ⟨_, by simp only [exec, peek_none st 0#usize hl (by simp [hs]), branch_err,
      from_residual_same, Std.bind_ok]; rfl, ?_⟩
    simp [ExecPost, spec, vals, hs]
  · refine ⟨_, by simp only [exec, peek_ok st 0#usize x hl (by simp [hs]),
      peek_none st 1#usize hl (by simp [hs]), branch_ok, branch_err,
      from_residual_same, Std.bind_ok]; rfl, ?_⟩
    simp [ExecPost, spec, vals, hs]
  · rw [hs] at hlen
    simp at hlen
    have hG' := genOf hG hs
    obtain ⟨s1, hp1, h11, h12, h13⟩ := poke_ok st 0#usize y hl (by simp; omega)
    obtain ⟨s2, hp2, h21, h22, h23⟩ := poke_ok s1 1#usize x (by rw [h11]; exact hl)
      (by rw [h11]; simp; omega)
    refine ⟨_, by simp only [exec, peek_ok st 0#usize x hl (by simp [hs]),
      peek_ok st 1#usize y hl (by simp [hs]), hp1, hp2, branch_ok, Std.bind_ok, proceed_eq]; rfl, ?_⟩
    have hst : stk s2 = y :: x :: l := by rw [h23, h13, hs]; simp
    simp only [ExecPost, spec, vals, hs, List.map_cons]
    refine ⟨s2, rfl, h22.trans h12, ?_, by simp [hst]⟩
    rw [hst]
    exact GenericL.cons hG'.of_cons.2.of_cons.1
      (GenericL.cons hG'.of_cons.1 hG'.of_cons.2.of_cons.2)

theorem exec_rot (expr : Slice Std.U8) (st : State) (code : Std.U8)
    (hl : st.len.val ≤ 64) (hG : Generic st) :
    ∃ r, exec expr st code .Rot = ok r ∧
      ExecPost st (spec st.enc.address_size.val .Rot (vals st)) r := by
  have hlen := stk_length st hl
  rcases hs : stk st with _ | ⟨x, _ | ⟨y, _ | ⟨z, l⟩⟩⟩
  · refine ⟨_, by simp only [exec, peek_none st 0#usize hl (by simp [hs]), branch_err,
      from_residual_same, Std.bind_ok]; rfl, ?_⟩
    simp [ExecPost, spec, vals, hs]
  · refine ⟨_, by simp only [exec, peek_ok st 0#usize x hl (by simp [hs]),
      peek_none st 1#usize hl (by simp [hs]), branch_ok, branch_err,
      from_residual_same, Std.bind_ok]; rfl, ?_⟩
    simp [ExecPost, spec, vals, hs]
  · refine ⟨_, by simp only [exec, peek_ok st 0#usize x hl (by simp [hs]),
      peek_ok st 1#usize y hl (by simp [hs]), peek_none st 2#usize hl (by simp [hs]),
      branch_ok, branch_err, from_residual_same, Std.bind_ok]; rfl, ?_⟩
    simp [ExecPost, spec, vals, hs]
  · rw [hs] at hlen
    simp at hlen
    have hG' := genOf hG hs
    obtain ⟨s1, hp1, h11, h12, h13⟩ := poke_ok st 0#usize y hl (by simp; omega)
    obtain ⟨s2, hp2, h21, h22, h23⟩ := poke_ok s1 1#usize z (by rw [h11]; exact hl)
      (by rw [h11]; simp; omega)
    obtain ⟨s3, hp3, h31, h32, h33⟩ := poke_ok s2 2#usize x (by rw [h21, h11]; exact hl)
      (by rw [h21, h11]; simp; omega)
    refine ⟨_, by simp only [exec, peek_ok st 0#usize x hl (by simp [hs]),
      peek_ok st 1#usize y hl (by simp [hs]), peek_ok st 2#usize z hl (by simp [hs]),
      hp1, hp2, hp3, branch_ok, Std.bind_ok, proceed_eq]; rfl, ?_⟩
    have hst : stk s3 = y :: z :: x :: l := by rw [h33, h23, h13, hs]; simp
    simp only [ExecPost, spec, vals, hs, List.map_cons]
    refine ⟨s3, rfl, h32.trans (h22.trans h12), ?_, by simp [hst]⟩
    rw [hst]
    have g := hG'.of_cons
    have g2 := g.2.of_cons
    have g3 := g2.2.of_cons
    exact GenericL.cons g2.1 (GenericL.cons g3.1 (GenericL.cons g.1 g3.2))

/-! ## Arithmetic -/

/-- The operations `binSpec` covers (not `Div`, `Mod`, `Shra`, which treat generic values as
signed). -/
def IsArith : Bin → Prop
  | .Div | .Mod | .Shra => False
  | _ => True

theorem W_le (a : Nat) : W a ≤ 64 := by unfold W; split <;> omega

theorem two_pow_W_dvd (a : Nat) : 2^(W a) ∣ 2^64 := Nat.pow_dvd_pow 2 (W_le a)

theorem mod64_modW (a x : Nat) : x % 2^64 % 2^(W a) = x % 2^(W a) :=
  Nat.mod_mod_of_dvd x (two_pow_W_dvd a)

theorem binSpec_lt (w : Nat) (op : Bin) (x y : Nat) (hx : x < 2^w) (hy : y < 2^w) :
    binSpec w op x y < 2^w := by
  cases op <;> simp only [binSpec]
  · exact lt_of_le_of_lt Nat.and_le_left hx
  · exact Nat.or_lt_two_pow hx hy
  · exact Nat.xor_lt_two_pow hx hy
  all_goals (try split) <;> first
    | positivity
    | exact Nat.mod_lt _ (by positivity)
    | exact lt_of_le_of_lt (Nat.div_le_self _ _) hx

theorem class_generic (t : «Type») (h : t.encoding = 0#u8) : «class» t = ok .Generic := by
  unfold «class»; simp [h]

theorem signed_for_generic (t : «Type») (g : Bool) (c : Std.U8) (h : t.encoding = 0#u8) :
    signed_for t g c = ok (.Ok g) := by
  unfold signed_for; simp [class_generic t h]

theorem width_cond (a n : Nat) : (8 * a ≤ n ∨ 64 ≤ n) ↔ W a ≤ n := by
  unfold W; split <;> omega

theorem U64_size_eq : UScalar.size .U64 = 2^64 := by simp [UScalar.size, U64.size, U64.numBits]

theorem sub_mod_W (a x y : Nat) (hy : y ≤ 2^(W a)) :
    (x + (2^64 - y)) % 2^(W a) = (x + 2^(W a) - y) % 2^(W a) := by
  have hp : 2^64 = 2^(W a) * 2^(64 - W a) := by
    rw [← Nat.pow_add, Nat.add_sub_cancel' (W_le a)]
  have h1 : 1 ≤ 2^(64 - W a) := Nat.one_le_two_pow
  have h2 : 2^(W a) * (2^(64 - W a) - 1) = 2^64 - 2^(W a) := by
    rw [Nat.mul_sub_one, ← hp]
  have h3 : 2^(W a) ≤ 2^64 := Nat.pow_le_pow_right (by decide) (W_le a)
  have : x + (2^64 - y) = (x + 2^(W a) - y) + 2^(W a) * (2^(64 - W a) - 1) := by
    rw [h2]; omega
  rw [this, Nat.add_mul_mod_self_left]

theorem arith_generic (code : Std.U8) (op : Bin) (hop : IsArith op) (a b : Value)
    (h0 : a.ty.encoding = 0#u8) (ha : a.bits.val < 2^(W a.ty.size.val))
    (hb : b.bits.val < 2^(W a.ty.size.val)) :
    arith code op a b ⦃ (r : core.result.Result Std.U64 Error) =>
      ∃ v, r = .Ok v ∧ v.val % 2^(W a.ty.size.val) =
        binSpec (W a.ty.size.val) op a.bits.val b.bits.val ⦄ := by
  have hW := W_le a.ty.size.val
  cases op <;> simp only [IsArith] at hop <;> unfold arith <;>
    simp only [signed_for_generic _ _ _ h0, branch_ok, Std.bind_ok] <;> step* <;>
    simp only [binSpec, core.result.Result.Ok.injEq, exists_eq_left']
  · rw [i1_post, UScalar.val_and, Nat.mod_eq_of_lt (lt_of_le_of_lt Nat.and_le_left ha)]
  · rw [i1_post, UScalar.val_or, Nat.mod_eq_of_lt (Nat.or_lt_two_pow ha hb)]
  · rw [i1_post, UScalar.val_xor, Nat.mod_eq_of_lt (Nat.xor_lt_two_pow ha hb)]
  · rw [i1_post, core.num.U64.wrapping_add_val_eq, U64_size_eq, mod64_modW]
  · rw [i1_post, core.num.U64.wrapping_sub_val_eq, U64_size_eq, mod64_modW, sub_mod_W _ _ _ hb.le]
  · rw [i1_post, core.num.U64.wrapping_mul_val_eq, U64_size_eq, mod64_modW]
  · have hw : width.val = 8 * a.ty.size.val := by rw [width_post, i_post]; simp; omega
    rw [i1_post, hw]
    by_cases hc : W a.ty.size.val ≤ b.bits.val
    · simp [(width_cond _ _).mpr hc, hc]
    · simp only [show ¬ (8 * a.ty.size.val ≤ b.bits.val ∨ 64 ≤ b.bits.val) from
        fun h => hc ((width_cond _ _).mp h), hc, ite_false, mod64_modW]
  · have hw : width.val = 8 * a.ty.size.val := by rw [width_post, i_post]; simp; omega
    rw [i1_post, hw]
    by_cases hc : W a.ty.size.val ≤ b.bits.val
    · simp [(width_cond _ _).mpr hc, hc]
    · simp only [show ¬ (8 * a.ty.size.val ≤ b.bits.val ∨ 64 ≤ b.bits.val) from
        fun h => hc ((width_cond _ _).mp h), hc, ite_false]
      exact Nat.mod_eq_of_lt (lt_of_le_of_lt (Nat.div_le_self _ _) ha)

theorem not_val (x : Std.U64) : (~~~x).val = 2^64 - 1 - x.val := by
  have : (~~~x).val = (~~~x.bv).toNat := rfl
  rw [this, BitVec.toNat_not]; rfl

theorem maskN_eq_mod (x a : Nat) (h : x < 2^64) : maskN x a = x % 2^(W a) := by
  unfold maskN W; split
  · rw [Nat.mod_eq_of_lt h]
  · rfl

def IsUnArith : Un → Prop
  | .Abs => False
  | _ => True

theorem unSpec_lt (w : Nat) (op : Un) (x : Nat) (hx : x < 2^w) (hop : IsUnArith op) :
    unSpec w op x < 2^w := by
  cases op <;> simp only [unSpec, IsUnArith] at hop ⊢
  · exact Nat.mod_lt _ (by positivity)
  · have : 0 < 2^w := by positivity
    omega
  · exact Nat.mod_lt _ (by positivity)

theorem same_type_refl (t : «Type») : same_type t t = ok true := by
  unfold same_type; simp

theorem operands_ok (st : State) (a b : Value) (l : List Value) (hl : st.len.val ≤ 64)
    (hs : stk st = b :: a :: l) (ht : a.ty = b.ty) :
    ∃ s, operands st = ok (.Ok (s, a, b)) ∧ s.len.val = st.len.val - 2 ∧
      frame s = frame st ∧ stk s = l := by
  obtain ⟨s1, h1, h1l, h1f, h1s⟩ := pop_ok st b (a :: l) hl hs
  obtain ⟨s2, h2, h2l, h2f, h2s⟩ := pop_ok s1 a l (by omega) h1s
  refine ⟨s2, ?_, by omega, h2f.trans h1f, h2s⟩
  unfold operands
  simp [h1, h2, ht, same_type_refl]

/-- **`binary`** on two generic values computes `binSpec`. -/
theorem binary_generic (st : State) (code : Std.U8) (op : Bin) (hop : IsArith op)
    (a b : Value) (l : List Value) (hl : st.len.val ≤ 64) (hs : stk st = b :: a :: l)
    (ht : a.ty = b.ty) (h0 : a.ty.encoding = 0#u8) (ha : a.bits.val < 2^(W a.ty.size.val))
    (hb : b.bits.val < 2^(W a.ty.size.val)) :
    ∃ s w, binary st code op = ok (.Ok s) ∧ frame s = frame st ∧ stk s = w :: l ∧
      w.ty = a.ty ∧ w.bits.val = binSpec (W a.ty.size.val) op a.bits.val b.bits.val := by
  have hlen := stk_length st hl
  rw [hs] at hlen; simp at hlen
  obtain ⟨s2, ho, hl2, hf2, hs2⟩ := operands_ok st a b l hl hs ht
  obtain ⟨x, hx, ⟨v, rfl, hv⟩⟩ := exists_ok_of_spec (arith_generic code op hop a b h0 ha hb)
  obtain ⟨m, hm, hmv⟩ := exists_ok_of_spec (mask.spec v a.ty.size)
  obtain ⟨s, hp, _, hf, hst⟩ := push_ok s2 { a with bits := m } (by omega)
  refine ⟨s, { a with bits := m }, ?_, hf.trans hf2, by rw [hst, hs2], rfl, ?_⟩
  · unfold binary
    simp [ho, hx, hm, hp]
  · simp only
    rw [hmv, maskN_eq_mod _ _ (by scalar_tac), hv]

/-- **`unary`** on a generic value computes `unSpec`. -/
theorem unary_generic (st : State) (code : Std.U8) (op : Un) (hop : IsUnArith op)
    (v : Value) (l : List Value) (hl : st.len.val ≤ 64) (hs : stk st = v :: l)
    (h0 : v.ty.encoding = 0#u8) (hv : v.bits.val < 2^(W v.ty.size.val)) :
    ∃ s w, unary st code op = ok (.Ok s) ∧ frame s = frame st ∧ stk s = w :: l ∧
      w.ty = v.ty ∧ w.bits.val = unSpec (W v.ty.size.val) op v.bits.val := by
  have hlen := stk_length st hl
  rw [hs] at hlen; simp at hlen
  obtain ⟨s1, hp1, hl1, hf1, hs1⟩ := pop_ok st v l hl hs
  have hW := W_le v.ty.size.val
  have hpos : 0 < 2^(W v.ty.size.val) := by positivity
  cases op with
  | Abs => simp [IsUnArith] at hop
  | Neg =>
    obtain ⟨n, hn, hnv⟩ := exists_ok_of_spec (negate.spec v.bits)
    obtain ⟨m, hm, hmv⟩ := exists_ok_of_spec (mask.spec n v.ty.size)
    obtain ⟨s, hp, _, hf, hst⟩ := push_ok s1 { v with bits := m } (by omega)
    refine ⟨s, { v with bits := m }, ?_, hf.trans hf1, by rw [hst, hs1], rfl, ?_⟩
    · unfold unary
      simp [hp1, signed_for_generic _ _ _ h0, hn, hm, hp]
    · simp only [unSpec]
      rw [hmv, maskN_eq_mod _ _ (by scalar_tac), hnv, mod64_modW]
      have := sub_mod_W v.ty.size.val 0 v.bits.val hv.le
      simpa using this
  | Not =>
    obtain ⟨m, hm, hmv⟩ := exists_ok_of_spec (mask.spec (~~~ v.bits) v.ty.size)
    obtain ⟨s, hp, _, hf, hst⟩ := push_ok s1 { v with bits := m } (by omega)
    refine ⟨s, { v with bits := m }, ?_, hf.trans hf1, by rw [hst, hs1], rfl, ?_⟩
    · unfold unary
      simp [hp1, signed_for_generic _ _ _ h0, hm, hp, lift]
    · simp only [unSpec]
      rw [hmv, maskN_eq_mod _ _ (by scalar_tac), not_val]
      have := sub_mod_W v.ty.size.val 0 (v.bits.val + 1) (by omega)
      have e1 : 2^64 - 1 - v.bits.val = 0 + (2^64 - (v.bits.val + 1)) := by omega
      have e2 : 0 + 2^(W v.ty.size.val) - (v.bits.val + 1) = 2^(W v.ty.size.val) - 1 - v.bits.val :=
        by omega
      rw [e1, this, e2, Nat.mod_eq_of_lt (by omega)]
  | PlusUconst c =>
    obtain ⟨m, hm, hmv⟩ := exists_ok_of_spec (mask.spec (core.num.U64.wrapping_add v.bits c)
      v.ty.size)
    obtain ⟨s, hp, _, hf, hst⟩ := push_ok s1 { v with bits := m } (by omega)
    refine ⟨s, { v with bits := m }, ?_, hf.trans hf1, by rw [hst, hs1], rfl, ?_⟩
    · unfold unary
      simp [hp1, signed_for_generic _ _ _ h0, hm, hp, lift]
    · simp only [unSpec]
      rw [hmv, maskN_eq_mod _ _ (by scalar_tac), core.num.U64.wrapping_add_val_eq, U64_size_eq,
        mod64_modW]

theorem binary_short (st : State) (code : Std.U8) (op : Bin) (hl : st.len.val ≤ 64)
    (hs : (stk st).length < 2) : ∃ e, binary st code op = ok (.Err e) := by
  rcases h : stk st with _ | ⟨v, _ | ⟨w, l⟩⟩
  · obtain ⟨e, he⟩ := pop_nil st hl h
    exact ⟨e, by unfold binary operands; simp [he]⟩
  · obtain ⟨s1, h1, h1l, _, h1s⟩ := pop_ok st v [] hl h
    obtain ⟨e, he⟩ := pop_nil s1 (by omega) h1s
    exact ⟨e, by unfold binary operands; simp [h1, he]⟩
  · rw [h] at hs; simp at hs

theorem unary_short (st : State) (code : Std.U8) (op : Un) (hl : st.len.val ≤ 64)
    (hs : stk st = []) : ∃ e, unary st code op = ok (.Err e) := by
  obtain ⟨e, he⟩ := pop_nil st hl hs
  exact ⟨e, by unfold unary; simp [he]⟩

/-- `exec` of an operation that is `binary bop`, then `Continue`. -/
theorem exec_of_binary (expr : Slice Std.U8) (st : State) (code : Std.U8) (op : Op) (bop : Bin)
    (hop : IsArith bop) (hl : st.len.val ≤ 64) (hG : Generic st)
    (hexec : ∀ r, binary st code bop = ok r →
      exec expr st code op = ok (match r with
        | .Ok s => .Ok (.Continue s)
        | .Err e => .Err e))
    (hspec : ∀ x y l, spec st.enc.address_size.val op (y :: x :: l) =
      some (binSpec (W st.enc.address_size.val) bop x y :: l))
    (hshort : ∀ l : List Nat, l.length < 2 → spec st.enc.address_size.val op l = none) :
    ∃ r, exec expr st code op = ok r ∧
      ExecPost st (spec st.enc.address_size.val op (vals st)) r := by
  have hlen := stk_length st hl
  rcases hs : stk st with _ | ⟨y, _ | ⟨x, l⟩⟩
  · obtain ⟨e, he⟩ := binary_short st code bop hl (by simp [hs])
    refine ⟨_, hexec _ he, ?_⟩
    simp [ExecPost, vals, hs, hshort]
  · obtain ⟨e, he⟩ := binary_short st code bop hl (by simp [hs])
    refine ⟨_, hexec _ he, ?_⟩
    simp [ExecPost, vals, hs, hshort]
  · have hG' := genOf hG hs
    have gy := hG'.of_cons
    have gx := gy.2.of_cons
    have hty : x.ty = gty st := gx.1.1
    have hty' : y.ty = gty st := gy.1.1
    obtain ⟨s, w, hb, hf, hst, hwt, hwv⟩ := binary_generic st code bop hop x y l hl hs
      (by rw [hty, hty']) (by rw [hty]; rfl) (by rw [hty]; exact gx.1.2) (by rw [hty]; exact gy.1.2)
    refine ⟨_, hexec _ hb, ?_⟩
    simp only [ExecPost, vals, hs, List.map_cons, hspec]
    rw [hty] at hwv hwt
    refine ⟨s, rfl, hf, ?_, ?_⟩
    · rw [hst]
      refine GenericL.cons ⟨hwt, ?_⟩ gx.2
      rw [hwv]; exact binSpec_lt _ _ _ _ gx.1.2 gy.1.2
    · simp only [vals, hst, List.map_cons, hwv]
      rfl

/-- `exec` of an operation that is `unary uop`, then `Continue`. -/
theorem exec_of_unary (expr : Slice Std.U8) (st : State) (code : Std.U8) (op : Op) (uop : Un)
    (hop : IsUnArith uop) (hl : st.len.val ≤ 64) (hG : Generic st)
    (hexec : ∀ r, unary st code uop = ok r →
      exec expr st code op = ok (match r with
        | .Ok s => .Ok (.Continue s)
        | .Err e => .Err e))
    (hspec : ∀ x l, spec st.enc.address_size.val op (x :: l) =
      some (unSpec (W st.enc.address_size.val) uop x :: l))
    (hshort : spec st.enc.address_size.val op [] = none) :
    ∃ r, exec expr st code op = ok r ∧
      ExecPost st (spec st.enc.address_size.val op (vals st)) r := by
  rcases hs : stk st with _ | ⟨x, l⟩
  · obtain ⟨e, he⟩ := unary_short st code uop hl hs
    refine ⟨_, hexec _ he, ?_⟩
    simp [ExecPost, vals, hs, hshort]
  · have hG' := genOf hG hs
    have gx := hG'.of_cons
    have hty : x.ty = gty st := gx.1.1
    obtain ⟨s, w, hb, hf, hst, hwt, hwv⟩ := unary_generic st code uop hop x l hl hs
      (by rw [hty]; rfl) (by rw [hty]; exact gx.1.2)
    refine ⟨_, hexec _ hb, ?_⟩
    simp only [ExecPost, vals, hs, List.map_cons, hspec]
    rw [hty] at hwv hwt
    refine ⟨s, rfl, hf, ?_, ?_⟩
    · rw [hst]
      refine GenericL.cons ⟨hwt, ?_⟩ gx.2
      rw [hwv]; exact unSpec_lt _ _ _ gx.1.2 hop
    · simp only [vals, hst, List.map_cons, hwv]
      rfl

/-! ## Comparisons -/

theorem and_two_pow_ne_zero (b k : Nat) (hb : b < 2^(k+1)) :
    (b &&& 2^k ≠ 0) ↔ 2^k ≤ b := by
  rw [Nat.and_two_pow]
  have key : b.testBit k = true ↔ 2^k ≤ b := by
    constructor
    · exact Nat.ge_two_pow_of_testBit
    · intro h
      rw [Nat.testBit_eq_decide_div_mod_eq]
      have h2 : b / 2^k < 2 := by
        rw [Nat.div_lt_iff_lt_mul (Nat.two_pow_pos k)]
        rw [Nat.pow_succ] at hb; omega
      have h1 : 1 ≤ b / 2^k := (Nat.le_div_iff_mul_le (Nat.two_pow_pos k)).mpr (by simpa using h)
      have : b / 2^k = 1 := by omega
      simp [this]
  cases h : b.testBit k <;> simp_all

/-- Value of `sext` on a value that fits in its size. -/
theorem sext_val (bits : Std.U64) (size : Std.U8) (hb : bits.val < 2^(W size.val)) :
    sext bits size ⦃ (r : Std.U64) =>
      r.val = if 0 < W size.val ∧ 2^(W size.val - 1) ≤ bits.val
              then bits.val + 2^64 - 2^(W size.val) else bits.val ⦄ := by
  unfold sext
  step*
  · have : W size.val = 64 := by simp [W]; scalar_tac
    rw [this]; split <;> omega
  · simp [W]
  all_goals
    rename_i hne
    have h8 : size.val < 8 := by scalar_tac
    have h0 : 0 < size.val := by scalar_tac
    have hW : W size.val = 8 * size.val := by simp [W]; omega
    have hpos : 0 < W size.val := by omega
    rw [hW] at hb ⊢
    have hm : m.val = 2^(8 * size.val) - 1 := by
      rw [m_post, maskN, ite_eq_right (by omega), U64.rMax]
      have := sub_mod_W size.val 0 1 (Nat.one_le_two_pow)
      rw [hW] at this
      have hp : 1 ≤ 2^(8 * size.val) := Nat.one_le_two_pow
      have hlt : 2^(8 * size.val) - 1 < 2^(8 * size.val) := by omega
      simp only [zero_add] at this
      rw [show (18446744073709551615 : Nat) = 2^64 - 1 from rfl, this, Nat.mod_eq_of_lt hlt]
    have hb' : b.val = bits.val := by
      rw [b_post, UScalar.val_and, hm, Nat.and_two_pow_sub_one_eq_mod, Nat.mod_eq_of_lt hb]
    have hi2 : i2.val = 8 * size.val - 1 := by rw [i2_post, i1_post, i_post]; simp; omega
    have hsign : sign.val = 2^(8 * size.val - 1) := by
      rw [sign_post, hi2]; exact one_shl_u64 _ (by omega)
    have hi3 : i3.val = bits.val &&& 2^(8 * size.val - 1) := by
      rw [i3_post, UScalar.val_and, hb', hsign]
    have key := and_two_pow_ne_zero bits.val (8 * size.val - 1)
      (by rw [show 8 * size.val - 1 + 1 = 8 * size.val by omega]; exact hb)
    have hp2 : 2^(8 * size.val) * 2^(64 - 8 * size.val) = 2^64 := by
      rw [← Nat.pow_add, Nat.add_sub_cancel' (by omega)]
    have h1 : 1 ≤ 2^(64 - 8 * size.val) := Nat.one_le_two_pow
    have hle : 2^(8 * size.val) ≤ 2^64 := Nat.pow_le_pow_right (by decide) (by omega)
    have hq : 2^(8 * size.val) * (2^(64 - 8 * size.val) - 1) = 2^64 - 2^(8 * size.val) := by
      rw [Nat.mul_sub_one, hp2]
    by_cases hz : i3.val = 0
    · have : i3 = 0#u64 := UScalar.eq_of_val_eq (by simp [hz])
      have hlt := mt key.mpr (by rw [← hi3]; exact not_not.mpr hz)
      first
      | (simp [this] at hne; done)
      | (rw [ite_eq_right (by omega), hb'])
    · first
      | (have h3 : i3.val = 0 := by simpa using hne
         exact absurd h3 hz)
      | (have hge := key.mp (hi3 ▸ hz)
         rw [ite_eq_left (show 0 < 8 * size.val ∧ _ from ⟨by omega, hge⟩), UScalar.val_or, hb', i4_post, not_val, hm]
         have e : 2^64 - 1 - (2^(8 * size.val) - 1) =
             2^(8 * size.val) * (2^(64 - 8 * size.val) - 1) := by rw [hq]; omega
         rw [e, Nat.lor_comm, ← Nat.two_pow_add_eq_or_of_lt hb, hq]
         omega)
theorem bmod_sext (w x : Nat) (hw : w ≤ 64) (hx : x < 2^w) :
    Int.bmod ((if 0 < w ∧ 2^(w-1) ≤ x then x + 2^64 - 2^w else x : Nat) : Int) (2^64) =
      sgn w x := by
  have hle : 2^w ≤ 2^64 := Nat.pow_le_pow_right (by decide) hw
  unfold sgn
  rw [Int.bmod_def]
  by_cases hw0 : 0 < w
  · have h2 : 2^(w-1) * 2 = 2^w := by rw [← Nat.pow_succ]; congr 1; omega
    have h63 : 2^(w-1) ≤ 2^63 := Nat.pow_le_pow_right (by decide) (by omega)
    have i2 : (2:Int)^(w-1) * 2 = (2:Int)^w := by exact_mod_cast h2
    have i63 : (2:Int)^(w-1) ≤ 2^63 := by exact_mod_cast h63
    have ile : (2:Int)^w ≤ 2^64 := by exact_mod_cast hle
    have ix : (x:Int) < (2:Int)^w := by exact_mod_cast hx
    by_cases hc : 2^(w-1) ≤ x
    · have ic : (2:Int)^(w-1) ≤ x := by exact_mod_cast hc
      simp only [hw0, hc, and_self, ite_true]
      have hcast : (((x + 2^64 - 2^w : Nat)) : Int) = (x:Int) + 2^64 - (2:Int)^w := by
        rw [Nat.cast_sub (by omega)]; push_cast; ring
      rw [hcast, Int.emod_eq_of_lt (by omega) (by omega), ite_eq_right_iff.mpr (by omega)]
      omega
    · have ic : ¬ (2:Int)^(w-1) ≤ x := by exact_mod_cast hc
      simp only [hw0, hc, and_false, ite_false]
      rw [Int.emod_eq_of_lt (by omega) (by omega), ite_eq_left_iff.mpr (by omega)]
  · have : w = 0 := by omega
    subst this
    have : x = 0 := by simp at hx; omega
    subst this
    simp

theorem compare_signed_eq (op : Cmp) (p q : Std.I64) :
    compare_signed op p q = ok (cmpSpec op p.val q.val) := by
  unfold compare_signed
  cases op <;> simp [cmpSpec, IScalar.lt_equiv, IScalar.le_equiv, IScalar.eq_equiv]
  cases h : decide (p.val = q.val) <;> simp_all [bne_iff_ne, IScalar.eq_equiv]

theorem gty_of_frame {s st : State} (h : frame s = frame st) : gty s = gty st := by
  have : s.enc = st.enc := congrArg (fun f => f.1) h
  simp [gty, this]

theorem cmpRes_lt (w : Nat) (c : Cmp) (x y : Nat) : cmpRes w c x y < 2^w := by
  unfold cmpRes; exact Nat.mod_lt _ (by positivity)

theorem comparison_generic (st : State) (code : Std.U8) (op : Cmp) (x y : Value)
    (l : List Value) (hl : st.len.val ≤ 64) (hs : stk st = y :: x :: l)
    (htx : x.ty = gty st) (hty : y.ty = gty st)
    (hx : x.bits.val < 2^(W st.enc.address_size.val))
    (hy : y.bits.val < 2^(W st.enc.address_size.val)) :
    ∃ s w, comparison st code op = ok (.Ok s) ∧ frame s = frame st ∧ stk s = w :: l ∧
      w.ty = gty st ∧
      w.bits.val = cmpRes (W st.enc.address_size.val) op x.bits.val y.bits.val := by
  have hlen := stk_length st hl
  rw [hs] at hlen; simp at hlen
  obtain ⟨s2, ho, hl2, hf2, hs2⟩ := operands_ok st x y l hl hs (by rw [htx, hty])
  have hsize : x.ty.size = st.enc.address_size := by rw [htx]; rfl
  have hsize' : y.ty.size = st.enc.address_size := by rw [hty]; rfl
  have h0 : x.ty.encoding = 0#u8 := by rw [htx]; rfl
  obtain ⟨rx, hrx, hrxv⟩ := exists_ok_of_spec (sext_val x.bits x.ty.size (by rw [hsize]; exact hx))
  obtain ⟨ry, hry, hryv⟩ := exists_ok_of_spec (sext_val y.bits y.ty.size (by rw [hsize']; exact hy))
  have hW := W_le st.enc.address_size.val
  have hpx : (UScalar.hcast .I64 rx).val = sgn (W st.enc.address_size.val) x.bits.val := by
    rw [UScalar.hcast_val_eq, hrxv, hsize]
    exact bmod_sext _ _ hW hx
  have hpy : (UScalar.hcast .I64 ry).val = sgn (W st.enc.address_size.val) y.bits.val := by
    rw [UScalar.hcast_val_eq, hryv, hsize']
    exact bmod_sext _ _ hW hy
  set c := cmpSpec op (sgn (W st.enc.address_size.val) x.bits.val)
    (sgn (W st.enc.address_size.val) y.bits.val) with hc
  obtain ⟨r, hr, hp⟩ := exists_ok_of_spec (push_generic.spec s2 (if c then 1#u64 else 0#u64))
  cases r with
  | Err e => exact absurd hp.2 (by omega)
  | Ok s =>
    obtain ⟨_, _, _, hf, m, hm, hst⟩ := hp
    have he : s2.enc = st.enc := congrArg (fun f => f.1) hf2
    refine ⟨s, ⟨m, gty st⟩, ?_, hf.trans hf2, by rw [hst, hs2, gty_of_frame hf2], rfl, ?_⟩
    · unfold comparison
      have hpx2 : Int.bmod (rx.val : Int) 18446744073709551616 =
          sgn (W st.enc.address_size.val) x.bits.val := by
        rw [← hpx, UScalar.hcast_val_eq]; rfl
      have hpy2 : Int.bmod (ry.val : Int) 18446744073709551616 =
          sgn (W st.enc.address_size.val) y.bits.val := by
        rw [← hpy, UScalar.hcast_val_eq]; rfl
      simp [ho, signed_for_generic _ _ _ h0, widen, hrx, hry, lift, compare_signed_eq, hpx2, hpy2,
        ← hc]
      cases hcv : c <;> simp only [hcv, ite_true, ite_false, Std.bind_ok, Bool.false_eq_true]
        at hr ⊢ <;> exact hr
    · simp only [hm, he, cmpRes, ← hc]
      rw [maskN_eq_mod _ _ (by split <;> simp)]
      split <;> simp

theorem comparison_short (st : State) (code : Std.U8) (op : Cmp) (hl : st.len.val ≤ 64)
    (hs : (stk st).length < 2) : ∃ e, comparison st code op = ok (.Err e) := by
  rcases h : stk st with _ | ⟨v, _ | ⟨w, l⟩⟩
  · obtain ⟨e, he⟩ := pop_nil st hl h
    exact ⟨e, by unfold comparison operands; simp [he]⟩
  · obtain ⟨s1, h1, h1l, _, h1s⟩ := pop_ok st v [] hl h
    obtain ⟨e, he⟩ := pop_nil s1 (by omega) h1s
    exact ⟨e, by unfold comparison operands; simp [h1, he]⟩
  · rw [h] at hs; simp at hs

/-- `exec` of an operation that is `comparison cop`, then `Continue`. -/
theorem exec_of_comparison (expr : Slice Std.U8) (st : State) (code : Std.U8) (op : Op)
    (cop : Cmp) (hl : st.len.val ≤ 64) (hG : Generic st)
    (hexec : ∀ r, comparison st code cop = ok r →
      exec expr st code op = ok (match r with
        | .Ok s => .Ok (.Continue s)
        | .Err e => .Err e))
    (hspec : ∀ x y l, spec st.enc.address_size.val op (y :: x :: l) =
      some (cmpRes (W st.enc.address_size.val) cop x y :: l))
    (hshort : ∀ l : List Nat, l.length < 2 → spec st.enc.address_size.val op l = none) :
    ∃ r, exec expr st code op = ok r ∧
      ExecPost st (spec st.enc.address_size.val op (vals st)) r := by
  rcases hs : stk st with _ | ⟨y, _ | ⟨x, l⟩⟩
  · obtain ⟨e, he⟩ := comparison_short st code cop hl (by simp [hs])
    refine ⟨_, hexec _ he, ?_⟩
    simp [ExecPost, vals, hs, hshort]
  · obtain ⟨e, he⟩ := comparison_short st code cop hl (by simp [hs])
    refine ⟨_, hexec _ he, ?_⟩
    simp [ExecPost, vals, hs, hshort]
  · have hG' := genOf hG hs
    have gy := hG'.of_cons
    have gx := gy.2.of_cons
    obtain ⟨s, w, hb, hf, hst, hwt, hwv⟩ := comparison_generic st code cop x y l hl hs
      gx.1.1 gy.1.1 gx.1.2 gy.1.2
    refine ⟨_, hexec _ hb, ?_⟩
    simp only [ExecPost, vals, hs, List.map_cons, hspec]
    refine ⟨s, rfl, hf, ?_, ?_⟩
    · rw [hst]
      refine GenericL.cons ⟨hwt, ?_⟩ gx.2
      rw [hwv]; exact cmpRes_lt _ _ _ _
    · simp only [vals, hst, List.map_cons, hwv]

/-! ## The result -/

/-- **Item 4.** For a state whose stack holds at most 64 generic values of its address size,
`exec` of a pure stack, arithmetic or comparison operation behaves as `spec`: on success only
the stack changes, it stays generic, and its values are `spec`'s; it fails exactly when `spec`
gives `none`. -/
theorem exec_spec (expr : Slice Std.U8) (st : State) (code : Std.U8) (op : Op) (hp : IsPure op)
    (hl : st.len.val ≤ 64) (hG : Generic st) :
    ∃ r, exec expr st code op = ok r ∧
      ExecPost st (spec st.enc.address_size.val op (vals st)) r := by
  cases op <;> simp only [IsPure] at hp
  all_goals first
    | exact exec_const expr st code _ hl hG
    | exact exec_dup expr st code hl hG
    | exact exec_drop expr st code hl hG
    | exact exec_over expr st code hl hG
    | exact exec_pick expr st code _ hl hG
    | exact exec_swap expr st code hl hG
    | exact exec_rot expr st code hl hG
    | exact exec_of_unary expr st code _ _ (by trivial) hl hG
        (fun r hr => by cases r <;> simp [exec, hr]) (fun _ _ => rfl) rfl
    | exact exec_of_binary expr st code _ _ (by trivial) hl hG
        (fun r hr => by cases r <;> simp [exec, hr]) (fun _ _ _ => rfl)
        (fun l hl => by rcases l with _ | ⟨_, _ | ⟨_, _⟩⟩ <;> simp_all [spec])
    | exact exec_of_comparison expr st code _ _ hl hG
        (fun r hr => by cases r <;> simp [exec, hr]) (fun _ _ _ => rfl)
        (fun l hl => by rcases l with _ | ⟨_, _ | ⟨_, _⟩⟩ <;> simp_all [spec])

end ldb_core.ldb_expr.eval
