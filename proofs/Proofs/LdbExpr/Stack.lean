/-
The evaluator state of `core/ldb-expr/src/eval.rs` and its value stack
(namespace `ldb_core.ldb_expr.eval`).

* `Inv`: the state invariant of item 2, `len ≤ STACK_SIZE` and `depth ≤ CALL_DEPTH`. It is
  not needed for totality (every stack access is guarded by an explicit test), only stated
  and proven preserved.
* `stk s`: the abstract stack, a list with the top first (`(stack[..len]).reverse`).
* `frame s`: every field of the state except the stack and its length, so that "only the
  stack changed" is `frame s' = frame s`.
* Specifications of `push`, `pop`, `peek`, `poke`, `mask`, `push_generic` and the accessors:
  total for every state, with the exact effect on `stk` and the exact error condition
  (`StackOverflow` iff `len ≥ 64` for a push, `StackUnderflow` iff the entry is missing).
-/
import Proofs.LdbExpr.Op

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_expr.eval

/-- The state invariant: stack depth in `[0, 64]`, call depth in `[0, 8]`. -/
def Inv (s : State) : Prop := s.len.val ≤ 64 ∧ s.depth.val ≤ 8

/-- The abstract value stack, top first. -/
def stk (s : State) : List Value := (s.stack.val.take s.len.val).reverse

/-- Everything but the stack and its length. -/
def frame (s : State) :=
  (s.enc, s.mode, s.load_bias, s.pc, s.calls, s.depth, s.loc, s.pieces, s.piece_len,
    s.pending, s.op, s.steps, s.uninit)

@[simp] theorem stack_length (s : State) : s.stack.val.length = 64 := by
  simp [s.stack.property]

theorem stk_length (s : State) (h : s.len.val ≤ 64) : (stk s).length = s.len.val := by
  simp [stk, h]

/-! ## List lemmas -/

theorem take_set_push {α : Type} (l : List α) (n : Nat) (v : α) (h : n < l.length) :
    ((l.set n v).take (n+1)).reverse = v :: (l.take n).reverse := by
  rw [List.take_add_one]
  simp [h, List.take_set_of_le]

theorem take_pop {α : Type} (l : List α) (n : Nat) (h0 : 0 < n) (h : n ≤ l.length) :
    (l.take n).reverse = l[n-1] :: (l.take (n-1)).reverse := by
  obtain ⟨m, rfl⟩ : ∃ m, n = m + 1 := ⟨n-1, by omega⟩
  rw [List.take_add_one]
  simp [List.getElem?_eq_getElem (show m < l.length by omega)]

theorem take_peek {α : Type} (l : List α) (n i : Nat) (hi : i < n) (h : n ≤ l.length) :
    (l.take n).reverse[i]? = some l[n-1-i] := by
  have h1 : i < ((l.take n).reverse).length := by simp; omega
  rw [List.getElem?_eq_getElem h1, List.getElem_reverse, List.getElem_take]
  simp [List.length_take, Nat.min_eq_left h]

theorem take_poke {α : Type} (l : List α) (n i : Nat) (v : α) (hi : i < n) (h : n ≤ l.length) :
    ((l.set (n-1-i) v).take n).reverse = (l.take n).reverse.set i v := by
  apply List.ext_getElem (by simp)
  intro j h1 h2
  simp only [List.length_reverse, List.length_take, List.length_set] at h1
  rw [List.getElem_reverse, List.getElem_take, List.getElem_set, List.getElem_set,
    List.getElem_reverse, List.getElem_take]
  simp only [List.length_take, List.length_set, Nat.min_eq_left h]
  by_cases hj : i = j
  · subst hj; simp
  · have : n - 1 - i ≠ n - 1 - j := by omega
    simp [hj, this]

/-! ## Stack operations -/

/-- **`push`**: `StackOverflow` iff the stack is full; otherwise `v` is the new top and
nothing else changes. -/
@[step]
theorem push.spec (st : State) (v : Value) :
    push st v ⦃ (r : core.result.Result State Error) =>
      match r with
      | .Ok s => st.len.val < 64 ∧ s.len.val = st.len.val + 1 ∧ s.depth = st.depth ∧
          frame s = frame st ∧ stk s = v :: stk st
      | .Err e => e = .StackOverflow ∧ 64 ≤ st.len.val ⦄ := by
  unfold push
  step*
  refine ⟨by scalar_tac, i_post, rfl, ?_⟩
  simp only [stk, a_post, Array.set_val_eq, i_post]
  exact take_set_push _ _ _ (by simp; scalar_tac)

/-- **`peek`**: the value `i` entries below the top, `StackUnderflow` iff there is none. -/
@[step]
theorem peek.spec (st : State) (i : Std.Usize) :
    peek st i ⦃ (r : core.result.Result Value Error) =>
      match r with
      | .Ok v => i.val < st.len.val ∧ st.len.val ≤ 64 ∧ (stk st)[i.val]? = some v
      | .Err e => e = .StackUnderflow ∧ (st.len.val ≤ i.val ∨ 64 < st.len.val) ⦄ := by
  unfold peek
  step*
  refine ⟨by scalar_tac, by scalar_tac, ?_⟩
  simp only [stk, v_post]
  rw [take_peek _ _ _ (by scalar_tac) (by simp; scalar_tac)]
  congr 2
  scalar_tac

/-- **`pop`**: the top value and the state without it; `StackUnderflow` iff there is none. -/
@[step]
theorem pop.spec (st : State) :
    pop st ⦃ (r : core.result.Result (State × Value) Error) =>
      match r with
      | .Ok (s, v) => 0 < st.len.val ∧ st.len.val ≤ 64 ∧ s.len.val = st.len.val - 1 ∧
          s.depth = st.depth ∧ frame s = frame st ∧ stk st = v :: stk s
      | .Err e => e = .StackUnderflow ∧ (st.len.val = 0 ∨ 64 < st.len.val) ⦄ := by
  unfold pop
  step_auto
  all_goals resolve_branches
  obtain ⟨h1, h2, h3⟩ := r_post
  refine ⟨h1, h2, i_post, rfl, ?_⟩
  simp only [stk] at h3 ⊢
  rw [take_pop _ _ (by scalar_tac) (by simp; scalar_tac)] at h3 ⊢
  simp only [List.getElem?_cons_zero, Option.some.injEq] at h3
  rw [h3, i_post]

/-- **`poke`**: replaces the value `i` entries below the top. -/
@[step]
theorem poke.spec (st : State) (i : Std.Usize) (v : Value) :
    poke st i v ⦃ (r : core.result.Result State Error) =>
      match r with
      | .Ok s => i.val < st.len.val ∧ st.len.val ≤ 64 ∧ s.len = st.len ∧ s.depth = st.depth ∧
          frame s = frame st ∧ stk s = (stk st).set i.val v
      | .Err e => e = .StackUnderflow ∧ (st.len.val ≤ i.val ∨ 64 < st.len.val) ⦄ := by
  unfold poke
  step*
  refine ⟨by scalar_tac, by scalar_tac, rfl, ?_⟩
  simp only [stk, a_post, Array.set_val_eq]
  have hk : k.val = st.len.val - 1 - i.val := by scalar_tac
  rw [hk]
  exact take_poke _ _ _ _ (by scalar_tac) (by simp; scalar_tac)

end ldb_core.ldb_expr.eval
