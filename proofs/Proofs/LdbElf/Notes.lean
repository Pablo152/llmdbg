/-
Proofs about the Aeneas translation of `core/ldb-elf/src/notes.rs`
(namespace `ldb_core.ldb_elf.notes`).

L1: every function is total (see `Proofs/LdbElf/Elf.lean` for what the triples mean). The
note walk `build_id_note` terminates because each step moves strictly forward inside the
area (`h.next > off`, else the walk stops). A returned build ID is a contiguous part of the
file.
-/
import Proofs.LdbElf.Elf

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_elf.notes

/-- An optional byte slice that, if present, is a contiguous part of `data`. -/
def SubOpt (data : Slice Std.U8) : Option (Slice Std.U8) → Prop
  | some d => d.val <:+: data.val
  | none => True

@[simp, grind ., agrind .] theorem SubOpt.none (data : Slice Std.U8) : SubOpt data none := trivial

theorem SubOpt.mono {a b : Slice Std.U8} {o : Option (Slice Std.U8)} (h : SubOpt a o)
    (hab : a.val <:+: b.val) : SubOpt b o := by
  cases o with
  | none => trivial
  | some d => exact List.IsInfix.trans h hab

@[step] theorem note_align.spec (align : Std.U64) :
    note_align align ⦃ (a : Std.Usize) => a.val = 4 ∨ a.val = 8 ⦄ := by
  unfold note_align; step*

@[step]
theorem align_up.spec (x align : Std.Usize) :
    align_up x align ⦃ (_ : core.result.Result Std.Usize Error) => True ⦄ := by
  unfold align_up
  simp only [ite_bind, bind_ok]
  step*

/-- **`note_header_at`** is total. -/
@[step]
theorem note_header_at.spec (data : Slice Std.U8) (off align : Std.Usize) :
    note_header_at data off align ⦃ (_ : core.result.Result NoteHeader Error) => True ⦄ := by
  unfold note_header_at
  step* by agrind
  simp only [ite_bind, bind_ok]
  step*

/-- **`note_at`** is total; the note's name and descriptor are parts of the note area. -/
@[step]
theorem note_at.spec (data : Slice Std.U8) (off align : Std.Usize) :
    note_at data off align ⦃ (r : core.result.Result (Option (Note × Std.Usize)) Error) =>
      match r with
      | .Ok (some (n, _)) => n.name.val <:+: data.val ∧ n.desc.val <:+: data.val
      | _ => True ⦄ := by
  unfold note_at
  step* by agrind
  simp only [ite_bind, bind_ok, Std.bind_assoc]
  step* by agrind
  -- Left: the case where a trailing NUL was cut off the name.
  have e1 := ok_of_branch cf1_post ‹_›
  have e2 := ok_of_branch cf2_post ‹_›
  simp only [e1, e2] at r1_post r2_post
  refine ⟨List.IsInfix.trans ?_ r1_post.2.2, r2_post.2.2⟩
  rw [name_post, List.slice]; exact take_drop_infix _ _ _

/-- **`is_gnu`** is total: the indices it reads are below the length it has just checked. -/
@[step]
theorem is_gnu.spec («name» : Slice Std.U8) : is_gnu «name» ⦃ (_ : Bool) => True ⦄ := by
  unfold is_gnu
  step*

@[step]
theorem is_build_id.spec (data : Slice Std.U8) (h : NoteHeader) :
    is_build_id data h ⦃ (_ : Bool) => True ⦄ := by
  unfold is_build_id
  step*

theorem build_id_note_loop.body.spec (data : Slice Std.U8) (align off : Std.Usize) :
    build_id_note_loop.body data align off ⦃ r =>
      match r with
      | .done _ => True
      | .cont off' => data.length - off'.val < data.length - off.val ⦄ := by
  unfold build_id_note_loop.body
  step* by agrind

/-- **`build_id_note`** is total: the walk terminates on every input. -/
@[step]
theorem build_id_note.spec (data : Slice Std.U8) (align : Std.Usize) :
    build_id_note data align ⦃ (_ : Option NoteHeader) => True ⦄ := by
  unfold build_id_note build_id_note_loop
  apply loop.spec_decr_nat (fun off : Std.Usize => data.length - off.val) (fun _ => True)
  · intro off _
    apply WP.spec_mono (build_id_note_loop.body.spec data align off)
    rintro (_ | _) h <;> simp_all
  · trivial

/-- **`build_id_in`** is total; the build ID is part of the note area. -/
@[step]
theorem build_id_in.spec (data : Slice Std.U8) (align : Std.Usize) :
    build_id_in data align ⦃ SubOpt data ⦄ := by
  unfold build_id_in
  step as ⟨o⟩
  split
  · simp [SubOpt]
  · step as ⟨r, hr⟩
    split
    · simp only [SubOpt, WP.spec_ok]
      simp only at hr
      exact hr.2.2
    · simp [SubOpt]

@[step]
theorem Elf.section_build_id.spec (self : Elf) (i : Std.Usize) :
    Elf.section_build_id self i ⦃ (r : core.result.Result (Option (Slice Std.U8)) Error) =>
      match r with
      | .Ok o => SubOpt self.data o
      | .Err _ => True ⦄ := by
  unfold Elf.section_build_id
  step*
  simp only [‹r1 = _›] at r1_post
  exact SubOpt.mono o_post r1_post

@[step]
theorem Elf.segment_build_id.spec (self : Elf) (i : Std.Usize) :
    Elf.segment_build_id self i ⦃ (r : core.result.Result (Option (Slice Std.U8)) Error) =>
      match r with
      | .Ok o => SubOpt self.data o
      | .Err _ => True ⦄ := by
  unfold Elf.segment_build_id
  step*
  simp only [‹r1 = _›] at r1_post
  exact SubOpt.mono o_post r1_post

/-- Postcondition of one iteration of a build-ID search loop over `n` entries. -/
def IdStep (data : Slice Std.U8) (n i : Std.Usize) :
    ControlFlow Std.Usize (core.result.Result (Option (Slice Std.U8)) Error) → Prop
  | .done (.Ok o) => SubOpt data o
  | .done (.Err _) => True
  | .cont j => j.val ≤ n.val ∧ n.val - j.val < n.val - i.val

/-- Postcondition of the build-ID searches: a build ID returned (`Ok (some d)`) is a
contiguous part of `data`. -/
def IdPost (data : Slice Std.U8) : core.result.Result (Option (Slice Std.U8)) Error → Prop
  | .Ok o => SubOpt data o
  | .Err _ => True

theorem id_loop_spec (data : Slice Std.U8) (n : Std.Usize)
    (body : Std.Usize →
      Result (ControlFlow Std.Usize (core.result.Result (Option (Slice Std.U8)) Error)))
    (hbody : ∀ i : Std.Usize, i.val ≤ n.val → body i ⦃ IdStep data n i ⦄) :
    loop body 0#usize ⦃ IdPost data ⦄ :=
  loop.spec_decr_nat (fun j : Std.Usize => n.val - j.val) (fun j => j.val ≤ n.val) _ body _
    (fun i hi => by
      apply WP.spec_mono (hbody i hi)
      intro r h
      match r, h with
      | .done (.Ok _), h => exact h
      | .done (.Err _), _ => trivial
      | .cont _, h => exact h)
    (by simp)

theorem Elf.build_id_in_sections_loop.body.spec (s : Slice Std.U8) (fh : FileHeader)
    (i i1 i2 i3 i4 i5 : Std.Usize) (h : i5.val ≤ i1.val) :
    Elf.build_id_in_sections_loop.body s fh i i1 i2 i3 i4 i5 ⦃ IdStep s i1 i5 ⦄ := by
  unfold Elf.build_id_in_sections_loop.body
  step* by agrind
  all_goals simp only [IdStep]
  · have e := ok_of_branch cf_post ‹_›
    simp only [e] at r_post
    exact r_post
  · agrind
  · simp [‹r1 = _›]
  · simp

@[step]
theorem Elf.build_id_in_sections.spec (self : Elf) :
    Elf.build_id_in_sections self ⦃ IdPost self.data ⦄ := by
  unfold Elf.build_id_in_sections Elf.build_id_in_sections_loop
  exact id_loop_spec _ _ _
    (fun i hi => Elf.build_id_in_sections_loop.body.spec _ _ _ _ _ _ _ i hi)

theorem Elf.build_id_in_segments_loop.body.spec (s : Slice Std.U8) (fh : FileHeader)
    (i i1 i2 i3 i4 i5 : Std.Usize) (h : i5.val ≤ i4.val) :
    Elf.build_id_in_segments_loop.body s fh i i1 i2 i3 i4 i5 ⦃ IdStep s i4 i5 ⦄ := by
  unfold Elf.build_id_in_segments_loop.body
  step* by agrind
  all_goals simp only [IdStep]
  · have e := ok_of_branch cf_post ‹_›
    simp only [e] at r_post
    exact r_post
  · agrind
  · simp [‹r1 = _›]
  · simp

@[step]
theorem Elf.build_id_in_segments.spec (self : Elf) :
    Elf.build_id_in_segments self ⦃ IdPost self.data ⦄ := by
  unfold Elf.build_id_in_segments Elf.build_id_in_segments_loop
  exact id_loop_spec _ _ _
    (fun i hi => Elf.build_id_in_segments_loop.body.spec _ _ _ _ _ _ _ i hi)

/-- **`Elf::build_id`** is total; a build ID it returns is a contiguous part of the file. -/
@[step]
theorem Elf.build_id.spec (self : Elf) :
    Elf.build_id self ⦃ IdPost self.data ⦄ := by
  unfold Elf.build_id
  step*
  · have e := ok_of_branch cf_post ‹_›
    simp only [e] at r_post
    exact r_post
  · simp_all [IdPost]

end ldb_core.ldb_elf.notes
