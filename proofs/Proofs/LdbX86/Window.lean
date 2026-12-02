/-
Locality of the decoder (`core/ldb-x86/src/decode.rs`): `decode bytes offset` depends only on
the (at most) 15 bytes `bytes[offset .. offset + 15]`, so a caller can read 15 bytes of memory
and decode from that buffer (`decode_window`, `decode_eq_decode_window`).

Both which bytes exist and their values matter: `Window c c'` says that `c` and `c'` agree on
their first 15 positions (`c.take 15 = c'.take 15`), which covers both, since a shorter input
gives `Truncated` where a longer one may not.

The proof is by congruence: every function of `decode` that takes the bytes gives the same
result on inputs that agree on the first 15 (`*_congr`). The decoder looks at the bytes only
through `byte_at` (which rejects positions from 15 on before looking), `le` (which rejects reads
past byte 15 before looking), `scan_prefixes` (bounded by 15) and one length test in `finish`
made after the instruction is known to be at most 15 bytes.
-/
import Proofs.LdbX86.Decode

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_x86.decode

/-- `c` and `c'` agree on their first 15 positions: the same bytes exist and they are equal. -/
def Window (c c' : Slice Std.U8) : Prop := c.val.take 15 = c'.val.take 15

theorem Window.min_length {c c' : Slice Std.U8} (h : Window c c') :
    min 15 c.length = min 15 c'.length := by
  have := congrArg List.length h
  simpa [List.length_take, Nat.min_comm] using this

theorem Window.getElem?_eq {c c' : Slice Std.U8} (h : Window c c') {i : Nat} (hi : i < 15) :
    c.val[i]? = c'.val[i]? := by
  rw [← List.getElem?_take_of_lt hi, h, List.getElem?_take_of_lt hi]

theorem Window.getElem!_eq {c c' : Slice Std.U8} (h : Window c c') {i : Nat} (hi : i < 15) :
    c.val[i]! = c'.val[i]! := by
  simp only [List.getElem!_eq_getElem?_getD, h.getElem?_eq hi]

/-- Indexing below 15 gives the same result (both in bounds with equal bytes, or both out). -/
theorem Window.index_usize_eq {c c' : Slice Std.U8} (h : Window c c') {i : Std.Usize}
    (hi : i.val < 15) : Slice.index_usize c i = Slice.index_usize c' i := by
  unfold Slice.index_usize
  rw [Slice.getElem?_Usize_eq, Slice.getElem?_Usize_eq, h.getElem?_eq hi]

/-! ## Congruence of the decoder's functions -/

theorem byte_at_congr {c c' : Slice Std.U8} (h : Window c c') (i : Std.Usize) :
    byte_at c i = byte_at c' i := by
  have hm := h.min_length
  unfold byte_at
  by_cases h1 : i ≥ MAX_LEN
  · simp only [h1, if_true]
  · have hi : i.val < 15 := by scalar_tac
    have hl : i ≥ Slice.len c ↔ i ≥ Slice.len c' := by
      constructor <;> intro <;> scalar_tac
    simp only [h1, if_false]
    by_cases h2 : i ≥ Slice.len c
    · simp only [h2, hl.mp h2, if_true]
    · simp only [h2, (not_congr hl).mp h2, if_false, h.index_usize_eq hi]

theorem leVal_congr {l l' : List Std.U8} (h : ∀ i, i < 15 → l[i]! = l'[i]!) {pos n : Nat}
    (hpn : pos + n ≤ 15) : leVal l pos n = leVal l' pos n := by
  unfold leVal ldb_bytes.read.le24 ldb_bytes.read.le64 ldb_bytes.read.le32
  split_ifs <;> subst_vars <;> simp (disch := omega) only [h]

theorem le_congr {c c' : Slice Std.U8} (h : Window c c') (pos n : Std.Usize) :
    le c pos n = le c' pos n := by
  have hm := h.min_length
  obtain ⟨r, hr, hp⟩ := exists_ok_of_spec (le.spec c pos n)
  obtain ⟨r', hr', hp'⟩ := exists_ok_of_spec (le.spec c' pos n)
  rw [hr, hr']
  congr 1
  cases r with
  | Ok v =>
    cases r' with
    | Ok v' =>
      obtain ⟨h1, -, h3⟩ := hp
      obtain ⟨-, -, h3'⟩ := hp'
      congr 1
      apply UScalar.eq_of_val_eq
      rw [h3, h3']
      exact leVal_congr (fun i hi => h.getElem!_eq hi) h1
    | Err e' =>
      exfalso
      obtain ⟨h1, h2, -⟩ := hp
      rcases hp' with ⟨h4, -⟩ | ⟨-, h5, h6, -⟩
      · omega
      · have := h2 h5; omega
  | Err e =>
    cases r' with
    | Ok v' =>
      exfalso
      obtain ⟨h1, h2, -⟩ := hp'
      rcases hp with ⟨h4, -⟩ | ⟨-, h5, h6, -⟩
      · omega
      · have := h2 h5; omega
    | Err e' =>
      congr 1
      rcases hp with ⟨h4, rfl⟩ | ⟨h4, -, -, rfl⟩ <;>
        rcases hp' with ⟨h5, rfl⟩ | ⟨h5, -, -, rfl⟩ <;> first | rfl | omega

theorem addressing_congr {c c' : Slice Std.U8} (h : Window c c') (x : Insn) (pos : Std.Usize) :
    addressing c x pos = addressing c' x pos := by
  unfold addressing
  simp only [byte_at_congr h]

/-- The one length test of `finish`, made after the length is known to be at most 15. -/
theorem ite_len_congr {α : Type} {c c' : Slice Std.U8} (h : Window c c') (i : Std.Usize)
    (A B C : Result α) :
    (if i > MAX_LEN then A else if i > Slice.len c then B else C) =
      (if i > MAX_LEN then A else if i > Slice.len c' then B else C) := by
  have hm := h.min_length
  split_ifs <;> first | rfl | (exfalso; scalar_tac)

theorem finish_congr {c c' : Slice Std.U8} (h : Window c c') (insn : Insn) (entry : Std.U8) :
    finish c insn entry = finish c' insn entry := by
  unfold finish
  simp only [byte_at_congr h, addressing_congr h, le_congr h, ite_len_congr h]


theorem two_byte_congr {c c' : Slice Std.U8} (h : Window c c') (p : Prefixes) :
    two_byte c p = two_byte c' p := by
  unfold two_byte
  simp only [byte_at_congr h, finish_congr h]

theorem vex_congr {c c' : Slice Std.U8} (h : Window c c') (p : Prefixes) (b : Std.U8) :
    vex c p b = vex c' p b := by
  unfold vex
  simp only [byte_at_congr h, finish_congr h]

theorem xop_congr {c c' : Slice Std.U8} (h : Window c c') (p : Prefixes) :
    xop c p = xop c' p := by
  unfold xop
  simp only [byte_at_congr h, finish_congr h]

theorem evex_congr {c c' : Slice Std.U8} (h : Window c c') (p : Prefixes) :
    evex c p = evex c' p := by
  unfold evex
  simp only [byte_at_congr h, finish_congr h]

theorem rex2_congr {c c' : Slice Std.U8} (h : Window c c') (p : Prefixes) :
    rex2 c p = rex2 c' p := by
  unfold rex2
  simp only [byte_at_congr h, finish_congr h]

theorem after_prefixes_congr {c c' : Slice Std.U8} (h : Window c c') (p : Prefixes) :
    after_prefixes c p = after_prefixes c' p := by
  unfold after_prefixes
  simp only [byte_at_congr h, finish_congr h, two_byte_congr h, vex_congr h, xop_congr h,
    evex_congr h, rex2_congr h]

theorem scan_prefixes_loop.body_congr {c c' : Slice Std.U8} (h : Window c c') (b : Bool)
    (i i1 : Std.U8) (b1 b2 b3 : Bool) (i2 : Std.U8) (i3 : Std.Usize) :
    scan_prefixes_loop.body c b i i1 b1 b2 b3 i2 i3 =
      scan_prefixes_loop.body c' b i i1 b1 b2 b3 i2 i3 := by
  have hm := h.min_length
  unfold scan_prefixes_loop.body
  by_cases h1 : i3 < MAX_LEN
  · have hi : i3.val < 15 := by scalar_tac
    have hl : i3 ≥ Slice.len c ↔ i3 ≥ Slice.len c' := by
      constructor <;> intro <;> scalar_tac
    simp only [h1, if_true]
    by_cases h2 : i3 ≥ Slice.len c
    · simp only [h2, hl.mp h2, if_true]
    · simp only [h2, (not_congr hl).mp h2, if_false, h.index_usize_eq hi]
  · simp only [h1, if_false]

theorem scan_prefixes_congr {c c' : Slice Std.U8} (h : Window c c') :
    scan_prefixes c = scan_prefixes c' := by
  unfold scan_prefixes scan_prefixes_loop
  simp only [scan_prefixes_loop.body_congr h]

/-- An input of which no byte exists gives `Truncated`. -/
theorem scan_prefixes_empty (c : Slice Std.U8) (h : c.length = 0) :
    scan_prefixes c = ok (.Err .Truncated) := by
  unfold scan_prefixes scan_prefixes_loop
  rw [loop]
  simp only [scan_prefixes_loop.body]
  have : (0#usize : Std.Usize) < MAX_LEN := by scalar_tac
  have h2 : (0#usize : Std.Usize) ≥ Slice.len c := by scalar_tac
  simp only [this, h2, if_true, Std.bind_ok]

theorem index_from_eq (b : Slice Std.U8) (o : Std.Usize) (ho : o.val ≤ b.length) :
    core.slice.index.Slice.index (core.slice.index.SliceIndexRangeFromUsizeSlice Std.U8) b
      { start := o } = ok (b.drop o) := by
  simp [core.slice.index.Slice.index, core.slice.index.SliceIndexRangeFromUsizeSlice.index, ho]

/-- **Locality of `decode`**: two inputs whose 15 bytes from the respective offsets agree
(the same bytes exist and they are equal) decode to the same result, `Ok` or `Err`. -/
theorem decode_window (bytes bytes' : Slice Std.U8) (offset offset' : Std.Usize)
    (h : (bytes.val.drop offset.val).take 15 = (bytes'.val.drop offset'.val).take 15) :
    decode bytes offset = decode bytes' offset' := by
  unfold decode
  by_cases h1 : offset > Slice.len bytes <;> by_cases h2 : offset' > Slice.len bytes' <;>
    simp only [h1, h2, if_true, if_false]
  · -- `offset` past the end: then no byte exists from `offset'` either
    have hl : bytes'.val.length ≤ offset'.val := by
      have h3 : bytes.val.drop offset.val = [] := List.drop_eq_nil_of_le (by scalar_tac)
      rw [h3, List.take_nil] at h
      have := congrArg List.length h
      simp only [List.length_nil, List.length_take, List.length_drop] at this
      omega
    rw [index_from_eq _ _ (by scalar_tac), Std.bind_ok, scan_prefixes_empty _
      (by simp only [Slice.length, Slice.getElem!_val_drop, List.length_drop]; omega)]
    simp [core.result.Result.Insts.CoreOpsTry.branch,
      core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual]
  · have hl : bytes.val.length ≤ offset.val := by
      have h3 : bytes'.val.drop offset'.val = [] := List.drop_eq_nil_of_le (by scalar_tac)
      rw [h3, List.take_nil] at h
      have := congrArg List.length h
      simp only [List.length_nil, List.length_take, List.length_drop] at this
      omega
    rw [index_from_eq _ _ (by scalar_tac), Std.bind_ok, scan_prefixes_empty _
      (by simp only [Slice.length, Slice.getElem!_val_drop, List.length_drop]; omega)]
    simp [core.result.Result.Insts.CoreOpsTry.branch,
      core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual]
  · have hw : Window (bytes.drop offset) (bytes'.drop offset') := by
      unfold Window; simpa using h
    rw [index_from_eq _ _ (by scalar_tac), index_from_eq _ _ (by scalar_tac), Std.bind_ok,
      Std.bind_ok, scan_prefixes_congr hw]
    simp only [after_prefixes_congr hw]

/-- **Decoding from a 15-byte read**: decoding at `offset` in `bytes` is decoding at 0 in any
buffer that holds exactly the (at most 15) bytes `bytes[offset .. offset + 15]`. -/
theorem decode_eq_decode_window (bytes window : Slice Std.U8) (offset : Std.Usize)
    (hw : window.val = (bytes.val.drop offset.val).take 15) :
    decode bytes offset = decode window 0#usize := by
  apply decode_window
  rw [hw]
  simp

end ldb_core.ldb_x86.decode
