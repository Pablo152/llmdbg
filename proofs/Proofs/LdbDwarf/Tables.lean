/-
Proofs about the Aeneas translation of `core/ldb-dwarf/src/tables.rs`
(namespace `ldb_core.ldb_dwarf.tables`).

L1: every function is total (no precondition on any `@[step]` triple). On success:

* `string_at` and `attr_string` return a contiguous sub-list (`<:+:`) of the string section
  (or, for an inline string, of `.debug_info`) they read;
* `entry_off` returns an entry that lies in the table's section;
* the contribution headers lie in their section: `off < end ≤ sec.length`, and the first
  entry (`base`, and for list tables the first list `lists_off`) is at most at `end`;
* `section_offset` returns an offset at most the section length.
-/
import Proofs.LdbDwarf.Unit

set_option linter.unusedTactic false
set_option linter.unreachableTactic false

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_dwarf.tables

/-- **`string_at`**: on success a contiguous part of `sec`. -/
@[step]
theorem string_at.spec (sec : Slice Std.U8) (off : Std.U64) :
    string_at sec off ⦃ (r : core.result.Result (Slice Std.U8) Error) =>
      match r with
      | .Ok s => s.val <:+: sec.val
      | .Err _ => True ⦄ := by
  unfold string_at
  step*
  simp only [‹r1 = _›] at r1_post
  exact ldb_bytes.read.IsCStrAt.infix r1_post

/-- **`entry_off`**: on success entry `index` lies in `sec`. -/
@[step]
theorem entry_off.spec (sec : Slice Std.U8) (base index : Std.U64) (size : Std.U8) :
    entry_off sec base index size ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok p => p.val + size.val ≤ sec.length
      | .Err _ => True ⦄ := by
  unfold entry_off
  step_auto
  all_goals
    resolve_branches
    first | scalar_tac | agrind

@[step]
theorem str_offset.spec (str_offsets : Slice Std.U8) (offset_size : Std.U8) (base index : Std.U64) :
    str_offset str_offsets offset_size base index
      ⦃ (_ : core.result.Result Std.U64 Error) => True ⦄ := by
  unfold str_offset
  step*

@[step]
theorem address.spec (addr : Slice Std.U8) (address_size : Std.U8) (base index : Std.U64) :
    address addr address_size base index ⦃ (_ : core.result.Result Std.U64 Error) => True ⦄ := by
  unfold address
  step*

@[step]
theorem list_offset.spec (sec : Slice Std.U8) (offset_size : Std.U8) (base index : Std.U64) :
    list_offset sec offset_size base index ⦃ (_ : core.result.Result Std.U64 Error) => True ⦄ := by
  unfold list_offset
  step*

/-- **`attr_string`**: on success the string is a contiguous part of `.debug_info` (inline
strings), `.debug_str`, `.debug_line_str` or the supplementary `.debug_str`. -/
@[step]
theorem attr_string.spec (secs : Sections) (enc : form.Encoding) (str_offsets_base : Std.U64)
    (v : form.AttrValue) :
    attr_string secs enc str_offsets_base v
      ⦃ (r : core.result.Result (Option (Slice Std.U8)) Error) =>
      match r with
      | .Ok (some s) => s.val <:+: secs.info.val ∨ s.val <:+: secs.str.val ∨
          s.val <:+: secs.line_str.val ∨ s.val <:+: secs.sup_str.val
      | _ => True ⦄ := by
  unfold attr_string
  split
  all_goals step_auto
  all_goals
    resolve_branches
    first | simp_all | agrind

@[step]
theorem attr_address.spec (addr : Slice Std.U8) (enc : form.Encoding) (addr_base : Std.U64)
    (v : form.AttrValue) :
    attr_address addr enc addr_base v ⦃ (_ : core.result.Result (Option Std.U64) Error) => True ⦄ := by
  unfold attr_address
  split
  all_goals step*

/-- **`str_offsets_header_at`**: on success the contribution lies in `sec` after `off`, and
its first entry is inside it. -/
@[step]
theorem str_offsets_header_at.spec (sec : Slice Std.U8) (off : Std.Usize) :
    str_offsets_header_at sec off ⦃ (r : core.result.Result StrOffsetsHeader Error) =>
      match r with
      | .Ok h => h.offset = off ∧ off.val < h.base.val ∧ h.base.val ≤ h.«end».val ∧
          h.«end».val ≤ sec.length
      | .Err _ => True ⦄ := by
  unfold str_offsets_header_at
  step_auto
  all_goals
    resolve_branches
    try simp only [unit.ILPost] at *
    first | scalar_tac | agrind

/-- **`addr_header_at`**: on success the contribution lies in `sec` after `off`, and its first
entry is inside it. -/
@[step]
theorem addr_header_at.spec (sec : Slice Std.U8) (off : Std.Usize) :
    addr_header_at sec off ⦃ (r : core.result.Result AddrHeader Error) =>
      match r with
      | .Ok h => h.offset = off ∧ off.val < h.base.val ∧ h.base.val ≤ h.«end».val ∧
          h.«end».val ≤ sec.length
      | .Err _ => True ⦄ := by
  unfold addr_header_at
  step_auto
  all_goals
    resolve_branches
    try simp only [unit.ILPost] at *
    first | scalar_tac | agrind

/-- **`list_table_header_at`**: on success the table lies in `sec` after `off`; its offset
array starts at `base` and the lists at `lists_off`, both inside it. -/
@[step]
theorem list_table_header_at.spec (sec : Slice Std.U8) (off : Std.Usize) :
    list_table_header_at sec off ⦃ (r : core.result.Result ListTableHeader Error) =>
      match r with
      | .Ok h => h.offset = off ∧ off.val < h.base.val ∧ h.base.val ≤ h.lists_off.val ∧
          h.lists_off.val ≤ h.«end».val ∧ h.«end».val ≤ sec.length
      | .Err _ => True ⦄ := by
  unfold list_table_header_at
  step_auto
  all_goals
    resolve_branches
    try simp only [unit.ILPost] at *
    first | scalar_tac | agrind

@[step] theorem small_header_size.spec (offset_size : Std.U8) :
    small_header_size offset_size ⦃ (_ : Std.U64) => True ⦄ := by
  unfold small_header_size; step*

@[step] theorem list_header_size.spec (offset_size : Std.U8) :
    list_header_size offset_size ⦃ (_ : Std.U64) => True ⦄ := by
  unfold list_header_size; step*

/-- **`entries_between`** is total (the division is by a nonzero size). -/
@[step]
theorem entries_between.spec (base «end» : Std.Usize) (size : Std.U8) :
    entries_between base «end» size ⦃ (_ : Std.Usize) => True ⦄ := by
  unfold entries_between
  step*

/-- **`section_offset`**: on success at most the length of `sec`. -/
@[step]
theorem section_offset.spec (sec : Slice Std.U8) (off : Std.U64) :
    section_offset sec off ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok o => o.val = off.val ∧ o.val ≤ sec.length
      | .Err _ => True ⦄ := by
  unfold section_offset
  step_auto
  all_goals
    resolve_branches
    first | scalar_tac | agrind

end ldb_core.ldb_dwarf.tables
