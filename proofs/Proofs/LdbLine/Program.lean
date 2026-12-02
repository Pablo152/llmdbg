/-
Proofs about `core/ldb-line/src/program.rs` (namespace `ldb_core.ldb_line.program`): the
line-number state machine, and `LineProgram::file` (in `lib.rs`), which searches the program.

L1: every function is total. Beyond that:
* `LineProgram.step.spec`: on `Ok s`, `off < s.next ≤ self.unit.length`, for every
  `LineProgram` value (not only those built by `parse`), every register state and every
  offset. So a driver loop `while off < program_end { off = step(regs, off)?.next }`
  terminates (measure `program_end - off`), and the next offset never leaves the unit.
* `step` never fails with `NoProgress`, and neither do `find_define_file` and `find_row`:
  their `if s.next <= off { return Err(NoProgress) }` checks are dead code.
-/
import Proofs.LdbLine.Header

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_line.program

@[step] theorem after_row.spec (r : Registers) : after_row r ⦃ (_ : Registers) => True ⦄ := by
  unfold after_row; step*

@[step] theorem emit.spec (regs : Registers) (next : Std.Usize) :
    emit regs next ⦃ (r : core.result.Result Step Error) =>
      match r with
      | .Ok s => s.next = next
      | .Err _ => False ⦄ := by
  unfold emit; step*

@[step] theorem no_row.spec (regs : Registers) (next : Std.Usize) :
    no_row regs next ⦃ (r : core.result.Result Step Error) =>
      match r with
      | .Ok s => s.next = next
      | .Err _ => False ⦄ := by
  unfold no_row; step*

/-- **`advance`** is total: `op_index % m + op_advance % m < 2m` cannot overflow, and the
address arithmetic wraps by design. -/
@[step] theorem advance.spec (h : LineHeader) (r : Registers) (op_advance : Std.U64) :
    advance h r op_advance ⦃ (_ : Registers) => True ⦄ := by
  unfold advance
  step_auto

/-- **`special`** is total; on success the next offset is `p`. The line increment
`line_base + adjusted % line_range` lies in `-128..=381`, so its `i64` addition cannot
overflow. -/
@[step] theorem special.spec (h : LineHeader) (regs : Registers) (adjusted : Std.U8)
    (p : Std.Usize) :
    special h regs adjusted p ⦃ (r : core.result.Result Step Error) =>
      match r with
      | .Ok s => s.next = p
      | .Err e => e ≠ .NoProgress ⦄ := by
  unfold special
  step*
  all_goals (try simp only [i1_post, i3_post, I8_cast_I64_val, U8_hcast_I64_val])
  all_goals finish_results

/-- Postcondition of `extended` and `step`: the next offset is past `off` and inside the unit;
no `NoProgress`. -/
def Progress (unit : Slice Std.U8) (off : Nat) : core.result.Result Step Error → Prop
  | .Ok s => off < s.next.val ∧ s.next.val ≤ unit.length
  | .Err e => e ≠ .NoProgress

set_option maxHeartbeats 2000000 in
/-- **`extended`**: an extended opcode whose `0` byte is just before `p`. -/
@[step]
theorem LineProgram.extended.spec (self : LineProgram) (regs : Registers) (p : Std.Usize) :
    LineProgram.extended self regs p ⦃ Progress self.unit p.val ⦄ := by
  unfold LineProgram.extended Progress
  step_auto
  simp only [NotNoProgress] at *
  first | finish_results | (repeat' case_result) <;> simp_all

set_option maxHeartbeats 2000000 in
/-- **`LineProgram::step`** is total, and on success the next offset is strictly past `off`
and at most `program_end` (the unit length): every opcode consumes at least one byte and never
reads past the unit. It never returns `NoProgress`. -/
@[step]
theorem LineProgram.step.spec (self : LineProgram) (regs : Registers) (off : Std.Usize) :
    LineProgram.step self regs off ⦃ Progress self.unit off.val ⦄ := by
  unfold LineProgram.step
  step_auto
  all_goals simp only [Progress, SkipPost] at *
  all_goals (first | finish_results | ((repeat case_result) <;> simp_all <;> omega))

/-- **`define_file_at`** is total. -/
@[step]
theorem LineProgram.define_file_at.spec (self : LineProgram) (off : Std.Usize) :
    LineProgram.define_file_at self off ⦃ NotNoProgress ⦄ := by
  unfold LineProgram.define_file_at NotNoProgress
  step_auto

/-! ## Loops over the program

Both loops run `step` while `off < end` and stop with `NoProgress` if `s.next <= off`; by
`LineProgram.step.spec` that never happens, and `end - off` decreases. The loop bodies take
the `LineProgram` as its 26 flattened fields. -/

theorem LineProgram.find_define_file_loop.body.spec (s s1 s2 : Slice Std.U8) (i i1 : Std.Usize) (i2 : Std.U8)
    (i3 : Std.U16) (i4 i5 : Std.U8) (i6 : Std.U64) (i7 i8 : Std.U8) (b : Bool) (i9 : Std.I8)
    (i10 i11 : Std.U8) (i12 i13 : Std.Usize) (i14 : Std.U8) (i15 : Std.Usize) (i16 : Std.U64)
    (i17 : Std.Usize) (i18 : Std.U8) (i19 : Std.Usize) (i20 : Std.U64) (off : Std.Usize)
    («end» : Std.Usize) (regs : Registers) (off1 : Std.Usize) (left : Std.U64) :
    LineProgram.find_define_file_loop.body s s1 s2 i i1 i2 i3 i4 i5 i6 i7 i8 b i9 i10 i11 i12 i13 i14 i15 i16 i17 i18 i19 i20 off «end» regs off1 left
    ⦃ LoopPost NotNoProgress (fun _ => True) (fun st => «end».val - st.2.1.val)
      (regs, off1, left) ⦄ := by
  unfold LineProgram.find_define_file_loop.body LoopPost NotNoProgress
  step_auto
  all_goals simp only [Progress, NotNoProgress] at *
  all_goals finish_results

/-- **`find_define_file`** is total and never fails with `NoProgress`. -/
@[step]
theorem LineProgram.find_define_file.spec (self : LineProgram) (k : Std.U64) :
    LineProgram.find_define_file self k ⦃ NotNoProgress ⦄ := by
  unfold LineProgram.find_define_file LineProgram.find_define_file_loop
  step*
  apply loop_spec (fun st => (Slice.len self.unit).val - st.2.1.val) (fun _ => True)
  · rintro ⟨regs, off1, left⟩ _
    exact LineProgram.find_define_file_loop.body.spec _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _
      _ _ _ _ _ _ _ _ _ _
  · trivial

theorem LineProgram.find_row_loop.body.spec (s s1 s2 : Slice Std.U8) (i i1 : Std.Usize) (i2 : Std.U8)
    (i3 : Std.U16) (i4 i5 : Std.U8) (i6 : Std.U64) (i7 i8 : Std.U8) (b : Bool) (i9 : Std.I8)
    (i10 i11 : Std.U8) (i12 i13 : Std.Usize) (i14 : Std.U8) (i15 : Std.Usize) (i16 : Std.U64)
    (i17 : Std.Usize) (i18 : Std.U8) (i19 : Std.Usize) (i20 : Std.U64) (off : Std.Usize)
    (address : Std.U64) («end» : Std.Usize) (regs : Registers) (off1 : Std.Usize)
    (prev : Option Registers) :
    LineProgram.find_row_loop.body s s1 s2 i i1 i2 i3 i4 i5 i6 i7 i8 b i9 i10 i11 i12 i13 i14 i15 i16 i17 i18 i19 i20 off address «end» regs off1 prev
    ⦃ LoopPost NotNoProgress (fun _ => True) (fun st => «end».val - st.2.1.val)
      (regs, off1, prev) ⦄ := by
  unfold LineProgram.find_row_loop.body LoopPost NotNoProgress
  step_auto
  all_goals simp only [Progress] at *
  all_goals finish_results

/-- **`find_row`** is total (the program walk terminates on every input) and never fails with
`NoProgress`. -/
@[step]
theorem LineProgram.find_row.spec (self : LineProgram) (address : Std.U64) :
    LineProgram.find_row self address ⦃ NotNoProgress ⦄ := by
  unfold LineProgram.find_row LineProgram.find_row_loop
  step*
  apply loop_spec (fun st => (Slice.len self.unit).val - st.2.1.val) (fun _ => True)
  · rintro ⟨regs, off1, prev⟩ _
    exact LineProgram.find_row_loop.body.spec _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _ _
      _ _ _ _ _ _ _ _ _ _ _
  · trivial

end ldb_core.ldb_line.program

namespace ldb_core.ldb_line

/-- **`LineProgram::file`** is total. -/
@[step]
theorem LineProgram.file.spec (self : LineProgram) (index : Std.U64) :
    LineProgram.file self index ⦃ (_ : core.result.Result Entry Error) => True ⦄ := by
  unfold LineProgram.file
  step_auto

end ldb_core.ldb_line
