/-
List, array and table lemmas used by the proofs of several crates. None of them depends on
a particular crate (crates are named only as examples).

* Reading back an updated array: `list_getElem!_set`, `list_getElem_eq_getElem!` (convert the
  `l[i]` that `Array.index_usize`/`Slice.index_usize` give into `l[i]!`),
  `array_repeat_getElem!`, `mem_set_of_mem` (for invariants stated with list membership).
* Table lookups with a byte: `table_index_u8` (`T[b as usize]` on a 256-entry array is in
  bounds and returns the `b`-th entry; a `@[step]` lemma), `table_index_of_eq` (the same with
  the index already in a variable).
* A stack held as an array plus a length (`stack[..len]`, top last), seen as a list with the
  top first, `(l.take n).reverse`: `take_set_push` (push), `take_pop` (pop), `take_peek`
  (read the `i`-th value from the top), `take_poke` (write it).
-/
import Proofs.Common.Arith

open Aeneas Aeneas.Std Result

namespace ldb_core

/-! ## Reading back updates -/

theorem list_getElem!_set {α : Type} [Inhabited α] (l : List α) (i j : Nat) (x : α)
    (hi : i < l.length) : (l.set i x)[j]! = if i = j then x else l[j]! := by
  by_cases h : i = j
  · subst h; simp [hi]
  · simp [h, List.getElem!_eq_getElem?_getD]

theorem list_getElem_eq_getElem! {α : Type} [Inhabited α] (l : List α) (i : Nat)
    (hi : i < l.length) : l[i] = l[i]! := (getElem!_pos l i hi).symm

theorem array_repeat_getElem! {α : Type} [Inhabited α] (n : Usize) (x : α) (j : Nat)
    (hj : j < n.val) : (Array.repeat n x).val[j]! = x := by
  simp [Array.repeat, hj]

theorem mem_set_of_mem {α : Type} {l : List α} {i : Nat} {x y : α} (h : y ∈ l.set i x) :
    y ∈ l ∨ y = x := by
  rcases List.mem_or_eq_of_mem_set h with h | h
  · exact Or.inl h
  · exact Or.inr h

/-! ## Table lookups -/

/-- **Table lookup with a byte**: `T[b as usize]` on a 256-entry array is in bounds, for any
array and any byte, and returns the `b`-th entry. A `@[step]` lemma for the composite
`Array.index_usize a (UScalar.cast .Usize b)` (the shape of every lookup in `ldb-x86`'s opcode
tables). -/
@[step]
theorem table_index_u8 {α : Type} [Inhabited α] (a : Array α 256#usize) (b : Std.U8) :
    Array.index_usize a (UScalar.cast .Usize b) ⦃ v => v = a.val[b.val]! ⦄ := by
  have hb : (UScalar.cast .Usize b).val < a.length := by
    simp only [Array.length, U8.cast_Usize_val_eq]; scalar_tac
  apply WP.spec_mono (Array.index_usize_spec a _ hb)
  intro v hv
  rw [hv, list_getElem_eq_getElem! _ _ (by simpa using hb), U8.cast_Usize_val_eq]

/-- The same, with the index already bound to a variable `i = b as usize`. -/
theorem table_index_of_eq {α : Type} [Inhabited α] (a : Array α 256#usize) (i : Std.Usize)
    (b : Std.U8) (h : i.val = b.val) :
    Array.index_usize a i ⦃ v => v = a.val[b.val]! ⦄ := by
  have hb : i.val < a.length := by simp only [Array.length]; scalar_tac
  apply WP.spec_mono (Array.index_usize_spec a _ hb)
  intro v hv
  rw [hv, list_getElem_eq_getElem! _ _ (by simpa using hb), h]

/-! ## A stack as an array plus a length -/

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

end ldb_core
