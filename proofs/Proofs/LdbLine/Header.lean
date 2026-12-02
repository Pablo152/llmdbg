/-
Proofs about the header parser and the `LineProgram` accessors of `core/ldb-line/src/lib.rs`.

L1: every function is total. The accessors take an arbitrary `LineProgram` value, not only one
built by `LineProgram::parse`: they re-check every bound themselves. Memory safety facts:
`parse` keeps a contiguous part of the section as its unit, and `string` and `md5` return
contiguous parts of the unit or of the string section they read. `parse` never fails with
`NoProgress`.
-/
import Proofs.LdbLine.Tables

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_line

/-! ## The header -/

@[step]
theorem header_start.spec (unit : Slice Std.U8) (pos : Std.Usize) :
    header_start unit pos ⦃ NotNoProgress ⦄ := by
  unfold header_start NotNoProgress
  step_auto

@[step]
theorem header_fields.spec (hdr : Slice Std.U8) (pos : Std.Usize) (version : Std.U16) :
    header_fields hdr pos version ⦃ NotNoProgress ⦄ := by
  unfold header_fields NotNoProgress
  step_auto

/-- `NoProgress` only for a zero `offset_size`. -/
def NoProgressOnlyIfZero (offset_size : Std.U8) {T : Type} : core.result.Result T Error → Prop
  | .Ok _ => True
  | .Err e => e = .NoProgress → offset_size.val = 0

@[step]
theorem header_tables.spec (hdr : Slice Std.U8) (version : Std.U16) (offset_size : Std.U8)
    (pos : Std.Usize) :
    header_tables hdr version offset_size pos ⦃ NoProgressOnlyIfZero offset_size ⦄ := by
  unfold header_tables NoProgressOnlyIfZero
  step_auto
  all_goals simp only [NotNoProgress] at *
  all_goals finish_results

/-- **`parse_header`** is total for every unit and every `UnitBounds` value; it can only fail
with `NoProgress` if `b.offset_size` is 0 (never the case for bounds from `unit_bounds`). -/
@[step]
theorem parse_header.spec (unit : Slice Std.U8) (b : UnitBounds) (unit_offset : Std.Usize) :
    parse_header unit b unit_offset ⦃ NoProgressOnlyIfZero b.offset_size ⦄ := by
  unfold parse_header
  step_auto
  all_goals simp only [NotNoProgress, NoProgressOnlyIfZero] at *
  all_goals finish_results

/-- **`LineProgram::parse`** is total. On success the unit is a contiguous part of the section
and the string sections are the ones given. It never fails with `NoProgress`. -/
@[step]
theorem LineProgram.parse.spec («section» : Slice Std.U8) (offset : Std.Usize)
    (debug_line_str debug_str : Slice Std.U8) :
    LineProgram.parse «section» offset debug_line_str debug_str
    ⦃ (r : core.result.Result LineProgram Error) =>
      match r with
      | .Ok p => p.unit.val <:+: «section».val ∧ p.debug_line_str = debug_line_str ∧
          p.debug_str = debug_str
      | .Err e => e ≠ .NoProgress ⦄ := by
  unfold LineProgram.parse
  step_auto
  simp only [NoProgressOnlyIfZero] at *
  finish_results

/-! ## Accessors -/

@[step] theorem LineProgram.impl.header.spec (self : LineProgram) :
    LineProgram.impl.header self ⦃ (h : LineHeader) => h = self.header ⦄ := by
  unfold LineProgram.impl.header; step*
@[step] theorem LineProgram.impl.unit.spec (self : LineProgram) :
    LineProgram.impl.unit self ⦃ (u : Slice Std.U8) => u = self.unit ⦄ := by
  unfold LineProgram.impl.unit; step*
@[step] theorem LineProgram.next_unit_offset.spec (self : LineProgram) :
    LineProgram.next_unit_offset self ⦃ (n : Std.Usize) => n = self.header.unit_end ⦄ := by
  unfold LineProgram.next_unit_offset; step*
@[step] theorem LineProgram.program_offset.spec (self : LineProgram) :
    LineProgram.program_offset self ⦃ (n : Std.Usize) => n = self.header.program_offset ⦄ := by
  unfold LineProgram.program_offset; step*
@[step] theorem LineProgram.program_end.spec (self : LineProgram) :
    LineProgram.program_end self ⦃ (n : Std.Usize) => n.val = self.unit.length ⦄ := by
  unfold LineProgram.program_end; step*

@[step]
theorem LineProgram.standard_opcode_length.spec (self : LineProgram) (opcode : Std.U8) :
    LineProgram.standard_opcode_length self opcode ⦃ (_ : Option Std.U8) => True ⦄ := by
  unfold LineProgram.standard_opcode_length
  step*

@[step] theorem program.Registers.initial.spec (default_is_stmt : Bool) :
    program.Registers.initial default_is_stmt ⦃ (_ : program.Registers) => True ⦄ := by
  unfold program.Registers.initial; step*

@[step] theorem LineProgram.initial_registers.spec (self : LineProgram) :
    LineProgram.initial_registers self ⦃ (_ : program.Registers) => True ⦄ := by
  unfold LineProgram.initial_registers; step*

/-! ## Directory and file tables -/

@[step]
theorem LineProgram.directory_at.spec (self : LineProgram) (pos : Std.U64) :
    LineProgram.directory_at self pos ⦃ (_ : core.result.Result Entry Error) => True ⦄ := by
  unfold LineProgram.directory_at
  step_auto

@[step]
theorem LineProgram.file_at.spec (self : LineProgram) (pos : Std.U64) :
    LineProgram.file_at self pos ⦃ (_ : core.result.Result Entry Error) => True ⦄ := by
  unfold LineProgram.file_at
  step_auto

@[step]
theorem LineProgram.directory_entry.spec (self : LineProgram) (off : Std.Usize) :
    LineProgram.directory_entry self off
    ⦃ (_ : core.result.Result (Entry × Std.Usize) Error) => True ⦄ := by
  unfold LineProgram.directory_entry
  step_auto

@[step]
theorem LineProgram.file_entry.spec (self : LineProgram) (off : Std.Usize) :
    LineProgram.file_entry self off
    ⦃ (_ : core.result.Result (Entry × Std.Usize) Error) => True ⦄ := by
  unfold LineProgram.file_entry
  step_auto

@[step]
theorem LineProgram.directory.spec (self : LineProgram) (index : Std.U64) :
    LineProgram.directory self index
    ⦃ (_ : core.result.Result (Option Entry) Error) => True ⦄ := by
  unfold LineProgram.directory
  step_auto

/-! ## Strings -/

/-- **`string_in`**: on success a contiguous part of the string section. -/
@[step]
theorem string_in.spec (table : Slice Std.U8) (off : Std.U64) :
    string_in table off ⦃ (r : core.result.Result (Slice Std.U8) Error) =>
      match r with
      | .Ok s => s.val <:+: table.val
      | .Err _ => True ⦄ := by
  unfold string_in
  step_auto
  rename_i h
  subst h
  exact ldb_bytes.read.IsCStrAt.infix r1_post

/-- A string returned by `LineProgram::string` is a contiguous part of the unit or of one of
the two string sections. -/
def InSections (self : LineProgram) : Option (Slice Std.U8) → Prop
  | some s => s.val <:+: self.unit.val ∨ s.val <:+: self.debug_line_str.val ∨
      s.val <:+: self.debug_str.val
  | none => True

/-- **`LineProgram::string`** is total; the bytes returned are a contiguous part of the unit
(inline strings) or of the string section the reference points into. -/
@[step]
theorem LineProgram.string.spec (self : LineProgram) (s : StrRef) :
    LineProgram.string self s ⦃ (r : core.result.Result (Option (Slice Std.U8)) Error) =>
      match r with
      | .Ok o => InSections self o
      | .Err _ => True ⦄ := by
  unfold LineProgram.string InSections
  split <;> step_auto

/-- **`LineProgram::md5`** is total; the digest is 16 contiguous bytes of the unit. -/
@[step]
theorem LineProgram.md5.spec (self : LineProgram) (e : Entry) :
    LineProgram.md5 self e ⦃ (r : core.result.Result (Option (Slice Std.U8)) Error) =>
      match r with
      | .Ok (some d) => d.val <:+: self.unit.val ∧ d.length = 16
      | _ => True ⦄ := by
  unfold LineProgram.md5
  split <;> step_auto

end ldb_core.ldb_line
