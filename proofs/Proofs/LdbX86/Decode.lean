/-
Proofs about `core/ldb-x86/src/decode.rs` (namespace `ldb_core.ldb_x86.decode`).

L1: every `@[step]` theorem is a total-correctness triple with no precondition, so the
function returns `ok` for every input (no panic, overflow, out-of-bounds access; the one loop,
`scan_prefixes`, terminates).

Structure of a decoded instruction (`Wf`): positions are offsets from the start of the
instruction (`code = bytes[offset..]`). On `Ok x`, `decode` gives `1 ≤ x.len ≤ 15`,
`offset + x.len ≤ bytes.len()`, and the opcode, ModRM, SIB, displacement and immediate lie
inside `[0, x.len)`, one after the other with no gap (`decode.spec`, `decode_fields_inside`).
-/
import Proofs.LdbX86.Util

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_x86.decode

/-! ## Specification shapes -/

/-- The layout of a decoded instruction: opcode, then ModRM (if any), then SIB (if any), then
the displacement (0, 1 or 4 bytes), then the immediate (at most 8 bytes), ending at `len`,
which is at most 15. Positions are relative to the start of the instruction. -/
def Wf (x : Insn) : Prop :=
  x.len.val ≤ 15 ∧
  x.opcode_pos.val < x.len.val ∧
  (x.has_modrm = true → x.modrm_pos.val = x.opcode_pos.val + 1) ∧
  (x.has_sib = true → x.has_modrm = true) ∧
  (x.has_modrm = false → x.disp_pos.val = x.opcode_pos.val + 1 ∧ x.disp_size.val = 0) ∧
  (x.has_modrm = true → x.has_sib = false → x.disp_pos.val = x.modrm_pos.val + 1) ∧
  (x.has_sib = true → x.disp_pos.val = x.modrm_pos.val + 2) ∧
  (x.disp_size.val = 0 ∨ x.disp_size.val = 1 ∨ x.disp_size.val = 4) ∧
  x.imm_pos.val = x.disp_pos.val + x.disp_size.val ∧
  x.imm_size.val ≤ 8 ∧
  x.len.val = x.imm_pos.val + x.imm_size.val

/-- Postcondition of the decoding functions that work on `code` (the bytes from the start of
the instruction): on success the instruction is well formed and inside `code`. -/
def DecPost (code : Slice Std.U8) : core.result.Result Insn Error → Prop
  | .Ok x => x.len.val ≤ code.length ∧ Wf x
  | .Err _ => True

/-- Postcondition of `finish`: inside `code`, at most 15 bytes, the opcode position kept, and
well formed when `insn` had no ModRM and no SIB yet (as every caller's `insn`, from `start`). -/
def FinishPost (code : Slice Std.U8) (insn : Insn) : core.result.Result Insn Error → Prop
  | .Ok x => x.len.val ≤ code.length ∧ x.len.val ≤ 15 ∧ x.opcode_pos.val = insn.opcode_pos.val ∧
      (insn.has_modrm = false → insn.has_sib = false → Wf x)
  | .Err _ => True

/-- Postcondition of `addressing`: only the SIB and displacement fields change. -/
def AddrPost (x : Insn) (pos : Std.Usize) : core.result.Result Insn Error → Prop
  | .Ok y => y.opcode_pos.val = x.opcode_pos.val ∧ y.has_modrm = x.has_modrm ∧
      y.modrm_pos.val = x.modrm_pos.val ∧
      (y.disp_size.val = x.disp_size.val ∨ y.disp_size.val = 1 ∨ y.disp_size.val = 4) ∧
      ((y.has_sib = x.has_sib ∧ y.disp_pos.val = pos.val) ∨
        (y.has_sib = true ∧ y.disp_pos.val = pos.val + 1 ∧ pos.val < 15))
  | .Err _ => True

/-- Postcondition of `scan_prefixes`: the first byte that is not a prefix is inside `code`
and among the first 15. -/
def ScanPost (code : Slice Std.U8) : core.result.Result Prefixes Error → Prop
  | .Ok p => p.len.val < 15 ∧ p.len.val < code.length
  | .Err _ => True

/-! ## Small functions -/

@[step]
theorem byte_at.spec (code : Slice Std.U8) (i : Std.Usize) :
    byte_at code i ⦃ (r : core.result.Result Std.U8 Error) =>
      match r with
      | .Ok b => i.val < 15 ∧ i.val < code.length ∧ b = code.val[i.val]!
      | .Err e => (15 ≤ i.val ∧ e = .TooLong) ∨
          (i.val < 15 ∧ code.length ≤ i.val ∧ e = .Truncated) ⦄ := by
  unfold byte_at
  step*
  refine ⟨by scalar_tac, by scalar_tac, ?_⟩
  rw [i2_post]; exact list_getElem_eq_getElem! (↑code : List Std.U8) i.val _

@[step]
theorem legacy_pp.spec (p : Prefixes) : legacy_pp p ⦃ _ => True ⦄ := by
  unfold legacy_pp
  step*

/-- `insn` has no ModRM and no SIB yet (what `finish` expects). -/
def Started (x : Insn) : Prop := x.has_modrm = false ∧ x.has_sib = false

/-- **`start`**: an instruction with no ModRM, SIB or displacement yet. -/
@[step]
theorem start.spec (p : Prefixes) (encoding : Encoding) (map opcode : Std.U8)
    (opcode_pos : Std.Usize) :
    start p encoding map opcode opcode_pos ⦃ (x : Insn) =>
      Started x ∧ x.opcode_pos = opcode_pos ∧ x.disp_size = 0#usize ∧ x.encoding = encoding ∧
      x.map = map ∧ x.opcode = opcode ⦄ := by
  unfold start Started
  step*

@[step]
theorem is_legacy.spec (x : Insn) (map : Std.U8) : is_legacy x map ⦃ (r : Bool) =>
    (r = true ↔ ((x.encoding = .Legacy ∨ x.encoding = .Rex2) ∧ x.map = map)) ⦄ := by
  unfold is_legacy
  step*

@[step]
theorem mod_ignored.spec (x : Insn) : mod_ignored x ⦃ _ => True ⦄ := by
  unfold mod_ignored
  step*

@[step]
theorem modrm_ok.spec (x : Insn) : modrm_ok x ⦃ _ => True ⦄ := by
  unfold modrm_ok
  step; step; step; step
  split
  · split <;> step_auto
  · step
    split
    · split <;> step_auto
    · simp

@[step]
theorem adjust_imm.spec (x : Insn) (kind : Std.U8) : adjust_imm x kind ⦃ _ => True ⦄ := by
  unfold adjust_imm
  step_auto

@[step]
theorem imm_bytes.spec (x : Insn) (kind : Std.U8) :
    imm_bytes x kind ⦃ (n : Std.Usize) => n.val ≤ 8 ⦄ := by
  unfold imm_bytes
  split <;> step*

@[step]
theorem vex_prefixes_ok.spec (p : Prefixes) : vex_prefixes_ok p ⦃ _ => True ⦄ := by
  unfold vex_prefixes_ok
  step*

@[step]
theorem vex_entry.spec (map op : Std.U8) (evex : Bool) : vex_entry map op evex ⦃ _ => True ⦄ := by
  unfold vex_entry
  step*

@[step]
theorem apx_entry.spec (op : Std.U8) : apx_entry op ⦃ _ => True ⦄ := by
  unfold apx_entry
  step*

@[step]
theorem is_3dnow.spec (s : Std.U8) : is_3dnow s ⦃ _ => True ⦄ := by
  unfold is_3dnow
  split <;> simp


/-! ## `scan_prefixes` -/

/-- Loop state of `scan_prefixes`: the flattened `Prefixes` fields and the index. -/
abbrev ScanState := Bool × Std.U8 × Std.U8 × Bool × Bool × Bool × Std.U8 × Std.Usize

def ScanInv (s : ScanState) : Prop := s.2.2.2.2.2.2.2.val ≤ 15
def scanMeasure (s : ScanState) : Nat := 15 - s.2.2.2.2.2.2.2.val

theorem scan_prefixes_loop.body.spec (code : Slice Std.U8) (b : Bool) (i i1 : Std.U8)
    (b1 b2 b3 : Bool) (i2 : Std.U8) (i3 : Std.Usize) (h : i3.val ≤ 15) :
    scan_prefixes_loop.body code b i i1 b1 b2 b3 i2 i3
      ⦃ LoopPost (ScanPost code) ScanInv scanMeasure (b, i, i1, b1, b2, b3, i2, i3) ⦄ := by
  unfold scan_prefixes_loop.body LoopPost ScanPost ScanInv scanMeasure
  step*

@[step]
theorem scan_prefixes_loop.spec (code : Slice Std.U8) (b : Bool) (i i1 : Std.U8)
    (b1 b2 b3 : Bool) (i2 : Std.U8) (i3 : Std.Usize) (h : i3.val ≤ 15) :
    scan_prefixes_loop code b i i1 b1 b2 b3 i2 i3 ⦃ ScanPost code ⦄ := by
  unfold scan_prefixes_loop
  apply loop_spec scanMeasure ScanInv
  · rintro ⟨b, i, i1, b1, b2, b3, i2, i3⟩ h
    exact scan_prefixes_loop.body.spec code b i i1 b1 b2 b3 i2 i3 h
  · exact h

/-- **`scan_prefixes`** (L1): total; on success the opcode byte is inside `code` and among the
first 15 bytes. -/
@[step]
theorem scan_prefixes.spec (code : Slice Std.U8) : scan_prefixes code ⦃ ScanPost code ⦄ := by
  unfold scan_prefixes
  step*

/-! ## `le` -/

/-- `n` is a size `le` reads (otherwise it returns 0). -/
def IsSize (n : Nat) : Prop := n = 1 ∨ n = 2 ∨ n = 3 ∨ n = 4 ∨ n = 8

/-- The value `le` reads: `n` bytes little-endian at `pos`. -/
def leVal (l : List Std.U8) (pos n : Nat) : Nat :=
  if n = 1 then l[pos]!.val
  else if n = 2 then l[pos]!.val + 2^8 * l[pos + 1]!.val
  else if n = 3 then ldb_bytes.read.le24 l pos
  else if n = 4 then ldb_bytes.read.le32 l pos
  else if n = 8 then ldb_bytes.read.le64 l pos
  else 0

/-- Exact postcondition of `le`: which error, and the value. -/
def LePost (code : Slice Std.U8) (pos n : Std.Usize) : core.result.Result Std.U64 Error → Prop
  | .Ok v => pos.val + n.val ≤ 15 ∧ (IsSize n.val → pos.val + n.val ≤ code.length) ∧
      v.val = leVal code.val pos.val n.val
  | .Err e => (15 < pos.val + n.val ∧ e = .TooLong) ∨
      (pos.val + n.val ≤ 15 ∧ IsSize n.val ∧ code.length < pos.val + n.val ∧ e = .Truncated)

@[step]
theorem le.spec (code : Slice Std.U8) (pos n : Std.Usize) :
    le code pos n ⦃ LePost code pos n ⦄ := by
  unfold le
  split
  · simp [LePost]; scalar_tac
  · step
    split
    · simp [LePost]; scalar_tac
    · split
      all_goals (step*)
      all_goals (first
        | (cases r <;> simp_all [LePost, IsSize, leVal] <;> scalar_tac)
        | (simp_all [LePost, IsSize, leVal]; scalar_tac))

/-! ## `addressing` -/

@[step]
theorem addressing.spec (code : Slice Std.U8) (x : Insn) (pos : Std.Usize) :
    addressing code x pos ⦃ AddrPost x pos ⦄ := by
  unfold addressing AddrPost
  step_auto


/-! ## `finish` -/

set_option maxHeartbeats 2000000 in
/-- **`finish`** (L1): total for every `insn` and table entry. On success the instruction is
inside `code` and at most 15 bytes long, and well formed if `insn` had no ModRM yet. -/
@[step]
theorem finish.spec (code : Slice Std.U8) (insn : Insn) (entry : Std.U8) :
    finish code insn entry ⦃ FinishPost code insn ⦄ := by
  unfold finish
  step_fast
  all_goals (try resolve_branches)
  all_goals (first
    | (simp only [FinishPost]; done)
    | (subst_vars; simp only [FinishPost]; done)
    | skip)
  all_goals (simp only [AddrPost, FinishPost, Wf, LePost] at *)
  all_goals (try (obtain ⟨ha1, ha2, ha3, ha4, ha5⟩ := r1_post))
  all_goals (try (rcases ha5 with ⟨hs, hd⟩ | ⟨hs, hd, hp⟩))
  all_goals (try (rcases ha4 with h4 | h4 | h4))
  all_goals (try scalar_tac)
  all_goals (refine ⟨by scalar_tac, by scalar_tac, by scalar_tac, fun hm hsb => ?_⟩)
  all_goals (refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_, ?_⟩)
  all_goals scalar_tac


theorem DecPost_of_finish {code : Slice Std.U8} {insn : Insn}
    {r : core.result.Result Insn Error} (h : FinishPost code insn r)
    (hst : Started insn) : DecPost code r := by
  cases r with
  | Ok x => exact ⟨h.1, h.2.2.2 hst.1 hst.2⟩
  | Err _ => trivial

/-- Closes the goals left by `step_auto` in the callers of `finish`. -/
macro "dec_close" : tactic => `(tactic| (
  all_goals (try resolve_branches)
  all_goals (first
    | (simp only [DecPost]; done)
    | (subst_vars; simp only [DecPost]; done)
    | (exact DecPost_of_finish ‹_› ‹Started _›)
    | (split_ifs <;> simp only [DecPost]; done)
    | skip)))

/-! ## The encodings -/

@[step]
theorem two_byte.spec (code : Slice Std.U8) (p : Prefixes) :
    two_byte code p ⦃ DecPost code ⦄ := by
  unfold two_byte
  step_fast
  dec_close

set_option maxHeartbeats 4000000 in
@[step]
theorem vex.spec (code : Slice Std.U8) (p : Prefixes) (b : Std.U8) :
    vex code p b ⦃ DecPost code ⦄ := by
  unfold vex
  simp only [ite_ok, Std.bind_ok]
  step_fast
  dec_close


set_option maxHeartbeats 4000000 in
@[step]
theorem xop.spec (code : Slice Std.U8) (p : Prefixes) :
    xop code p ⦃ DecPost code ⦄ := by
  unfold xop
  simp only [ite_ok, Std.bind_ok]
  step_fast
  dec_close

set_option maxHeartbeats 4000000 in
@[step]
theorem evex.spec (code : Slice Std.U8) (p : Prefixes) :
    evex code p ⦃ DecPost code ⦄ := by
  unfold evex
  simp only [ite_ok, Std.bind_ok]
  step_fast
  dec_close

set_option maxHeartbeats 4000000 in
@[step]
theorem rex2.spec (code : Slice Std.U8) (p : Prefixes) :
    rex2 code p ⦃ DecPost code ⦄ := by
  unfold rex2
  simp only [ite_ok, Std.bind_ok]
  step_fast
  dec_close

@[step]
theorem after_prefixes.spec (code : Slice Std.U8) (p : Prefixes) :
    after_prefixes code p ⦃ DecPost code ⦄ := by
  unfold after_prefixes
  step_auto
  dec_close

/-- **`decode`** (L1 and the layout): total for every input; on `Ok x`, `1 ≤ x.len ≤ 15`, the
instruction lies inside `bytes` (`offset + x.len ≤ bytes.len()`), and it is well formed
(`Wf`: opcode, ModRM, SIB, displacement and immediate inside `[0, x.len)`, in that order). -/
@[step]
theorem decode.spec (bytes : Slice Std.U8) (offset : Std.Usize) :
    decode bytes offset ⦃ (r : core.result.Result Insn Error) =>
      match r with
      | .Ok x => 1 ≤ x.len.val ∧ x.len.val ≤ 15 ∧ offset.val + x.len.val ≤ bytes.length ∧ Wf x
      | .Err _ => True ⦄ := by
  unfold decode
  step_fast
  cases r with
  | Ok x =>
    obtain ⟨h1, hw⟩ := r_post
    have := hw.2.1
    exact ⟨by omega, hw.1, by omega, hw⟩
  | Err _ => trivial


/-- **Every field inside the instruction**: on `Ok x`, in absolute terms (positions in
`bytes`), the opcode byte, the ModRM byte, the SIB byte (at `modrm_pos + 1`), the displacement
and the immediate all lie inside `[offset, offset + x.len)`, and `offset + x.len ≤ bytes.len()`. -/
theorem decode_fields_inside (bytes : Slice Std.U8) (offset : Std.Usize) :
    decode bytes offset ⦃ (r : core.result.Result Insn Error) =>
      match r with
      | .Ok x =>
        1 ≤ x.len.val ∧ x.len.val ≤ 15 ∧ offset.val + x.len.val ≤ bytes.length ∧
        offset.val + x.opcode_pos.val < offset.val + x.len.val ∧
        (x.has_modrm = true → offset.val + x.modrm_pos.val < offset.val + x.len.val) ∧
        (x.has_sib = true → offset.val + x.modrm_pos.val + 1 < offset.val + x.len.val) ∧
        offset.val ≤ offset.val + x.disp_pos.val ∧
        offset.val + x.disp_pos.val + x.disp_size.val ≤ offset.val + x.len.val ∧
        offset.val ≤ offset.val + x.imm_pos.val ∧
        offset.val + x.imm_pos.val + x.imm_size.val = offset.val + x.len.val
      | .Err _ => True ⦄ := by
  apply WP.spec_mono (decode.spec bytes offset)
  rintro (x | _) h
  · obtain ⟨h1, h2, h3, w1, w2, w3, w4, w5, w6, w7, w8, w9, w10, w11⟩ := h
    refine ⟨h1, h2, h3, by omega, fun hm => ?_, fun hs => ?_, by omega, by omega, by omega,
      by omega⟩
    · have := w3 hm
      cases hsb : x.has_sib
      · have := w6 hm hsb; omega
      · have := w7 hsb; omega
    · have := w7 hs; omega
  · trivial

end ldb_core.ldb_x86.decode
