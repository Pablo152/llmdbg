/-
Proofs about the directory and file tables of `core/ldb-line/src/lib.rs` (DWARF 2-4 lists of
NUL-terminated names and file entries, DWARF 5 entry formats and entries).

L1: every function is total. The walks terminate: `v4_count_dirs` and `v4_count_files` move
`p` strictly forward inside the header (measure `len - p`), the others count a bounded
index. `Error::NoProgress`:
* is unreachable in `v4_count_dirs` and `v4_count_files` (`cstr_end` and `v4_file_end` always
  move forward);
* in `v5_nth_entry` (and so `v5_list`) it can only come back when the entry format is empty
  (`fmt_count = 0`) or `offset_size = 0`: every supported form occupies at least one byte
  (`read_form.spec`). `parse` never builds such a header with entries (`v5_list` rejects
  entries with an empty format, and `offset_size` is 4 or 8), but `v5_nth_entry` itself does
  not know that.
-/
import Proofs.LdbLine.Helpers

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_line

/-! ## DWARF 2-4 -/

theorem v4_count_dirs_loop.body.spec (hdr : Slice Std.U8) (p : Std.Usize) (n : Std.U64) :
    v4_count_dirs_loop.body hdr p n ⦃ LoopPost NotNoProgress (fun _ => True)
      (fun st => hdr.length - st.1.val) (p, n) ⦄ := by
  unfold v4_count_dirs_loop.body LoopPost NotNoProgress
  step_auto

/-- **`v4_count_dirs`** is total, and never fails with `NoProgress`. -/
@[step]
theorem v4_count_dirs.spec (hdr : Slice Std.U8) (off : Std.Usize) :
    v4_count_dirs hdr off ⦃ NotNoProgress ⦄ := by
  unfold v4_count_dirs v4_count_dirs_loop
  apply loop_spec (fun st => hdr.length - st.1.val) (fun _ => True)
  · rintro ⟨p, n⟩ _
    exact v4_count_dirs_loop.body.spec hdr p n
  · trivial

/-- **`v4_file_end`**: moves forward and stays inside the buffer. -/
@[step]
theorem v4_file_end.spec (buf : Slice Std.U8) (off : Std.Usize) :
    v4_file_end buf off ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok q => off.val < q.val ∧ q.val ≤ buf.length
      | .Err e => e ≠ .NoProgress ⦄ := by
  unfold v4_file_end
  step_auto
  simp only [SkipPost] at r_post
  agrind

@[step]
theorem v4_file_entry.spec (buf : Slice Std.U8) (off : Std.Usize) :
    v4_file_entry buf off ⦃ NotNoProgress ⦄ := by
  unfold v4_file_entry NotNoProgress
  step_auto

theorem v4_count_files_loop.body.spec (hdr : Slice Std.U8) (p : Std.Usize) (n : Std.U64) :
    v4_count_files_loop.body hdr p n ⦃ LoopPost NotNoProgress (fun _ => True)
      (fun st => hdr.length - st.1.val) (p, n) ⦄ := by
  unfold v4_count_files_loop.body LoopPost NotNoProgress
  step_auto

/-- **`v4_count_files`** is total, and never fails with `NoProgress`. -/
@[step]
theorem v4_count_files.spec (hdr : Slice Std.U8) (off : Std.Usize) :
    v4_count_files hdr off ⦃ NotNoProgress ⦄ := by
  unfold v4_count_files v4_count_files_loop
  apply loop_spec (fun st => hdr.length - st.1.val) (fun _ => True)
  · rintro ⟨p, n⟩ _
    exact v4_count_files_loop.body.spec hdr p n
  · trivial

theorem v4_nth_dir_loop.body.spec (buf : Slice Std.U8) (n : Std.U64) (p : Std.Usize)
    (i : Std.U64) (hi : i.val ≤ n.val) :
    v4_nth_dir_loop.body buf n p i ⦃ LoopPost NotNoProgress (fun st => st.2.val ≤ n.val)
      (fun st => n.val - st.2.val) (p, i) ⦄ := by
  unfold v4_nth_dir_loop.body LoopPost NotNoProgress
  step_auto

@[step]
theorem v4_nth_dir.spec (buf : Slice Std.U8) (off : Std.Usize) (n : Std.U64) :
    v4_nth_dir buf off n ⦃ NotNoProgress ⦄ := by
  unfold v4_nth_dir v4_nth_dir_loop
  apply loop_spec (fun st => n.val - st.2.val) (fun st => st.2.val ≤ n.val)
  · rintro ⟨p, i⟩ h
    exact v4_nth_dir_loop.body.spec buf n p i h
  · simp

theorem v4_nth_file_loop.body.spec (buf : Slice Std.U8) (n : Std.U64) (p : Std.Usize)
    (i : Std.U64) (hi : i.val ≤ n.val) :
    v4_nth_file_loop.body buf n p i ⦃ LoopPost NotNoProgress (fun st => st.2.val ≤ n.val)
      (fun st => n.val - st.2.val) (p, i) ⦄ := by
  unfold v4_nth_file_loop.body LoopPost NotNoProgress
  step_auto

@[step]
theorem v4_nth_file.spec (buf : Slice Std.U8) (off : Std.Usize) (n : Std.U64) :
    v4_nth_file buf off n ⦃ NotNoProgress ⦄ := by
  unfold v4_nth_file v4_nth_file_loop
  apply loop_spec (fun st => n.val - st.2.val) (fun st => st.2.val ≤ n.val)
  · rintro ⟨p, i⟩ h
    exact v4_nth_file_loop.body.spec buf n p i h
  · simp

/-! ## DWARF 5 -/

@[step]
theorem form_supported.spec (form : Std.U64) : form_supported form ⦃ (_ : Bool) => True ⦄ := by
  unfold form_supported
  step*

theorem check_format_loop.body.spec (hdr : Slice Std.U8) (count : Std.U8) (p : Std.Usize)
    (i : Std.U8) (hi : i.val ≤ count.val) :
    check_format_loop.body hdr count p i ⦃ LoopPost NotNoProgress
      (fun st => st.2.val ≤ count.val) (fun st => count.val - st.2.val) (p, i) ⦄ := by
  unfold check_format_loop.body LoopPost NotNoProgress
  step_auto

@[step]
theorem check_format.spec (hdr : Slice Std.U8) (off : Std.Usize) (count : Std.U8) :
    check_format hdr off count ⦃ NotNoProgress ⦄ := by
  unfold check_format check_format_loop
  apply loop_spec (fun st => count.val - st.2.val) (fun st => st.2.val ≤ count.val)
  · rintro ⟨p, i⟩ h
    exact check_format_loop.body.spec hdr count p i h
  · simp

@[step]
theorem block.spec (buf : Slice Std.U8) (off len : Std.Usize) :
    block buf off len ⦃ (r : core.result.Result (Value × Std.Usize) Error) =>
      match r with
      | .Ok (_, e) => e.val = off.val + len.val ∧ e.val ≤ buf.length
      | .Err e => e ≠ .NoProgress ⦄ := by
  unfold block
  step_auto

/-- **`read_form`** is total. Every value it reads occupies at least one byte (given a
nonzero `offset_size`), so the offset moves forward. -/
@[step]
theorem read_form.spec (buf : Slice Std.U8) (off : Std.Usize) (form : Std.U64)
    (offset_size : Std.U8) :
    read_form buf off form offset_size ⦃ (r : core.result.Result (Value × Std.Usize) Error) =>
      match r with
      | .Ok (_, q) => off.val ≤ q.val ∧ (offset_size.val ≠ 0 → off.val < q.val)
      | .Err e => e ≠ .NoProgress ⦄ := by
  unfold read_form
  step_auto
  all_goals (try simp only [NotNoProgress] at *)
  all_goals finish_results

@[step]
theorem apply.spec (e : Entry) (ct : Std.U64) (v : Value) :
    apply e ct v ⦃ (_ : Entry) => True ⦄ := by
  unfold apply
  split <;> step*

/-- Invariant of `v5_entry`: the entry offset has not moved back, and has moved forward once
a field was read (with a nonzero `offset_size`). -/
def V5EntryInv (offset_size fmt_count : Std.U8) (off : Std.Usize)
    (st : Entry × Std.Usize × Std.Usize × Std.U8) : Prop :=
  off.val ≤ st.2.2.1.val ∧ (st.2.2.2.val ≠ 0 → offset_size.val ≠ 0 → off.val < st.2.2.1.val) ∧
    st.2.2.2.val ≤ fmt_count.val

/-- Postcondition of `v5_entry`. -/
def V5EntryPost (offset_size fmt_count : Std.U8) (off : Std.Usize) :
    core.result.Result (Entry × Std.Usize) Error → Prop
  | .Ok (_, q) => off.val ≤ q.val ∧ (fmt_count.val ≠ 0 → offset_size.val ≠ 0 → off.val < q.val)
  | .Err e => e ≠ .NoProgress

theorem v5_entry_loop.body.spec (buf : Slice Std.U8) (offset_size fmt_count : Std.U8)
    (off : Std.Usize) (e : Entry) (f p : Std.Usize) (i : Std.U8)
    (hinv : V5EntryInv offset_size fmt_count off (e, f, p, i)) :
    v5_entry_loop.body buf offset_size fmt_count e f p i ⦃ LoopPost
      (V5EntryPost offset_size fmt_count off) (V5EntryInv offset_size fmt_count off)
      (fun st => fmt_count.val - st.2.2.2.val) (e, f, p, i) ⦄ := by
  obtain ⟨h1, h2, h3⟩ := hinv
  simp only at h1 h2 h3
  unfold v5_entry_loop.body LoopPost V5EntryPost V5EntryInv
  step_auto

/-- **`v5_entry`** is total. The offset never moves back, and moves forward when the format
has a field and `offset_size` is not 0. -/
@[step]
theorem v5_entry.spec (buf : Slice Std.U8) (offset_size : Std.U8) (fmt : Std.Usize)
    (fmt_count : Std.U8) (off : Std.Usize) :
    v5_entry buf offset_size fmt fmt_count off ⦃ V5EntryPost offset_size fmt_count off ⦄ := by
  unfold v5_entry v5_entry_loop
  apply loop_spec (fun st => fmt_count.val - st.2.2.2.val)
    (V5EntryInv offset_size fmt_count off)
  · rintro ⟨e, f, p, i⟩ h
    exact v5_entry_loop.body.spec buf offset_size fmt_count off e f p i h
  · simp [V5EntryInv]

/-- `NoProgress` only for an empty entry format (with entries to skip) or a zero
`offset_size`. -/
def NoProgressOnlyIf (offset_size fmt_count : Std.U8) (n : Std.U64) {T : Type} :
    core.result.Result T Error → Prop
  | .Ok _ => True
  | .Err e => e = .NoProgress → (fmt_count.val = 0 ∧ 0 < n.val) ∨ offset_size.val = 0

theorem v5_nth_entry_loop.body.spec (buf : Slice Std.U8) (offset_size : Std.U8)
    (fmt : Std.Usize) (fmt_count : Std.U8) (n : Std.U64) (p : Std.Usize) (i : Std.U64)
    (hi : i.val ≤ n.val) :
    v5_nth_entry_loop.body buf offset_size fmt fmt_count n p i ⦃ LoopPost
      (NoProgressOnlyIf offset_size fmt_count n) (fun st => st.2.val ≤ n.val)
      (fun st => n.val - st.2.val) (p, i) ⦄ := by
  unfold v5_nth_entry_loop.body LoopPost NoProgressOnlyIf
  step_auto
  all_goals simp only [V5EntryPost] at *
  all_goals finish_results

/-- **`v5_nth_entry`** is total; it fails with `NoProgress` only for an empty entry format or
a zero `offset_size`. -/
@[step]
theorem v5_nth_entry.spec (buf : Slice Std.U8) (offset_size : Std.U8) (fmt : Std.Usize)
    (fmt_count : Std.U8) (off : Std.Usize) (n : Std.U64) :
    v5_nth_entry buf offset_size fmt fmt_count off n ⦃ NoProgressOnlyIf offset_size fmt_count n ⦄ := by
  unfold v5_nth_entry v5_nth_entry_loop
  apply loop_spec (fun st => n.val - st.2.val) (fun st => st.2.val ≤ n.val)
  · rintro ⟨p, i⟩ h
    exact v5_nth_entry_loop.body.spec buf offset_size fmt fmt_count n p i h
  · simp

/-- **`v5_list`** is total. `NoProgress` is unreachable when `offset_size` is not 0: an empty
format with entries is rejected first (`BadEntryFormat`). -/
@[step]
theorem v5_list.spec (hdr : Slice Std.U8) (offset_size : Std.U8) (off : Std.Usize) :
    v5_list hdr offset_size off ⦃ (r : core.result.Result
      (Std.Usize × Std.U8 × Std.Usize × Std.U64 × Std.Usize) Error) =>
      match r with
      | .Ok _ => True
      | .Err e => e = .NoProgress → offset_size.val = 0 ⦄ := by
  unfold v5_list
  step_auto
  all_goals simp only [NoProgressOnlyIf, NotNoProgress] at *
  all_goals finish_results

end ldb_core.ldb_line
