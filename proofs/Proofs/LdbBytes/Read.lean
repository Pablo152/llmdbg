/-
Proofs about the Aeneas translation of `core/ldb-bytes/src/read.rs`
(`Generated/LdbBytes.lean`, namespace `ldb_core.ldb_bytes.read`).

Every function of the module gets a `@[step]` specification `f args ⦃ r => … ⦄`. The triple
is total correctness, so each of these is the L1 statement (no panic, no overflow, no
out-of-bounds access, termination) for *all* inputs: there are no preconditions. The
postcondition matches on the returned `Result`:

* `Ok`: the bytes touched lie inside the buffer, and the value is the expected one
  (little-endian value of the bytes, the exact sub-list, the string up to the first NUL);
* `Err`: the request really was out of bounds, so `Err` is returned exactly when it should be.

Because they are `@[step]`, `step*` uses them automatically in any later proof about code
that calls `ldb_bytes::read` (the ELF parser, and later DWARF and friends).
-/
import Generated.LdbBytes
import Proofs.Common

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_bytes.read

/-- `step*` splits a `match r with | .Ok x => … | .Err _ => …` by proving that one of the
branches applies; for a branch whose bound variable is unused, `simp` reduces that to
`Nonempty Error` and needs this instance to close it. Without it `step*` fails with
"Could not prove: Eq.mpr …". -/
instance : Nonempty Error := ⟨.OutOfBounds⟩

/-- **`range_end`**: `Ok (off + len)` iff `off..off+len` is inside `buf`. -/
@[step]
theorem range_end.spec (buf : Slice Std.U8) (off len : Std.Usize) :
    range_end buf off len ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok e => e.val = off.val + len.val ∧ e.val ≤ buf.length
      | .Err _ => buf.length < off.val + len.val ⦄ := by
  unfold range_end
  step*

/-- **`u8_at`**: the byte at `off`, or `Err` iff `off` is past the end. -/
@[step]
theorem u8_at.spec (buf : Slice Std.U8) (off : Std.Usize) :
    u8_at buf off ⦃ (r : core.result.Result Std.U8 Error) =>
      match r with
      | .Ok b => off.val < buf.length ∧ b = buf.val[off.val]!
      | .Err _ => buf.length ≤ off.val ⦄ := by
  unfold u8_at
  step*
  rename_i h
  exact ⟨by scalar_tac, by rw [i1_post]; exact (getElem!_pos (↑buf : List Std.U8) off.val _).symm⟩

/-- **`u16_le`**: the little-endian `u16` at `off`. -/
@[step]
theorem u16_le.spec (buf : Slice Std.U8) (off : Std.Usize) :
    u16_le buf off ⦃ (r : core.result.Result Std.U16 Error) =>
      match r with
      | .Ok v => off.val + 2 ≤ buf.length ∧
          v.val = buf.val[off.val]!.val + 2^8 * buf.val[off.val + 1]!.val
      | .Err _ => buf.length < off.val + 2 ⦄ := by
  unfold u16_le
  step* by agrind
  have hb : off.val + 2 ≤ buf.length := by agrind
  refine ⟨hb, ?_⟩
  have h0 : (↑buf : List U8)[off.val]! = i := by rw [i_post]; exact getElem!_pos _ _ _
  have h1 : (↑buf : List U8)[off.val + 1]! = i2 := by
    rw [i2_post, ← i1_post]; exact getElem!_pos _ _ _
  rw [i4_post, UScalar.val_or, i3_post, b0_post, b1_post, U8.cast_U16_val_eq, U8.cast_U16_val_eq,
    h0, h1, show U16.size = 2^16 by simp [U16.size, U16.numBits]]
  exact or_shl_eq_add i.val i2.val 8 16 (by scalar_tac) (by scalar_tac)

/-- The value of three little-endian bytes. -/
def le24 (l : List Std.U8) (off : Nat) : Nat :=
  l[off]!.val + 2^8 * l[off + 1]!.val + 2^16 * l[off + 2]!.val

/-- **`u24_le`**: the little-endian 24-bit number at `off`. -/
@[step]
theorem u24_le.spec (buf : Slice Std.U8) (off : Std.Usize) :
    u24_le buf off ⦃ (r : core.result.Result Std.U32 Error) =>
      match r with
      | .Ok v => off.val + 3 ≤ buf.length ∧ v.val = le24 buf.val off.val
      | .Err _ => buf.length < off.val + 3 ⦄ := by
  unfold u24_le
  step* by agrind
  have hb : off.val + 3 ≤ buf.length := by agrind
  refine ⟨hb, ?_⟩
  have h0 : (↑buf : List U8)[off.val]! = i := by rw [i_post]; exact getElem!_pos _ _ _
  have h1 : (↑buf : List U8)[off.val + 1]! = i2 := by
    rw [i2_post, ← i1_post]; exact getElem!_pos _ _ _
  have h2 : (↑buf : List U8)[off.val + 2]! = i4 := by
    rw [i4_post, ← i3_post]; exact getElem!_pos _ _ _
  have hs : U32.size = 2^32 := by simp [U32.size, U32.numBits]
  have e6 : i6.val = i.val + 2^8 * i2.val := by
    rw [i6_post, UScalar.val_or, i5_post, b0_post, b1_post, U8.cast_U32_val_eq,
      U8.cast_U32_val_eq, hs]
    exact or_shl_eq_add _ _ 8 32 (by scalar_tac) (by scalar_tac)
  rw [i8_post, UScalar.val_or, i7_post, b2_post, U8.cast_U32_val_eq, hs,
    or_shl_eq_add _ _ 16 32 (by scalar_tac) (by scalar_tac), e6, le24, h0, h1, h2]

/-- The value of four little-endian bytes. -/
def le32 (l : List Std.U8) (off : Nat) : Nat :=
  l[off]!.val + 2^8 * l[off + 1]!.val + 2^16 * l[off + 2]!.val + 2^24 * l[off + 3]!.val

/-- **`u32_le`**: the little-endian `u32` at `off`. -/
@[step]
theorem u32_le.spec (buf : Slice Std.U8) (off : Std.Usize) :
    u32_le buf off ⦃ (r : core.result.Result Std.U32 Error) =>
      match r with
      | .Ok v => off.val + 4 ≤ buf.length ∧ v.val = le32 buf.val off.val
      | .Err _ => buf.length < off.val + 4 ⦄ := by
  unfold u32_le
  step* by agrind
  have hb : off.val + 4 ≤ buf.length := by agrind
  refine ⟨hb, ?_⟩
  have h0 : (↑buf : List U8)[off.val]! = i := by rw [i_post]; exact getElem!_pos _ _ _
  have h1 : (↑buf : List U8)[off.val + 1]! = i2 := by
    rw [i2_post, ← i1_post]; exact getElem!_pos _ _ _
  have h2 : (↑buf : List U8)[off.val + 2]! = i4 := by
    rw [i4_post, ← i3_post]; exact getElem!_pos _ _ _
  have h3 : (↑buf : List U8)[off.val + 3]! = i6 := by
    rw [i6_post, ← i5_post]; exact getElem!_pos _ _ _
  have hs : U32.size = 2^32 := by simp [U32.size, U32.numBits]
  have e8 : i8.val = i.val + 2^8 * i2.val := by
    rw [i8_post, UScalar.val_or, i7_post, b0_post, b1_post, U8.cast_U32_val_eq,
      U8.cast_U32_val_eq, hs]
    exact or_shl_eq_add _ _ 8 32 (by scalar_tac) (by scalar_tac)
  have e10 : i10.val = i8.val + 2^16 * i4.val := by
    rw [i10_post, UScalar.val_or, i9_post, b2_post, U8.cast_U32_val_eq, hs]
    exact or_shl_eq_add _ _ 16 32 (by scalar_tac) (by scalar_tac)
  rw [i12_post, UScalar.val_or, i11_post, b3_post, U8.cast_U32_val_eq, hs,
    or_shl_eq_add _ _ 24 32 (by scalar_tac) (by scalar_tac), e10, e8, le32, h0, h1, h2, h3]

/-- The value of eight little-endian bytes. -/
def le64 (l : List Std.U8) (off : Nat) : Nat := le32 l off + 2^32 * le32 l (off + 4)

/-- **`u64_le`**: the little-endian `u64` at `off`. -/
@[step]
theorem u64_le.spec (buf : Slice Std.U8) (off : Std.Usize) :
    u64_le buf off ⦃ (r : core.result.Result Std.U64 Error) =>
      match r with
      | .Ok v => off.val + 8 ≤ buf.length ∧ v.val = le64 buf.val off.val
      | .Err _ => buf.length < off.val + 8 ⦄ := by
  unfold u64_le
  step* by agrind
  have hb : off.val + 8 ≤ buf.length := by agrind
  refine ⟨hb, ?_⟩
  have e1 := ok_of_branch cf1_post ‹_›
  have e2 := ok_of_branch cf2_post ‹_›
  rw [e1] at r1_post
  rw [e2] at r2_post
  have hlo : lo.val < 2^32 := by rw [lo_post, U32.cast_U64_val_eq]; scalar_tac
  have hhi : hi.val < 2^32 := by rw [hi_post, U32.cast_U64_val_eq]; scalar_tac
  rw [i2_post, UScalar.val_or, i1_post, show U64.size = 2^64 by simp [U64.size, U64.numBits],
    or_shl_eq_add _ _ 32 64 hlo (by scalar_tac), lo_post, hi_post, U32.cast_U64_val_eq,
    U32.cast_U64_val_eq, r1_post.2, r2_post.2, i_post, le64]

/-- **`i64_le`**: the little-endian `i64` at `off` (two's complement of the `u64`). -/
@[step]
theorem i64_le.spec (buf : Slice Std.U8) (off : Std.Usize) :
    i64_le buf off ⦃ (r : core.result.Result Std.I64 Error) =>
      match r with
      | .Ok v => off.val + 8 ≤ buf.length ∧ v.val = Int.bmod (le64 buf.val off.val) (2^64)
      | .Err _ => buf.length < off.val + 8 ⦄ := by
  unfold i64_le
  step* by agrind
  have e := ok_of_branch cf_post ‹_›
  rw [e] at r_post
  refine ⟨r_post.1, ?_⟩
  rw [i_post, UScalar.hcast_val_eq, r_post.2]
  rfl

/-- **`sub`**: exactly the sub-list `buf[off..off+len]`. -/
@[step]
theorem sub.spec (buf : Slice Std.U8) (off len : Std.Usize) :
    sub buf off len ⦃ (r : core.result.Result (Slice Std.U8) Error) =>
      match r with
      | .Ok s => off.val + len.val ≤ buf.length ∧ s.val = (buf.val.drop off.val).take len.val ∧
          s.val <:+: buf.val
      | .Err _ => buf.length < off.val + len.val ⦄ := by
  unfold sub
  step* by agrind
  have e := ok_of_branch cf_post ‹_›
  rw [e] at r_post
  have hs : s.val = (buf.val.drop off.val).take len.val := by
    rw [s_post, List.slice, r_post.1, Nat.add_sub_cancel_left]
  exact ⟨by agrind, hs, hs ▸ take_drop_infix _ _ _⟩

/-- **`tail`**: exactly the sub-list `buf[off..]`. -/
@[step]
theorem tail.spec (buf : Slice Std.U8) (off : Std.Usize) :
    tail buf off ⦃ (r : core.result.Result (Slice Std.U8) Error) =>
      match r with
      | .Ok s => off.val ≤ buf.length ∧ s.val = buf.val.drop off.val ∧ s.val <:+: buf.val
      | .Err _ => buf.length < off.val ⦄ := by
  unfold tail
  step*
  exact ⟨by scalar_tac, s_post, s_post ▸ (List.drop_suffix _ _).isInfix⟩

/-- **`usize_from_u64`**: the same value, or `Err` iff it does not fit in `usize`. -/
@[step]
theorem usize_from_u64.spec (v : Std.U64) :
    usize_from_u64 v ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok x => x.val = v.val
      | .Err _ => Usize.max < v.val ⦄ := by
  unfold usize_from_u64
  -- `step*` closes the `Err` case itself (`Usize.cast_U64_val` is a `simp` lemma).
  step*
  have hi : i.val = Usize.max := by rw [i_post]; exact Usize.MAX_cast_U64_val
  rw [i1_post]; exact U64.cast_Usize_val_of_le v (by scalar_tac)

/-- **`sub_u64`**: `sub` with 64-bit offset and length. `Err` iff the range is not inside the
buffer (a value that does not fit in `usize` is past the end of any buffer). -/
@[step]
theorem sub_u64.spec (buf : Slice Std.U8) (off len : Std.U64) :
    sub_u64 buf off len ⦃ (r : core.result.Result (Slice Std.U8) Error) =>
      match r with
      | .Ok s => off.val + len.val ≤ buf.length ∧ s.val = (buf.val.drop off.val).take len.val ∧
          s.val <:+: buf.val
      | .Err _ => buf.length < off.val + len.val ⦄ := by
  unfold sub_u64
  step* by agrind

/-! ### `cstr_at` -/

/-- Loop invariant of `cstr_at`: no NUL in `buf[off..i]`. -/
def CStrInv (buf : Slice Std.U8) (off i : Nat) : Prop :=
  off ≤ i ∧ i ≤ buf.length ∧ ∀ j, off ≤ j → j < i → buf.val[j]! ≠ 0#u8

/-- The result of `cstr_at` on success: `s` is `buf[off..i]` where `i` is the first NUL at or
after `off`. -/
def IsCStrAt (buf : Slice Std.U8) (off : Nat) (s : Slice Std.U8) : Prop :=
  ∃ i, off ≤ i ∧ i < buf.length ∧ buf.val[i]! = 0#u8 ∧
    (∀ j, off ≤ j → j < i → buf.val[j]! ≠ 0#u8) ∧ s.val = (buf.val.drop off).take (i - off)

theorem IsCStrAt.infix {buf : Slice Std.U8} {off : Nat} {s : Slice Std.U8}
    (h : IsCStrAt buf off s) : s.val <:+: buf.val := by
  obtain ⟨_, _, _, _, _, hs⟩ := h
  rw [hs]; exact take_drop_infix _ _ _

/-- The string `cstr_at` returns ends before the end of the buffer (its NUL is inside). -/
theorem IsCStrAt.end_lt {buf : Slice Std.U8} {off : Nat} {s : Slice Std.U8}
    (h : IsCStrAt buf off s) : off + s.length < buf.length := by
  obtain ⟨i, h1, h2, _, _, hs⟩ := h
  simp only [Slice.length] at *
  rw [hs, List.length_take, List.length_drop]
  omega

/-- No NUL at or after `off`. -/
def NoNulFrom (buf : Slice Std.U8) (off : Nat) : Prop :=
  ∀ j, off ≤ j → j < buf.length → buf.val[j]! ≠ 0#u8

theorem cstr_at_loop.body.spec (buf : Slice Std.U8) (off i : Std.Usize)
    (hinv : CStrInv buf off.val i.val) :
    cstr_at_loop.body buf off i ⦃ r =>
      match r with
      | .done (.Ok s) => IsCStrAt buf off.val s
      | .done (.Err _) => NoNulFrom buf off.val
      | .cont i' => CStrInv buf off.val i'.val ∧ buf.length - i'.val < buf.length - i.val ⦄ := by
  obtain ⟨h1, h2, h3⟩ := hinv
  unfold cstr_at_loop.body
  step*
  · rename_i hz
    refine ⟨i.val, h1, by scalar_tac, ?_, h3, ?_⟩
    · rw [getElem!_pos (↑buf : List Std.U8) i.val (by scalar_tac), ← i2_post, hz]
    · rw [s_post, List.slice]
  · rename_i hz
    refine ⟨⟨by scalar_tac, by scalar_tac, ?_⟩, by scalar_tac⟩
    intro j hj1 hj2
    by_cases hji : j = i.val
    · rw [hji, getElem!_pos (↑buf : List Std.U8) i.val (by scalar_tac), ← i2_post]; exact hz
    · exact h3 j hj1 (by scalar_tac)
  · intro j hj1 hj2
    exact h3 j hj1 (by scalar_tac)

/-- **`cstr_at`**: the bytes from `off` up to, not including, the first NUL at or after `off`;
`Err` iff `off` is past the end or there is no such NUL. -/
@[step]
theorem cstr_at.spec (buf : Slice Std.U8) (off : Std.Usize) :
    cstr_at buf off ⦃ (r : core.result.Result (Slice Std.U8) Error) =>
      match r with
      | .Ok s => IsCStrAt buf off.val s
      | .Err _ => buf.length < off.val ∨ NoNulFrom buf off.val ⦄ := by
  unfold cstr_at cstr_at_loop
  dsimp only
  split
  · simp only [WP.spec_ok]; left; scalar_tac
  · have hl := loop.spec_decr_nat (fun i : Std.Usize => buf.length - i.val)
      (fun i => CStrInv buf off.val i.val)
      (fun r : core.result.Result (Slice Std.U8) Error => match r with
        | .Ok s => IsCStrAt buf off.val s
        | .Err _ => NoNulFrom buf off.val)
      (fun i1 => cstr_at_loop.body buf off i1) off
      (fun i hi => by
        apply WP.spec_mono (cstr_at_loop.body.spec buf off i hi)
        rintro (_ | ⟨_ | _⟩) <;> simp)
      ⟨le_refl _, by scalar_tac, fun j h1 h2 => absurd h2 (by scalar_tac)⟩
    apply WP.spec_mono hl
    rintro (_ | _) h
    · exact h
    · exact Or.inr h

/-! ### Derived impls of `Error` -/

@[step] theorem Error.Insts.CoreCloneClone.clone.spec (self : Error) :
    Error.Insts.CoreCloneClone.clone self ⦃ (e : Error) => e = self ⦄ := by
  unfold Error.Insts.CoreCloneClone.clone; step*

@[step] theorem Error.Insts.CoreCmpPartialEqError.eq.spec (self other : Error) :
    Error.Insts.CoreCmpPartialEqError.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold Error.Insts.CoreCmpPartialEqError.eq; step*

end ldb_core.ldb_bytes.read
