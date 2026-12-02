/-
L1 for `ldb-line`, stated plainly: each function returns `ok` on every input, i.e. it does not
panic, overflow, index out of bounds or diverge. Corollaries of the `@[step]` specifications in
`Proofs/LdbLine/*.lean`, which also carry the postconditions; `AxiomCheck/LdbLine.lean` checks
both. `Usize` is not fixed to 64 bits in the Aeneas model, so these hold on 32-bit hosts too.

The three properties asked for beyond totality:
* `step_progress`: on `Ok s`, `off < s.next ≤ program_end`, for every `LineProgram`, register
  state and offset (so any driver loop terminates), and `step` never returns `NoProgress`;
* `parse_unit_infix`, `string_infix`, `md5_infix`: returned byte slices are contiguous
  sub-lists of the input sections;
* `NoProgress` is unreachable from `parse`, `step`, `find_row`, `file`'s program search
  (`find_define_file`) and the DWARF 2-4 table walks; for `v5_nth_entry` (reached from
  `directory_at`/`file_at` on DWARF 5) it can only come back for an empty entry format or a
  zero `offset_size`, which `parse` never produces together with entries.
-/
import Proofs.LdbLine.Program
import Proofs.LdbLine.Derived

open Aeneas Aeneas.Std Result

namespace ldb_core.ldb_line

/-! ## Main results -/

/-- **Progress of `step`.** For every `LineProgram` value, registers and offset, `step`
returns `ok`; if the opcode decoded, the next offset is strictly greater than `off` and at
most `program_end` (the unit length); and the error is never `NoProgress`. -/
theorem step_progress (self : LineProgram) (regs : program.Registers) (off : Std.Usize) :
    ∃ r, program.LineProgram.step self regs off = ok r ∧
      (∀ s, r = .Ok s → off.val < s.next.val ∧ s.next.val ≤ self.unit.length) ∧
      r ≠ .Err .NoProgress := by
  obtain ⟨r, hr, hp⟩ := exists_ok_of_spec (program.LineProgram.step.spec self regs off)
  refine ⟨r, hr, ?_, ?_⟩
  · rintro s rfl; exact hp
  · rintro rfl; exact hp rfl

/-- `parse` keeps a contiguous part of the section as the unit, and never fails with
`NoProgress`. -/
theorem parse_unit_infix («section» : Slice Std.U8) (offset : Std.Usize)
    (debug_line_str debug_str : Slice Std.U8) :
    ∃ r, LineProgram.parse «section» offset debug_line_str debug_str = ok r ∧
      (∀ p, r = .Ok p → p.unit.val <:+: «section».val ∧ p.debug_line_str = debug_line_str ∧
        p.debug_str = debug_str) ∧ r ≠ .Err .NoProgress := by
  obtain ⟨r, hr, hp⟩ :=
    exists_ok_of_spec (LineProgram.parse.spec «section» offset debug_line_str debug_str)
  refine ⟨r, hr, ?_, ?_⟩
  · rintro p rfl; exact hp
  · rintro rfl; exact hp rfl

/-- A string returned by `string` is a contiguous part of the unit or of a string section. -/
theorem string_infix (self : LineProgram) (s : StrRef) :
    ∃ r, LineProgram.string self s = ok r ∧
      ∀ b, r = .Ok (some b) → b.val <:+: self.unit.val ∨ b.val <:+: self.debug_line_str.val ∨
        b.val <:+: self.debug_str.val := by
  obtain ⟨r, hr, hp⟩ := exists_ok_of_spec (LineProgram.string.spec self s)
  exact ⟨r, hr, by rintro b rfl; exact hp⟩

/-- An MD5 digest returned by `md5` is 16 contiguous bytes of the unit. -/
theorem md5_infix (self : LineProgram) (e : Entry) :
    ∃ r, LineProgram.md5 self e = ok r ∧
      ∀ d, r = .Ok (some d) → d.val <:+: self.unit.val ∧ d.length = 16 := by
  obtain ⟨r, hr, hp⟩ := exists_ok_of_spec (LineProgram.md5.spec self e)
  exact ⟨r, hr, by rintro d rfl; exact hp⟩

/-- `find_row` terminates on every program and never fails with `NoProgress`. -/
theorem find_row_no_progress_unreachable (self : LineProgram) (address : Std.U64) :
    ∃ r, program.LineProgram.find_row self address = ok r ∧ r ≠ .Err .NoProgress := by
  obtain ⟨r, hr, hp⟩ := exists_ok_of_spec (program.LineProgram.find_row.spec self address)
  exact ⟨r, hr, by rintro rfl; exact hp rfl⟩

/-- `find_define_file` terminates on every program and never fails with `NoProgress`. -/
theorem find_define_file_no_progress_unreachable (self : LineProgram) (k : Std.U64) :
    ∃ r, program.LineProgram.find_define_file self k = ok r ∧ r ≠ .Err .NoProgress := by
  obtain ⟨r, hr, hp⟩ := exists_ok_of_spec (program.LineProgram.find_define_file.spec self k)
  exact ⟨r, hr, by rintro rfl; exact hp rfl⟩

/-- Walking units: the next unit starts strictly after this one and inside the section. -/
theorem next_unit_offset_progress («section» : Slice Std.U8) (offset : Std.Usize) :
    ∃ r, next_unit_offset «section» offset = ok r ∧
      ∀ n, r = .Ok n → offset.val < n.val ∧ n.val ≤ «section».length := by
  obtain ⟨r, hr, hp⟩ := exists_ok_of_spec (next_unit_offset.spec «section» offset)
  exact ⟨r, hr, by rintro n rfl; exact hp⟩

/-! ## L1: every function -/

theorem add_total (a b : Std.Usize) : Total (add a b) := total_of_spec (add.spec a b)
theorem to_usize_total (v : Std.U64) : Total (to_usize v) := total_of_spec (to_usize.spec v)
theorem leb_error_total (e : ldb_bytes.leb128.Error) : Total (leb_error e) :=
  total_of_spec (leb_error.spec e)
theorem uleb_total (buf : Slice Std.U8) (off : Std.Usize) : Total (uleb buf off) :=
  total_of_spec (uleb.spec buf off)
theorem sleb_total (buf : Slice Std.U8) (off : Std.Usize) : Total (sleb buf off) :=
  total_of_spec (sleb.spec buf off)
theorem uint_le_total (buf : Slice Std.U8) (off n : Std.Usize) : Total (uint_le buf off n) :=
  total_of_spec (uint_le.spec buf off n)
theorem uint_le_bytes_total (buf : Slice Std.U8) (off n : Std.Usize) :
    Total (uint_le_bytes buf off n) := total_of_spec (uint_le_bytes.spec buf off n)
theorem offset_at_total (buf : Slice Std.U8) (off : Std.Usize) (offset_size : Std.U8) :
    Total (offset_at buf off offset_size) := total_of_spec (offset_at.spec buf off offset_size)
theorem cstr_end_total (buf : Slice Std.U8) (off : Std.Usize) : Total (cstr_end buf off) :=
  total_of_spec (cstr_end.spec buf off)
theorem skip_ulebs_total (buf : Slice Std.U8) (off : Std.Usize) (n : Std.U8) :
    Total (skip_ulebs buf off n) := total_of_spec (skip_ulebs.spec buf off n)
theorem unit_bounds_total («section» : Slice Std.U8) (offset : Std.Usize) :
    Total (unit_bounds «section» offset) := total_of_spec (unit_bounds.spec «section» offset)
theorem next_unit_offset_total («section» : Slice Std.U8) (offset : Std.Usize) :
    Total (next_unit_offset «section» offset) :=
  total_of_spec (next_unit_offset.spec «section» offset)
theorem v4_count_dirs_total (hdr : Slice Std.U8) (off : Std.Usize) :
    Total (v4_count_dirs hdr off) := total_of_spec (v4_count_dirs.spec hdr off)
theorem v4_file_end_total (buf : Slice Std.U8) (off : Std.Usize) :
    Total (v4_file_end buf off) := total_of_spec (v4_file_end.spec buf off)
theorem v4_file_entry_total (buf : Slice Std.U8) (off : Std.Usize) :
    Total (v4_file_entry buf off) := total_of_spec (v4_file_entry.spec buf off)
theorem v4_count_files_total (hdr : Slice Std.U8) (off : Std.Usize) :
    Total (v4_count_files hdr off) := total_of_spec (v4_count_files.spec hdr off)
theorem v4_nth_dir_total (buf : Slice Std.U8) (off : Std.Usize) (n : Std.U64) :
    Total (v4_nth_dir buf off n) := total_of_spec (v4_nth_dir.spec buf off n)
theorem v4_nth_file_total (buf : Slice Std.U8) (off : Std.Usize) (n : Std.U64) :
    Total (v4_nth_file buf off n) := total_of_spec (v4_nth_file.spec buf off n)
theorem form_supported_total (form : Std.U64) : Total (form_supported form) :=
  total_of_spec (form_supported.spec form)
theorem check_format_total (hdr : Slice Std.U8) (off : Std.Usize) (count : Std.U8) :
    Total (check_format hdr off count) := total_of_spec (check_format.spec hdr off count)
theorem block_total (buf : Slice Std.U8) (off len : Std.Usize) : Total (block buf off len) :=
  total_of_spec (block.spec buf off len)
theorem read_form_total (buf : Slice Std.U8) (off : Std.Usize) (form : Std.U64)
    (offset_size : Std.U8) : Total (read_form buf off form offset_size) :=
  total_of_spec (read_form.spec buf off form offset_size)
theorem apply_total (e : Entry) (ct : Std.U64) (v : Value) : Total (apply e ct v) :=
  total_of_spec (apply.spec e ct v)
theorem v5_entry_total (buf : Slice Std.U8) (offset_size : Std.U8) (fmt : Std.Usize)
    (fmt_count : Std.U8) (off : Std.Usize) : Total (v5_entry buf offset_size fmt fmt_count off) :=
  total_of_spec (v5_entry.spec buf offset_size fmt fmt_count off)
theorem v5_nth_entry_total (buf : Slice Std.U8) (offset_size : Std.U8) (fmt : Std.Usize)
    (fmt_count : Std.U8) (off : Std.Usize) (n : Std.U64) :
    Total (v5_nth_entry buf offset_size fmt fmt_count off n) :=
  total_of_spec (v5_nth_entry.spec buf offset_size fmt fmt_count off n)
theorem v5_list_total (hdr : Slice Std.U8) (offset_size : Std.U8) (off : Std.Usize) :
    Total (v5_list hdr offset_size off) := total_of_spec (v5_list.spec hdr offset_size off)
theorem header_start_total (unit : Slice Std.U8) (pos : Std.Usize) :
    Total (header_start unit pos) := total_of_spec (header_start.spec unit pos)
theorem header_fields_total (hdr : Slice Std.U8) (pos : Std.Usize) (version : Std.U16) :
    Total (header_fields hdr pos version) := total_of_spec (header_fields.spec hdr pos version)
theorem header_tables_total (hdr : Slice Std.U8) (version : Std.U16) (offset_size : Std.U8)
    (pos : Std.Usize) : Total (header_tables hdr version offset_size pos) :=
  total_of_spec (header_tables.spec hdr version offset_size pos)
theorem parse_header_total (unit : Slice Std.U8) (b : UnitBounds) (unit_offset : Std.Usize) :
    Total (parse_header unit b unit_offset) := total_of_spec (parse_header.spec unit b unit_offset)
theorem parse_total («section» : Slice Std.U8) (offset : Std.Usize)
    (debug_line_str debug_str : Slice Std.U8) :
    Total (LineProgram.parse «section» offset debug_line_str debug_str) :=
  total_of_spec (LineProgram.parse.spec «section» offset debug_line_str debug_str)
theorem header_total (self : LineProgram) : Total (LineProgram.impl.header self) :=
  total_of_spec (LineProgram.impl.header.spec self)
theorem unit_total (self : LineProgram) : Total (LineProgram.impl.unit self) :=
  total_of_spec (LineProgram.impl.unit.spec self)
theorem program_next_unit_offset_total (self : LineProgram) :
    Total (LineProgram.next_unit_offset self) := total_of_spec (LineProgram.next_unit_offset.spec self)
theorem program_offset_total (self : LineProgram) : Total (LineProgram.program_offset self) :=
  total_of_spec (LineProgram.program_offset.spec self)
theorem program_end_total (self : LineProgram) : Total (LineProgram.program_end self) :=
  total_of_spec (LineProgram.program_end.spec self)
theorem standard_opcode_length_total (self : LineProgram) (opcode : Std.U8) :
    Total (LineProgram.standard_opcode_length self opcode) :=
  total_of_spec (LineProgram.standard_opcode_length.spec self opcode)
theorem registers_initial_total (b : Bool) : Total (program.Registers.initial b) :=
  total_of_spec (program.Registers.initial.spec b)
theorem initial_registers_total (self : LineProgram) :
    Total (LineProgram.initial_registers self) := total_of_spec (LineProgram.initial_registers.spec self)
theorem directory_at_total (self : LineProgram) (pos : Std.U64) :
    Total (LineProgram.directory_at self pos) := total_of_spec (LineProgram.directory_at.spec self pos)
theorem file_at_total (self : LineProgram) (pos : Std.U64) :
    Total (LineProgram.file_at self pos) := total_of_spec (LineProgram.file_at.spec self pos)
theorem directory_entry_total (self : LineProgram) (off : Std.Usize) :
    Total (LineProgram.directory_entry self off) :=
  total_of_spec (LineProgram.directory_entry.spec self off)
theorem file_entry_total (self : LineProgram) (off : Std.Usize) :
    Total (LineProgram.file_entry self off) := total_of_spec (LineProgram.file_entry.spec self off)
theorem directory_total (self : LineProgram) (index : Std.U64) :
    Total (LineProgram.directory self index) := total_of_spec (LineProgram.directory.spec self index)
theorem file_total (self : LineProgram) (index : Std.U64) :
    Total (LineProgram.file self index) := total_of_spec (LineProgram.file.spec self index)
theorem string_in_total (table : Slice Std.U8) (off : Std.U64) : Total (string_in table off) :=
  total_of_spec (string_in.spec table off)
theorem string_total (self : LineProgram) (s : StrRef) : Total (LineProgram.string self s) :=
  total_of_spec (LineProgram.string.spec self s)
theorem md5_total (self : LineProgram) (e : Entry) : Total (LineProgram.md5 self e) :=
  total_of_spec (LineProgram.md5.spec self e)
theorem after_row_total (r : program.Registers) : Total (program.after_row r) :=
  total_of_spec (program.after_row.spec r)
theorem emit_total (regs : program.Registers) (next : Std.Usize) :
    Total (program.emit regs next) := total_of_spec (program.emit.spec regs next)
theorem no_row_total (regs : program.Registers) (next : Std.Usize) :
    Total (program.no_row regs next) := total_of_spec (program.no_row.spec regs next)
theorem advance_total (h : LineHeader) (r : program.Registers) (op_advance : Std.U64) :
    Total (program.advance h r op_advance) := total_of_spec (program.advance.spec h r op_advance)
theorem special_total (h : LineHeader) (regs : program.Registers) (adjusted : Std.U8)
    (p : Std.Usize) : Total (program.special h regs adjusted p) :=
  total_of_spec (program.special.spec h regs adjusted p)
theorem extended_total (self : LineProgram) (regs : program.Registers) (p : Std.Usize) :
    Total (program.LineProgram.extended self regs p) :=
  total_of_spec (program.LineProgram.extended.spec self regs p)
theorem step_total (self : LineProgram) (regs : program.Registers) (off : Std.Usize) :
    Total (program.LineProgram.step self regs off) :=
  total_of_spec (program.LineProgram.step.spec self regs off)
theorem define_file_at_total (self : LineProgram) (off : Std.Usize) :
    Total (program.LineProgram.define_file_at self off) :=
  total_of_spec (program.LineProgram.define_file_at.spec self off)
theorem find_define_file_total (self : LineProgram) (k : Std.U64) :
    Total (program.LineProgram.find_define_file self k) :=
  total_of_spec (program.LineProgram.find_define_file.spec self k)
theorem find_row_total (self : LineProgram) (address : Std.U64) :
    Total (program.LineProgram.find_row self address) :=
  total_of_spec (program.LineProgram.find_row.spec self address)

end ldb_core.ldb_line
