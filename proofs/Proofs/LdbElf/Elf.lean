/-
Proofs about the Aeneas translation of `core/ldb-elf/src/lib.rs`
(`Generated/LdbElf.lean`, namespace `ldb_core.ldb_elf`).

L1: every function is total. Each `@[step]` theorem below is a total-correctness triple with
no precondition, so it says the function returns `ok` for every input (no panic, overflow,
out-of-bounds access, and termination of the loops). The accessors take an arbitrary `Elf`
value, not only one built by `Elf::parse`: they re-check every bound themselves.

Where it is cheap, the postconditions add memory-safety facts: returned byte slices are
contiguous sub-lists (`<:+:`) of the file, and returned indices are below the table size.
-/
import Generated.LdbElf
import Proofs.LdbBytes.Read

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_elf

/-- See the instance for `ldb_bytes.read.Error`: needed by `step*` to split a `match` on a
`Result` with an unused error binder. -/
instance : Nonempty Error := ⟨.Truncated⟩

/-! ## `?` on `ldb_bytes::read::Error` (the `From` impl maps every error to `Truncated`) -/

@[step]
theorem from_residual_read_spec (T : Type) (r : core.result.Result Never ldb_bytes.read.Error) :
    core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual T
      Error.Insts.CoreConvertFromError r
    ⦃ (out : core.result.Result T Error) => out = .Err .Truncated ⦄ := by
  match r with
  | .Ok x => cases x
  | .Err e =>
    simp [core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual,
      Error.Insts.CoreConvertFromError.from]

/-- `<[u8] as PartialEq>::eq`. -/
@[step]
theorem slice_u8_eq_spec (s1 s2 : Slice Std.U8) :
    core.slice.cmp.PartialEqSlice.eq core.cmp.PartialEqU8 s1 s2 ⦃ (b : Bool) => b ↔ s1 = s2 ⦄ :=
  core.slice.cmp.PartialEqSlice.eq_homo_spec _ s1 s2 (fun x y => by simp [liftFun2])

/-! ## Sizes from `consts.rs`, for the arithmetic solvers -/

@[simp, scalar_tac_simps, grind =, agrind =] theorem EHDR_SIZE_val : consts.EHDR_SIZE.val = 64 := by
  simp [consts.EHDR_SIZE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem SHDR_SIZE_val : consts.SHDR_SIZE.val = 64 := by
  simp [consts.SHDR_SIZE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem PHDR_SIZE_val : consts.PHDR_SIZE.val = 56 := by
  simp [consts.PHDR_SIZE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem SYM_SIZE_val : consts.SYM_SIZE.val = 24 := by
  simp [consts.SYM_SIZE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DYN_SIZE_val : consts.DYN_SIZE.val = 16 := by
  simp [consts.DYN_SIZE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem CHDR_SIZE_val : consts.CHDR_SIZE.val = 24 := by
  simp [consts.CHDR_SIZE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem NHDR_SIZE_val : consts.NHDR_SIZE.val = 12 := by
  simp [consts.NHDR_SIZE]

/-! ## Helpers -/

@[step]
theorem to_usize.spec (v : Std.U64) :
    to_usize v ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok x => x.val = v.val
      | .Err _ => True ⦄ := by
  unfold to_usize
  step*

/-- **`string_at`**: on success, a contiguous sub-list of the table. -/
@[step]
theorem string_at.spec (table : Slice Std.U8) (off : Std.U64) :
    string_at table off ⦃ (r : core.result.Result (Slice Std.U8) Error) =>
      match r with
      | .Ok s => s.val <:+: table.val
      | .Err _ => True ⦄ := by
  unfold string_at
  step*
  rename_i h
  subst h
  exact ldb_bytes.read.IsCStrAt.infix r1_post

@[step]
theorem name_is.spec (table : Slice Std.U8) (off : Std.U32) («name» : Slice Std.U8) :
    name_is table off «name» ⦃ (_ : Bool) => True ⦄ := by
  unfold name_is
  step*

/-- **`entry_offset`**: entry `i` of the table lies inside the buffer. -/
@[step]
theorem entry_offset.spec (buf : Slice Std.U8) (base i entsize count : Std.Usize) :
    entry_offset buf base i entsize count ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok off => i.val < count.val ∧ off.val = base.val + i.val * entsize.val ∧
          off.val + entsize.val ≤ buf.length
      | .Err _ => True ⦄ := by
  unfold entry_offset
  step* by agrind

@[step]
theorem range_ok.spec (buf : Slice Std.U8) (off len : Std.Usize) :
    range_ok buf off len ⦃ (b : Bool) => b = true ↔ off.val + len.val ≤ buf.length ⦄ := by
  unfold range_ok
  step* by agrind

@[step]
theorem table_fits.spec (buf : Slice Std.U8) (base count entsize : Std.Usize) :
    table_fits buf base count entsize ⦃ (b : Bool) =>
      b = true → base.val + count.val * entsize.val ≤ buf.length ⦄ := by
  unfold table_fits
  step*

/-! ## Header parsers -/

@[step]
theorem parse_section_header.spec (buf : Slice Std.U8) (off : Std.Usize) :
    parse_section_header buf off ⦃ (r : core.result.Result SectionHeader Error) =>
      match r with
      | .Ok _ => off.val + 64 ≤ buf.length
      | .Err _ => True ⦄ := by
  unfold parse_section_header
  step* by agrind

@[step]
theorem parse_program_header.spec (buf : Slice Std.U8) (off : Std.Usize) :
    parse_program_header buf off ⦃ (r : core.result.Result ProgramHeader Error) =>
      match r with
      | .Ok _ => off.val + 56 ≤ buf.length
      | .Err _ => True ⦄ := by
  unfold parse_program_header
  step* by agrind

/-- **`parse_file_header`** is total. On success the file is at least 64 bytes long. -/
@[step]
theorem parse_file_header.spec (data : Slice Std.U8) :
    parse_file_header data ⦃ (r : core.result.Result FileHeader Error) =>
      match r with
      | .Ok _ => 64 ≤ data.length
      | .Err _ => True ⦄ := by
  unfold parse_file_header
  step*

/-- **`Elf::parse`** is total. On success the `Elf` borrows the given bytes, and each header
table it records (if non-empty) lies inside them. -/
@[step]
theorem Elf.parse.spec (data : Slice Std.U8) :
    Elf.parse data ⦃ (r : core.result.Result Elf Error) =>
      match r with
      | .Ok elf => elf.data = data ∧
          (elf.shnum.val = 0 ∨ elf.shoff.val + elf.shnum.val * 64 ≤ data.length) ∧
          (elf.phnum.val = 0 ∨ elf.phoff.val + elf.phnum.val * 56 ≤ data.length)
      | .Err _ => True ⦄ := by
  unfold Elf.parse
  step* by agrind
  all_goals (simp only [ite_bind, bind_ok]; step*)

/-! ## Accessors (total for every `Elf` value) -/

@[step] theorem Elf.impl.data.spec (self : Elf) :
    Elf.impl.data self ⦃ (d : Slice Std.U8) => d = self.data ⦄ := by
  unfold Elf.impl.data; step*
@[step] theorem Elf.impl.header.spec (self : Elf) :
    Elf.impl.header self ⦃ (h : FileHeader) => h = self.header ⦄ := by
  unfold Elf.impl.header; step*
@[step] theorem Elf.section_count.spec (self : Elf) :
    Elf.section_count self ⦃ (n : Std.Usize) => n = self.shnum ⦄ := by
  unfold Elf.section_count; step*
@[step] theorem Elf.section_name_table_index.spec (self : Elf) :
    Elf.section_name_table_index self ⦃ (n : Std.Usize) => n = self.shstrndx ⦄ := by
  unfold Elf.section_name_table_index; step*
@[step] theorem Elf.program_header_count.spec (self : Elf) :
    Elf.program_header_count self ⦃ (n : Std.Usize) => n = self.phnum ⦄ := by
  unfold Elf.program_header_count; step*
@[step] theorem SectionHeader.is_compressed.spec (sh : SectionHeader) :
    SectionHeader.is_compressed sh ⦃ (_ : Bool) => True ⦄ := by
  unfold SectionHeader.is_compressed; step*

/-- **`Elf::section`** is total; on success `i` is below the section count. -/
@[step]
theorem Elf.section.spec (self : Elf) (i : Std.Usize) :
    Elf.section self i ⦃ (r : core.result.Result SectionHeader Error) =>
      match r with
      | .Ok _ => i.val < self.shnum.val
      | .Err _ => True ⦄ := by
  unfold Elf.section
  step* by agrind

/-- **`Elf::program_header`** is total; on success `i` is below the program header count. -/
@[step]
theorem Elf.program_header.spec (self : Elf) (i : Std.Usize) :
    Elf.program_header self i ⦃ (r : core.result.Result ProgramHeader Error) =>
      match r with
      | .Ok _ => i.val < self.phnum.val
      | .Err _ => True ⦄ := by
  unfold Elf.program_header
  step* by agrind

/-- **`Elf::section_data`** is total; the bytes returned are a contiguous part of the file. -/
@[step]
theorem Elf.section_data.spec (self : Elf) (sh : SectionHeader) :
    Elf.section_data self sh ⦃ (r : core.result.Result (Slice Std.U8) Error) =>
      match r with
      | .Ok d => d.val <:+: self.data.val
      | .Err _ => True ⦄ := by
  unfold Elf.section_data
  step* by agrind

/-- **`Elf::segment_data`** is total; the bytes returned are a contiguous part of the file. -/
@[step]
theorem Elf.segment_data.spec (self : Elf) (ph : ProgramHeader) :
    Elf.segment_data self ph ⦃ (r : core.result.Result (Slice Std.U8) Error) =>
      match r with
      | .Ok d => d.val <:+: self.data.val
      | .Err _ => True ⦄ := by
  unfold Elf.segment_data
  step* by agrind

/-- **`Elf::section_name_table`** is total; it is a contiguous part of the file. -/
@[step]
theorem Elf.section_name_table.spec (self : Elf) :
    Elf.section_name_table self ⦃ (r : core.result.Result (Slice Std.U8) Error) =>
      match r with
      | .Ok d => d.val <:+: self.data.val
      | .Err _ => True ⦄ := by
  unfold Elf.section_name_table
  step*

/-- **`Elf::section_name`** is total; the name is a contiguous part of the file. -/
@[step]
theorem Elf.section_name.spec (self : Elf) (sh : SectionHeader) :
    Elf.section_name self sh ⦃ (r : core.result.Result (Slice Std.U8) Error) =>
      match r with
      | .Ok d => d.val <:+: self.data.val
      | .Err _ => True ⦄ := by
  unfold Elf.section_name
  step* by agrind
  have e := ok_of_branch cf_post ‹_›
  simp only [e] at *
  cases r
  · exact List.IsInfix.trans r_post ‹_›
  · trivial

/-- **`Elf::compression_header`** is total. -/
@[step]
theorem Elf.compression_header.spec (self : Elf) (sh : SectionHeader) :
    Elf.compression_header self sh ⦃ (_ : core.result.Result (Option CompressionHeader) Error) =>
      True ⦄ := by
  unfold Elf.compression_header
  step*

/-! ## Loops over the header tables

Each loop runs `i` from `0` while `i < count`, so it terminates with measure `count - i`,
and `i + 1` cannot overflow. A returned index is below the count. -/

/-- Postcondition of the index-search loops. -/
def IndexBelow (n : Std.Usize) : core.result.Result (Option Std.Usize) Error → Prop
  | .Ok (some j) => j.val < n.val
  | _ => True

/-- Postcondition of one iteration of an index-search loop. -/
def IndexStep (n i : Std.Usize) :
    ControlFlow Std.Usize (core.result.Result (Option Std.Usize) Error) → Prop
  | .done r => IndexBelow n r
  | .cont j => j.val ≤ n.val ∧ n.val - j.val < n.val - i.val

theorem index_loop_spec (n : Std.Usize)
    (body : Std.Usize → Result (ControlFlow Std.Usize (core.result.Result (Option Std.Usize) Error)))
    (hbody : ∀ i : Std.Usize, i.val ≤ n.val → body i ⦃ IndexStep n i ⦄) :
    loop body 0#usize ⦃ IndexBelow n ⦄ :=
  loop.spec_decr_nat (fun j : Std.Usize => n.val - j.val) (fun j => j.val ≤ n.val) _ body _
    (fun i hi => by
      apply WP.spec_mono (hbody i hi)
      rintro (_ | _) h <;> simpa [IndexStep] using h)
    (by simp)

theorem Elf.section_index_by_type_loop.body.spec (s : Slice Std.U8) (fh : FileHeader)
    (i i1 i2 i3 i4 : Std.Usize) (sh_type : Std.U32) (i5 : Std.Usize) (h : i5.val ≤ i1.val) :
    Elf.section_index_by_type_loop.body s fh i i1 i2 i3 i4 sh_type i5 ⦃ IndexStep i1 i5 ⦄ := by
  unfold Elf.section_index_by_type_loop.body
  step* by agrind
  all_goals simp only [IndexStep, IndexBelow]
  all_goals agrind

/-- **`Elf::section_index_by_type`** is total; a returned index is a valid section index. -/
@[step]
theorem Elf.section_index_by_type.spec (self : Elf) (sh_type : Std.U32) :
    Elf.section_index_by_type self sh_type ⦃ IndexBelow self.shnum ⦄ := by
  unfold Elf.section_index_by_type Elf.section_index_by_type_loop
  exact index_loop_spec _ _ (fun i hi => Elf.section_index_by_type_loop.body.spec _ _ _ _ _ _ _ _ i hi)

theorem Elf.program_header_index_by_type_loop.body.spec (s : Slice Std.U8) (fh : FileHeader)
    (i i1 i2 i3 i4 : Std.Usize) (p_type : Std.U32) (i5 : Std.Usize) (h : i5.val ≤ i4.val) :
    Elf.program_header_index_by_type_loop.body s fh i i1 i2 i3 i4 p_type i5 ⦃ IndexStep i4 i5 ⦄ := by
  unfold Elf.program_header_index_by_type_loop.body
  step* by agrind
  all_goals simp only [IndexStep, IndexBelow]
  all_goals agrind

/-- **`Elf::program_header_index_by_type`** is total; a returned index is a valid program
header index. -/
@[step]
theorem Elf.program_header_index_by_type.spec (self : Elf) (p_type : Std.U32) :
    Elf.program_header_index_by_type self p_type ⦃ IndexBelow self.phnum ⦄ := by
  unfold Elf.program_header_index_by_type Elf.program_header_index_by_type_loop
  exact index_loop_spec _ _
    (fun i hi => Elf.program_header_index_by_type_loop.body.spec _ _ _ _ _ _ _ _ i hi)

theorem Elf.find_section_named_loop.body.spec (s : Slice Std.U8) (fh : FileHeader)
    (i i1 i2 i3 i4 : Std.Usize) (table «name» : Slice Std.U8) (i5 : Std.Usize)
    (h : i5.val ≤ i1.val) :
    Elf.find_section_named_loop.body s fh i i1 i2 i3 i4 table «name» i5 ⦃ IndexStep i1 i5 ⦄ := by
  unfold Elf.find_section_named_loop.body
  step* by agrind
  all_goals simp only [IndexStep, IndexBelow]
  all_goals agrind

@[step]
theorem Elf.find_section_named.spec (self : Elf) (table «name» : Slice Std.U8) :
    Elf.find_section_named self table «name» ⦃ IndexBelow self.shnum ⦄ := by
  unfold Elf.find_section_named Elf.find_section_named_loop
  exact index_loop_spec _ _
    (fun i hi => Elf.find_section_named_loop.body.spec _ _ _ _ _ _ _ _ _ i hi)

/-- **`Elf::section_index_by_name`** is total; a returned index is a valid section index. -/
@[step]
theorem Elf.section_index_by_name.spec (self : Elf) («name» : Slice Std.U8) :
    Elf.section_index_by_name self «name» ⦃ IndexBelow self.shnum ⦄ := by
  unfold Elf.section_index_by_name
  step* by agrind
  simp [IndexBelow, *]

theorem Elf.vaddr_to_offset_loop.body.spec (s : Slice Std.U8) (fh : FileHeader)
    (i i1 i2 i3 i4 : Std.Usize) (addr : Std.U64) (i5 : Std.Usize) (h : i5.val ≤ i4.val) :
    Elf.vaddr_to_offset_loop.body s fh i i1 i2 i3 i4 addr i5 ⦃ r =>
      match r with
      | .done _ => True
      | .cont j => j.val ≤ i4.val ∧ i4.val - j.val < i4.val - i5.val ⦄ := by
  unfold Elf.vaddr_to_offset_loop.body
  step*

/-- **`Elf::vaddr_to_offset`** is total. -/
@[step]
theorem Elf.vaddr_to_offset.spec (self : Elf) (addr : Std.U64) :
    Elf.vaddr_to_offset self addr ⦃ (_ : core.result.Result (Option Std.U64) Error) => True ⦄ := by
  unfold Elf.vaddr_to_offset Elf.vaddr_to_offset_loop
  apply loop.spec_decr_nat (fun j : Std.Usize => self.phnum.val - j.val)
    (fun j => j.val ≤ self.phnum.val)
  · intro j hj
    apply WP.spec_mono (Elf.vaddr_to_offset_loop.body.spec _ _ _ _ _ _ _ addr j hj)
    rintro (_ | _) h <;> simp_all
  · simp

end ldb_core.ldb_elf
