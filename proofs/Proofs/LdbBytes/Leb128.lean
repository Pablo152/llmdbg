/-
Proofs about the Aeneas translation of `core/ldb-bytes/src/leb128.rs`
(`Generated/LdbBytes.lean`, namespace `ldb_core.ldb_bytes.leb128`).

* L1 (totality): `read_unsigned_total`, `read_signed_total`, `write_unsigned_total`,
  `write_signed_total`.
* L2 (round trip): `read_unsigned_spec`, `read_signed_spec`, `write_unsigned_spec`,
  `write_signed_spec`, and their compositions `roundtrip_unsigned`, `roundtrip_signed`.

`f x ⦃ p ⦄` is Aeneas' total-correctness triple: `f x` terminates, does not fail
(no panic, overflow or out-of-bounds access), and its result satisfies `p`.
`exists_ok_of_spec` turns it into the plain statement `∃ r, f x = ok r ∧ p r`.
-/
import Proofs.LdbBytes.Leb128Lemmas

open Aeneas Aeneas.Std Result ControlFlow
open ldb_core.ldb_bytes.leb128.Spec

namespace ldb_core.ldb_bytes.leb128

/-! ## Loops: body specifications and loop-level specifications -/

theorem read_unsigned_body_total (buf : Slice Std.U8) (start : Nat) (result : Std.U64) (shift : Std.U32) (pos : Std.Usize)
  (hs : shift.val ≤ 63) (hp : start ≤ pos.val) :
  read_unsigned_loop.body buf result shift pos ⦃ r =>
    match r with
    | .done (.Ok (_, p)) => start < p.val ∧ p.val ≤ buf.length
    | .done (.Err _) => True
    | .cont (_, s', p') => (s'.val ≤ 63 ∧ start ≤ p'.val) ∧ buf.length - p'.val < buf.length - pos.val ⦄ := by
  unfold read_unsigned_loop.body
  step*

theorem read_unsigned_total (buf : Slice Std.U8) (start : Std.Usize) :
  read_unsigned buf start ⦃ r =>
    match r with
    | .Ok (_, p) => start.val < p.val ∧ p.val ≤ buf.length
    | .Err _ => True ⦄ := by
  unfold read_unsigned read_unsigned_loop
  apply loop.spec_decr_nat (fun (_, _, p) => buf.length - p.val)
    (fun (_, s, p) => s.val ≤ 63 ∧ start.val ≤ p.val)
  · rintro ⟨r, s, p⟩ ⟨h1, h2⟩
    apply WP.spec_mono (read_unsigned_body_total buf start.val r s p h1 h2)
    rintro (_ | ⟨_ | _⟩) <;> simp
  · simp

set_option linter.unusedTactic false in
theorem read_signed_body_total (buf : Slice Std.U8) (start : Nat) (result : Std.U64) (shift : Std.U32) (pos : Std.Usize)
  (hs : shift.val ≤ 63) (hp : start ≤ pos.val) :
  read_signed_loop.body buf result shift pos ⦃ r =>
    match r with
    | .done (.Ok (_, p)) => start < p.val ∧ p.val ≤ buf.length
    | .done (.Err _) => True
    | .cont (_, s', p') => (s'.val ≤ 63 ∧ start ≤ p'.val) ∧ buf.length - p'.val < buf.length - pos.val ⦄ := by
  unfold read_signed_loop.body
  step*
  -- `step*` stops at the `if` that computes the sign extension; split it by hand.
  all_goals (split <;> step* <;> (try split) <;> step*)

def ReadUInv (buf : Slice Std.U8) (pre suf : List Std.U8) (v : Nat)
    (st : Std.U64 × Std.U32 × Std.Usize) : Prop :=
  let (result, shift, pos) := st
  shift.val % 7 = 0 ∧ shift.val ≤ 63 ∧ pos.val = pre.length + shift.val / 7 ∧
  result.val = v % 2^shift.val ∧ buf.val.drop pos.val = encodeU (v / 2^shift.val) ++ suf

theorem read_unsigned_body_spec (buf : Slice Std.U8) (pre suf : List Std.U8) (v : Std.U64)
    (hbuf : buf.val = pre ++ encodeU v.val ++ suf)
    (result : Std.U64) (shift : Std.U32) (pos : Std.Usize)
    (hinv : ReadUInv buf pre suf v.val (result, shift, pos)) :
    read_unsigned_loop.body buf result shift pos ⦃ r =>
      match r with
      | .done y => (match y with
        | .Ok (x, n) => x = v ∧ n.val = pre.length + (encodeU v.val).length
        | .Err _ => False)
      | .cont st => ReadUInv buf pre suf v.val st ∧
          buf.length - st.2.2.val < buf.length - pos.val ⦄ := by
  obtain ⟨h7, h63, hpos, hres, hdrop⟩ := hinv
  have hv : v.val < 2^64 := by scalar_tac
  have hlenbuf : (buf.val).length = pre.length + (encodeU v.val).length + suf.length := by
    simp [hbuf]; omega
  have hlenw := congrArg List.length hdrop
  simp only [List.length_drop, List.length_append] at hlenw
  have hten := encodeU_length_le_ten hv
  by_cases hw : v.val / 2^shift.val < 128
  · rw [encodeU_of_lt hw] at hdrop
    obtain ⟨hpl, hbyte⟩ := getElem_of_drop_eq_cons hdrop
    unfold read_unsigned_loop.body
    have hb : ((↑buf : List Std.U8)[pos.val]).val = v.val / 2^shift.val := by
      rw [hbyte, mkByte_val]; exact Nat.mod_eq_of_lt (by omega)
    have key := acc_done v.val shift.val hv hw
    have hl1 : (encodeU (v.val / 2^shift.val)).length = 1 := by simp [encodeU_of_lt hw]
    step*
  · have hw' : 128 ≤ v.val / 2^shift.val := by omega
    rw [encodeU_of_ge hw', List.cons_append] at hdrop
    obtain ⟨hpl, hbyte⟩ := getElem_of_drop_eq_cons hdrop
    have hb : ((↑buf : List Std.U8)[pos.val]).val = v.val / 2^shift.val % 128 + 128 := by
      have := Nat.mod_lt (v.val / 2^shift.val) (show 128 > 0 by decide)
      rw [hbyte, mkByte_val]; exact Nat.mod_eq_of_lt (by omega)
    have hl2 := encodeU_length_pos (v.val / 2^shift.val / 128)
    rw [encodeU_of_ge hw'] at hlenw
    simp only [List.length_cons] at hlenw
    have hs56 : shift.val ≤ 56 := by omega
    have key := acc_step v.val shift.val hv
    have hdrop' := drop_succ_of_drop_eq_cons hdrop
    rw [Nat.div_div_eq_div_mul, show (128 : Nat) = 2^7 from rfl, ← pow_add] at hdrop'
    unfold read_unsigned_loop.body
    step*
    have hlow : low.val = v.val / 2^shift.val % 128 := by
      simp [low_post, i1_post, byte_post, hb]
    simp only [ReadUInv, Slice.length]
    refine ⟨⟨by omega, by omega, by omega, ?_, ?_⟩, by omega⟩
    · rw [result1_post, UScalar.val_or, i2_post, hres, hlow, U64_size_eq, shift1_post]
      exact key
    · rw [pos1_post, shift1_post]; exact hdrop'

theorem read_unsigned_spec (buf : Slice Std.U8) (pre suf : List Std.U8) (v : Std.U64)
    (start : Std.Usize) (hbuf : buf.val = pre ++ encodeU v.val ++ suf)
    (hstart : start.val = pre.length) :
    read_unsigned buf start ⦃ r =>
      match r with
      | .Ok (x, n) => x = v ∧ n.val = start.val + (encodeU v.val).length
      | .Err _ => False ⦄ := by
  unfold read_unsigned read_unsigned_loop
  apply loop.spec_decr_nat (fun st => buf.length - st.2.2.val) (ReadUInv buf pre suf v.val)
  · rintro ⟨r, s, p⟩ hinv
    apply WP.spec_mono (read_unsigned_body_spec buf pre suf v hbuf r s p hinv)
    rintro (_ | ⟨_ | _⟩) <;> simp [hstart]
  · simp [ReadUInv, hstart, hbuf, Nat.mod_one]

theorem write_unsigned_body_spec (out0 : alloc.vec.Vec Std.U8) (v0 : Std.U64)
    (h0 : out0.val.length + (encodeU v0.val).length ≤ Usize.max)
    (out : alloc.vec.Vec Std.U8) (w : Std.U64)
    (hinv : out.val ++ encodeU w.val = out0.val ++ encodeU v0.val) :
    write_unsigned_loop.body out w ⦃ r =>
      match r with
      | .done (o, w') => o.val ++ encodeU w'.val = out0.val ++ encodeU v0.val ∧ w'.val < 128
      | .cont (o, w') => o.val ++ encodeU w'.val = out0.val ++ encodeU v0.val ∧ w'.val < w.val ⦄ := by
  have hlen := congrArg List.length hinv
  simp only [List.length_append] at hlen
  have hpos := encodeU_length_pos w.val
  unfold write_unsigned_loop.body
  step*
  have hw : 128 ≤ w.val := by scalar_tac
  have hi1 : i1.val = w.val % 128 := by
    simp [i1_post, i_post, UScalar.cast_val_eq]; omega
  have hi2 : i2 = mkByte (w.val % 128 + 128) := by
    rw [UScalar.eq_equiv, mkByte_val, i2_post, UScalar.val_or, hi1]
    simp only [UScalar.ofNatCore_val_eq]
    rw [byte_or_128 _ (Nat.mod_lt _ (by decide))]
    omega
  have hv1 : v1.val = w.val / 128 := by rw [v1_post, Nat.shiftRight_eq_div_pow]
  refine ⟨?_, by omega⟩
  rw [out1_post, hv1, hi2, List.append_assoc, List.singleton_append, ← encodeU_of_ge hw, hinv]

theorem write_unsigned_spec (value : Std.U64) (out : alloc.vec.Vec Std.U8)
    (h : out.val.length + (encodeU value.val).length ≤ Usize.max) :
    write_unsigned value out ⦃ out' => out'.val = out.val ++ encodeU value.val ⦄ := by
  unfold write_unsigned write_unsigned_loop
  apply WP.spec_bind (Pₘ := fun (o, w) => o.val ++ encodeU w.val = out.val ++ encodeU value.val ∧ w.val < 128)
  · apply loop.spec_decr_nat (fun st => st.2.val)
      (fun (o, w) => o.val ++ encodeU w.val = out.val ++ encodeU value.val)
    · rintro ⟨o, w⟩ hinv
      apply WP.spec_mono (write_unsigned_body_spec out value h o w hinv)
      rintro (_ | _) <;> simp
    · simp
  · rintro ⟨o, w⟩ ⟨hinv, hw⟩
    have hlen := congrArg List.length hinv
    simp only [List.length_append, encodeU_of_lt hw, List.length_singleton] at hlen
    step*
    have hi : i = mkByte w.val := by
      rw [UScalar.eq_equiv, mkByte_val, i_post, UScalar.cast_val_eq]; simp
    rw [out'_post, hi, ← hinv, encodeU_of_lt hw]

def ReadSInv (buf : Slice Std.U8) (pre suf : List Std.U8) (v : Int)
    (st : Std.U64 × Std.U32 × Std.Usize) : Prop :=
  let (result, shift, pos) := st
  shift.val % 7 = 0 ∧ shift.val ≤ 63 ∧ pos.val = pre.length + shift.val / 7 ∧
  result.val = (v % 2^shift.val).toNat ∧ buf.val.drop pos.val = encodeS (v / 2^shift.val) ++ suf

theorem read_signed_body_spec (buf : Slice Std.U8) (pre suf : List Std.U8) (v : Std.I64)
    (hbuf : buf.val = pre ++ encodeS v.val ++ suf)
    (result : Std.U64) (shift : Std.U32) (pos : Std.Usize)
    (hinv : ReadSInv buf pre suf v.val (result, shift, pos)) :
    read_signed_loop.body buf result shift pos ⦃ r =>
      match r with
      | .done y => (match y with
        | .Ok (x, n) => x = v ∧ n.val = pre.length + (encodeS v.val).length
        | .Err _ => False)
      | .cont st => ReadSInv buf pre suf v.val st ∧
          buf.length - st.2.2.val < buf.length - pos.val ⦄ := by
  obtain ⟨h7, h63, hpos, hres, hdrop⟩ := hinv
  have hv1 : -2^63 ≤ v.val := by scalar_tac
  have hv2 : v.val < 2^63 := by scalar_tac
  have hlenbuf : (buf.val).length = pre.length + (encodeS v.val).length + suf.length := by
    simp [hbuf]; omega
  have hlenw := congrArg List.length hdrop
  simp only [List.length_drop, List.length_append] at hlenw
  have hten := encodeS_length_le_ten hv1 hv2
  by_cases hw : -64 ≤ v.val / 2^shift.val ∧ v.val / 2^shift.val < 64
  · rw [encodeS_of_small hw] at hdrop
    obtain ⟨hpl, hbyte⟩ := getElem_of_drop_eq_cons hdrop
    have hl1 : (encodeS (v.val / 2^shift.val)).length = 1 := by simp [encodeS_of_small hw]
    have hlen : pos.val + 1 = pre.length + (encodeS v.val).length := by
      clear hbuf hdrop hbyte; omega
    have hb : ((↑buf : List Std.U8)[pos.val]).val = (v.val / 2^shift.val % 128).toNat := by
      have := Int.emod_lt_of_pos (v.val / 2^shift.val) (show (0 : Int) < 128 by decide)
      rw [hbyte, mkByte_val]; exact Nat.mod_eq_of_lt (by omega)
    have hb128 : ((↑buf : List Std.U8)[pos.val]).val &&& 128 = 0 := by
      rw [hb]; apply lt_128_and_128
      have := Int.emod_lt_of_pos (v.val / 2^shift.val) (show (0 : Int) < 128 by decide)
      omega
    by_cases hs : shift.val = 63
    · have key := accS63 v.val hv1 hv2
      have hfin := finS63 v.val hv1 hv2
      have hlow := low63 v.val hv1 hv2
      rw [hs] at hres hb
      unfold read_signed_loop.body
      step*
      all_goals (have hlowv : low.val = (v.val / 2^63 % 128).toNat := (by
        have hlt : (v.val / 2^63 % 128).toNat < 128 := by omega
        rw [low_post, U8.cast_U64_val_eq, i1_post, UScalar.val_and, byte_post, hb]
        simp only [UScalar.ofNatCore_val_eq, and_127, Nat.mod_eq_of_lt hlt]))
      · rename_i hne1 hne2
        simp only [bne_iff_ne, ne_eq, UScalar.eq_equiv, UScalar.ofNatCore_val_eq, hlowv] at hne1 hne2
        omega
      all_goals (
        have hr1 : result1.val = (v.val % 2^64).toNat := (by
          rw [result1_post, UScalar.val_or, i2_post, hres, hlowv, U64_size_eq]; exact key)
        have hn : ¬ shift1 < 64#u32 := (by rw [UScalar.lt_equiv, shift1_post]; simp)
        simp only [hn, ↓reduceIte]
        step*
        refine ⟨?_, by omega⟩
        rw [IScalar.eq_equiv, i4_post, UScalar.hcast_val_eq, hr1]
        simpa using hfin)
    · have hs56 : shift.val ≤ 56 := by omega
      have key := accS v.val shift.val hs56
      unfold read_signed_loop.body
      step*
      have hr1 : result1.val = (v.val % 2^(shift.val+7)).toNat := by
        rw [result1_post, UScalar.val_or, i2_post, hres, low_post, U8.cast_U64_val_eq, i1_post,
          UScalar.val_and, byte_post, hb, U64_size_eq]
        have hlt : (v.val / 2^shift.val % 128).toNat < 128 := by
          have := Int.emod_lt_of_pos (v.val / 2^shift.val) (show (0 : Int) < 128 by decide)
          omega
        simp only [UScalar.ofNatCore_val_eq, and_127, Nat.mod_eq_of_lt hlt]
        exact key
      have hlt64 : shift1 < 64#u32 := by
        rw [UScalar.lt_equiv, shift1_post]; simp; omega
      simp only [hlt64, ↓reduceIte]
      step*
      have hx : x.val = (v.val / 2^shift.val % 128).toNat &&& 64 := by
        rw [x_post, UScalar.val_and, byte_post, hb]; rfl
      by_cases hneg : v.val / 2^shift.val < 0
      · obtain ⟨hz, hbm⟩ := finS_neg v.val shift.val hs56 hv1 hw.1 hneg
        have hc : (x != 0#u8) = true := by
          simp [hx, hz]
        simp only [hc, ↓reduceIte]
        step*
        refine ⟨?_, by omega⟩
        rw [IScalar.eq_equiv, i4_post, UScalar.hcast_val_eq, UScalar.val_or, hr1, x_post,
          shift1_post, U64_size_eq, show U64.rMax = 2^64 - 1 from rfl]
        simpa using hbm
      · obtain ⟨hz, hbm⟩ := finS_nonneg v.val shift.val hv2 (by omega) hw.2
        have hc : ¬ (x != 0#u8) = true := by
          simp [UScalar.eq_equiv, hx, hz]
        simp only [hc, Bool.false_eq_true, ↓reduceIte]
        step*
        refine ⟨?_, by omega⟩
        rw [IScalar.eq_equiv, i4_post, UScalar.hcast_val_eq, hr1]
        simpa using hbm
  · rw [encodeS_of_big hw, List.cons_append] at hdrop
    obtain ⟨hpl, hbyte⟩ := getElem_of_drop_eq_cons hdrop
    have hlt := Int.emod_lt_of_pos (v.val / 2^shift.val) (show (0 : Int) < 128 by decide)
    have hb : ((↑buf : List Std.U8)[pos.val]).val = (v.val / 2^shift.val % 128).toNat + 128 := by
      rw [hbyte, mkByte_val]; exact Nat.mod_eq_of_lt (by omega)
    have hl2 := encodeS_length_pos (v.val / 2^shift.val / 128)
    rw [encodeS_of_big hw] at hlenw
    simp only [List.length_cons] at hlenw
    have hs56 : shift.val ≤ 56 := by clear hbuf hdrop hbyte; omega
    have key := accS v.val shift.val hs56
    have hdrop' := drop_succ_of_drop_eq_cons hdrop
    rw [Int.ediv_ediv_of_nonneg (by positivity),
      show (2 : Int)^shift.val * 128 = 2^(shift.val + 7) by rw [pow_add]; norm_num] at hdrop'
    unfold read_signed_loop.body
    step*
    have hlow : low.val = (v.val / 2^shift.val % 128).toNat := by
      have hlt' : (v.val / 2^shift.val % 128).toNat < 128 := by omega
      rw [low_post, U8.cast_U64_val_eq, i1_post, UScalar.val_and, byte_post, hb]
      simp only [UScalar.ofNatCore_val_eq, and_127]
      omega
    simp only [ReadSInv, Slice.length]
    refine ⟨⟨by omega, by omega, by omega, ?_, ?_⟩, by omega⟩
    · rw [result1_post, UScalar.val_or, i2_post, hres, hlow, U64_size_eq, shift1_post]
      exact key
    · rw [pos1_post, shift1_post]; exact hdrop'

theorem read_signed_spec (buf : Slice Std.U8) (pre suf : List Std.U8) (v : Std.I64)
    (start : Std.Usize) (hbuf : buf.val = pre ++ encodeS v.val ++ suf)
    (hstart : start.val = pre.length) :
    read_signed buf start ⦃ r =>
      match r with
      | .Ok (x, n) => x = v ∧ n.val = start.val + (encodeS v.val).length
      | .Err _ => False ⦄ := by
  unfold read_signed read_signed_loop
  apply loop.spec_decr_nat (fun st => buf.length - st.2.2.val) (ReadSInv buf pre suf v.val)
  · rintro ⟨r, s, p⟩ hinv
    apply WP.spec_mono (read_signed_body_spec buf pre suf v hbuf r s p hinv)
    rintro (_ | ⟨_ | _⟩) <;> simp [hstart]
  · simp [ReadSInv, hstart, hbuf]

theorem write_signed_body_spec (out0 : alloc.vec.Vec Std.U8) (v0 : Std.I64)
    (h0 : out0.val.length + (encodeS v0.val).length ≤ Usize.max)
    (out : alloc.vec.Vec Std.U8) (w : Std.I64)
    (hinv : out.val ++ encodeS w.val = out0.val ++ encodeS v0.val) :
    write_signed_loop.body out w ⦃ r =>
      match r with
      | .done (o, w') => o.val ++ encodeS w'.val = out0.val ++ encodeS v0.val ∧
          -64 ≤ w'.val ∧ w'.val < 64
      | .cont (o, w') => o.val ++ encodeS w'.val = out0.val ++ encodeS v0.val ∧
          w'.val.natAbs < w.val.natAbs ⦄ := by
  have hlen := congrArg List.length hinv
  simp only [List.length_append] at hlen
  have hpos := encodeS_length_pos w.val
  unfold write_signed_loop.body
  step*
  all_goals (
    rename_i hcond
    have hi1 : i1.val = (w.val % 128).toNat := (by
      rw [i1_post, IScalar.hcast_val_eq, i_post, I64_and_127]; simp; omega)
    have hi2 : i2 = mkByte ((w.val % 128).toNat + 128) := (by
      rw [UScalar.eq_equiv, mkByte_val, i2_post, UScalar.val_or, hi1]
      simp only [UScalar.ofNatCore_val_eq]
      rw [byte_or_128 _ (by omega)]
      omega)
    have hv1 : v1.val = w.val / 128 := (by rw [v1_post, Int.shiftRight_eq_div_pow]; rfl)
    have hbig : ¬(-64 ≤ w.val ∧ w.val < 64) := (by scalar_tac)
    refine ⟨?_, by omega⟩
    rw [out1_post, hv1, hi2, List.append_assoc, List.singleton_append, ← encodeS_of_big hbig, hinv])

theorem write_signed_spec (value : Std.I64) (out : alloc.vec.Vec Std.U8)
    (h : out.val.length + (encodeS value.val).length ≤ Usize.max) :
    write_signed value out ⦃ out' => out'.val = out.val ++ encodeS value.val ⦄ := by
  unfold write_signed write_signed_loop
  apply WP.spec_bind (Pₘ := fun (o, w) => o.val ++ encodeS w.val = out.val ++ encodeS value.val ∧
    -64 ≤ w.val ∧ w.val < 64)
  · apply loop.spec_decr_nat (fun st => st.2.val.natAbs)
      (fun (o, w) => o.val ++ encodeS w.val = out.val ++ encodeS value.val)
    · rintro ⟨o, w⟩ hinv
      apply WP.spec_mono (write_signed_body_spec out value h o w hinv)
      rintro (_ | _) <;> simp
    · simp
  · rintro ⟨o, w⟩ ⟨hinv, hw⟩
    have hlen := congrArg List.length hinv
    simp only [List.length_append, encodeS_of_small hw, List.length_singleton] at hlen
    step*
    have hi : i1 = mkByte (w.val % 128).toNat := by
      rw [UScalar.eq_equiv, mkByte_val, i1_post, IScalar.hcast_val_eq, i_post, I64_and_127]
      simp; omega
    rw [out'_post, hi, ← hinv, encodeS_of_small hw]


/-! ## Main results -/

/-- A total-correctness triple, stated without the WP notation. -/
theorem exists_ok_of_spec {α : Type} {m : Result α} {p : α → Prop} (h : m ⦃ p ⦄) :
    ∃ x, m = ok x ∧ p x := by
  cases m using Result.cases with
  | ret x => exact ⟨x, rfl, by simpa using h⟩
  | vis e k => simp at h
  | div => simp at h

/-! ### L1: totality -/

theorem read_signed_total (buf : Slice Std.U8) (start : Std.Usize) :
  read_signed buf start ⦃ r =>
    match r with
    | .Ok (_, p) => start.val < p.val ∧ p.val ≤ buf.length
    | .Err _ => True ⦄ := by
  unfold read_signed read_signed_loop
  apply loop.spec_decr_nat (fun (_, _, p) => buf.length - p.val)
    (fun (_, s, p) => s.val ≤ 63 ∧ start.val ≤ p.val)
  · rintro ⟨r, s, p⟩ ⟨h1, h2⟩
    apply WP.spec_mono (read_signed_body_total buf start.val r s p h1 h2)
    rintro (_ | ⟨_ | _⟩) <;> simp
  · simp

/-- `read_unsigned` never fails or diverges, and on success the new offset is past `start`
and within the buffer. -/
theorem read_unsigned_total' (buf : Slice Std.U8) (start : Std.Usize) :
    ∃ r, read_unsigned buf start = ok r ∧
      ∀ v pos, r = .Ok (v, pos) → start.val < pos.val ∧ pos.val ≤ buf.length := by
  obtain ⟨r, hr, hp⟩ := exists_ok_of_spec (read_unsigned_total buf start)
  refine ⟨r, hr, ?_⟩
  rintro v pos rfl; exact hp

theorem read_signed_total' (buf : Slice Std.U8) (start : Std.Usize) :
    ∃ r, read_signed buf start = ok r ∧
      ∀ v pos, r = .Ok (v, pos) → start.val < pos.val ∧ pos.val ≤ buf.length := by
  obtain ⟨r, hr, hp⟩ := exists_ok_of_spec (read_signed_total buf start)
  refine ⟨r, hr, ?_⟩
  rintro v pos rfl; exact hp

/-- The writers can only fail when the vector would outgrow `usize::MAX` elements, so they
are total for every vector with room for the ten bytes of the longest encoding. -/
theorem write_unsigned_total (value : Std.U64) (out : alloc.vec.Vec Std.U8)
    (h : out.val.length + 10 ≤ Usize.max) :
    ∃ out', write_unsigned value out = ok out' ∧ out'.val = out.val ++ encodeU value.val :=
  exists_ok_of_spec (write_unsigned_spec value out (by
    have := encodeU_length_le_ten (w := value.val) (by scalar_tac); omega))

theorem write_signed_total (value : Std.I64) (out : alloc.vec.Vec Std.U8)
    (h : out.val.length + 10 ≤ Usize.max) :
    ∃ out', write_signed value out = ok out' ∧ out'.val = out.val ++ encodeS value.val :=
  exists_ok_of_spec (write_signed_spec value out (by
    have := encodeS_length_le_ten (w := value.val) (by scalar_tac) (by scalar_tac); omega))

/-! ### L2: round trips -/

/-- Writing `v` after the existing contents of `out`, then reading at the old end of `out`
from any buffer that holds the result followed by arbitrary bytes, gives back `v` and the
offset just past the encoding. -/
theorem roundtrip_unsigned (v : Std.U64) (out : alloc.vec.Vec Std.U8) (suffix : List Std.U8)
    (h : out.val.length + 10 ≤ Usize.max) :
    ∃ out', write_unsigned v out = ok out' ∧
      ∀ (buf : Slice Std.U8) (start : Std.Usize),
        buf.val = out'.val ++ suffix → start.val = out.val.length →
        ∃ pos : Std.Usize, pos.val = out'.val.length ∧
          read_unsigned buf start = ok (.Ok (v, pos)) := by
  obtain ⟨out', hw, hval⟩ := write_unsigned_total v out h
  refine ⟨out', hw, fun buf start hbuf hstart => ?_⟩
  obtain ⟨r, hr, hp⟩ := exists_ok_of_spec
    (read_unsigned_spec buf out.val suffix v start (by rw [hbuf, hval]) hstart)
  match r, hp with
  | .Ok (x, pos), ⟨hx, hpos⟩ =>
    exact ⟨pos, by rw [hpos, hval, hstart, List.length_append], by rw [hr, hx]⟩

theorem roundtrip_signed (v : Std.I64) (out : alloc.vec.Vec Std.U8) (suffix : List Std.U8)
    (h : out.val.length + 10 ≤ Usize.max) :
    ∃ out', write_signed v out = ok out' ∧
      ∀ (buf : Slice Std.U8) (start : Std.Usize),
        buf.val = out'.val ++ suffix → start.val = out.val.length →
        ∃ pos : Std.Usize, pos.val = out'.val.length ∧
          read_signed buf start = ok (.Ok (v, pos)) := by
  obtain ⟨out', hw, hval⟩ := write_signed_total v out h
  refine ⟨out', hw, fun buf start hbuf hstart => ?_⟩
  obtain ⟨r, hr, hp⟩ := exists_ok_of_spec
    (read_signed_spec buf out.val suffix v start (by rw [hbuf, hval]) hstart)
  match r, hp with
  | .Ok (x, pos), ⟨hx, hpos⟩ =>
    exact ⟨pos, by rw [hpos, hval, hstart, List.length_append], by rw [hr, hx]⟩

/-- The minimal form: encode into an empty vector and decode it from offset 0. -/
theorem roundtrip_unsigned_empty (v : Std.U64) :
    ∃ out, write_unsigned v (alloc.vec.Vec.new Std.U8) = ok out ∧
      read_unsigned out.slice 0#usize = ok (.Ok (v, out.len)) := by
  have h10 : (alloc.vec.Vec.new Std.U8).val.length + 10 ≤ Usize.max := by simp; scalar_tac
  obtain ⟨out, hw, hr⟩ := roundtrip_unsigned v _ [] h10
  refine ⟨out, hw, ?_⟩
  obtain ⟨pos, hpos, hread⟩ := hr out.slice 0#usize (by simp [alloc.vec.Vec.val]) (by simp)
  rw [hread]
  have : pos = out.len := by rw [UScalar.eq_equiv, hpos, alloc.vec.Vec.len_val]
  rw [this]

theorem roundtrip_signed_empty (v : Std.I64) :
    ∃ out, write_signed v (alloc.vec.Vec.new Std.U8) = ok out ∧
      read_signed out.slice 0#usize = ok (.Ok (v, out.len)) := by
  have h10 : (alloc.vec.Vec.new Std.U8).val.length + 10 ≤ Usize.max := by simp; scalar_tac
  obtain ⟨out, hw, hr⟩ := roundtrip_signed v _ [] h10
  refine ⟨out, hw, ?_⟩
  obtain ⟨pos, hpos, hread⟩ := hr out.slice 0#usize (by simp [alloc.vec.Vec.val]) (by simp)
  rw [hread]
  have : pos = out.len := by rw [UScalar.eq_equiv, hpos, alloc.vec.Vec.len_val]
  rw [this]

/-! ## The totality theorems as `@[step]` lemmas, for the crates that read LEB128 -/

/-- Needed by `step*` to split a `match` on a `Result` with an unused error binder. -/
instance : Nonempty Error := ⟨.Truncated⟩

/-- `read_unsigned` as a `@[step]` lemma: total, and on success the offset moves forward and
stays inside the buffer. -/
@[step]
theorem read_unsigned_spec' (buf : Slice Std.U8) (start : Std.Usize) :
    read_unsigned buf start ⦃ (r : core.result.Result (Std.U64 × Std.Usize) Error) =>
      match r with
      | .Ok (_, p) => start.val < p.val ∧ p.val ≤ buf.length
      | .Err _ => True ⦄ :=
  read_unsigned_total buf start

/-- `read_signed` as a `@[step]` lemma (see `read_unsigned_spec'`). -/
@[step]
theorem read_signed_spec' (buf : Slice Std.U8) (start : Std.Usize) :
    read_signed buf start ⦃ (r : core.result.Result (Std.I64 × Std.Usize) Error) =>
      match r with
      | .Ok (_, p) => start.val < p.val ∧ p.val ≤ buf.length
      | .Err _ => True ⦄ :=
  read_signed_total buf start

end ldb_core.ldb_bytes.leb128
