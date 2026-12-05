/-
Pure specification of LEB128 (DWARF 5, section 7.6) and arithmetic facts about it.

Nothing in this file mentions the generated code. The two encoders below are the
reference against which `ldb_core.ldb_bytes.leb128.*` is proven correct in `Leb128.lean`;
they are part of the trusted base, so they are kept as close as possible to the
prose of the standard: seven bits per byte, least significant group first, the
high bit set on every byte but the last, and no more bytes than needed.
-/
import Generated.LdbBytes

open Aeneas Aeneas.Std

namespace ldb_core.ldb_bytes.leb128.Spec

/-- The byte whose value is `n mod 256`. -/
def mkByte (n : Nat) : Std.U8 := ⟨BitVec.ofNat _ n⟩

@[simp] theorem mkByte_val (n : Nat) : (mkByte n).val = n % 256 := by
  simp [mkByte, UScalar.val]

/-- Unsigned LEB128 encoding of `w`. -/
def encodeU (w : Nat) : List Std.U8 :=
  if w < 128 then [mkByte w]
  else mkByte (w % 128 + 128) :: encodeU (w / 128)
termination_by w
decreasing_by omega

/-- Signed LEB128 encoding of `w`: stop once the remaining value is in `[-64, 64)`,
so that bit 6 of the last byte is its sign. `/` and `%` on `Int` round toward
negative infinity here (`Int.ediv`/`Int.emod` with a positive divisor), which is
an arithmetic shift right and the low seven bits of the two's complement. -/
def encodeS (w : Int) : List Std.U8 :=
  if -64 ≤ w ∧ w < 64 then [mkByte (w % 128).toNat]
  else mkByte ((w % 128).toNat + 128) :: encodeS (w / 128)
termination_by w.natAbs
decreasing_by omega

-- Sanity checks against the examples of the DWARF standard (and the Rust unit tests).
example : encodeU 2 = [mkByte 2] := by simp [encodeU]
example : encodeU 624485 = [mkByte 0xe5, mkByte 0x8e, mkByte 0x26] := by
  simp [encodeU]
example : encodeS (-123456) = [mkByte 0xc0, mkByte 0xbb, mkByte 0x78] := by
  simp [encodeS]
example : encodeS (-1) = [mkByte 0x7f] := by simp [encodeS]
example : encodeS 64 = [mkByte 0xc0, mkByte 0x00] := by simp [encodeS]

end ldb_core.ldb_bytes.leb128.Spec
