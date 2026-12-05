/-
Proofs about the entry parsers of `core/ldb-cfi/src/lib.rs` (namespace `ldb_core.ldb_cfi`):
length and id fields (`entry_length`, `entry_id`, `entry_header`, `next_entry_offset`), CIEs
(`cie_at` and its helpers, the augmentation loop), FDEs (`fde_at`, `Fde::contains`), and the
linear FDE search `find_fde_linear`.

L1: every function is total. Beyond that:
* `entry_header` returns `off + 4 ≤ content ≤ end ≤ data.len`; so `next_entry_offset` is
  strictly past `off` and inside the section (entry iteration makes progress), and
  `find_fde_linear` never returns `NoProgress`.
* `cie_at` returns a CIE only if the entry at `off` is a CIE; `fde_at` returns an FDE only if
  the entry at `off` is an FDE whose CIE pointer leads to an entry that is a CIE. Since
  `entry_header` is a function, the CIE pointer of a returned FDE is never the FDE itself nor
  any other FDE (`fde_at_cie_ne_self`, `fde_at_cie_not_fde` in `Total.lean`): the CIE-pointer
  chase follows exactly one pointer and cannot loop.
* `find_fde_linear` returns `some o` only if `fde_at o` gives an FDE covering `pc`.
-/
import Proofs.LdbCfi.Pointer

set_option linter.unreachableTactic false
set_option linter.unusedTactic false

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_cfi

@[step]
theorem SectionKind.Insts.CoreCmpPartialEqSectionKind.eq.spec (a b : SectionKind) :
    SectionKind.Insts.CoreCmpPartialEqSectionKind.eq a b ⦃ (r : Bool) => r = true ↔ a = b ⦄ := by
  unfold SectionKind.Insts.CoreCmpPartialEqSectionKind.eq
  cases a <;> cases b <;> simp [SectionKind.read_discriminant]

@[step]
theorem FrameSection.pointer_context.spec (self : FrameSection) (address_size : Std.U8)
    (func : Option Std.U64) :
    FrameSection.pointer_context self address_size func ⦃ (c : pointer.PointerContext) =>
      c.address_size = address_size ⦄ := by
  unfold FrameSection.pointer_context; step*

@[step]
theorem encoding_at.spec (buf : Slice Std.U8) (off : Std.Usize) :
    encoding_at buf off ⦃ (_ : core.result.Result Std.U8 Error) => True ⦄ := by
  unfold encoding_at; step*

/-! ## Length and id fields -/

@[step]
theorem entry_length.spec (d : Slice Std.U8) (off : Std.Usize) (len32 : Std.U32) :
    entry_length d off len32 ⦃ (r : core.result.Result (Std.Usize × Std.U8 × Std.U64) Error) =>
      match r with
      | .Ok (ls, _, _) => 4 ≤ ls.val
      | .Err _ => True ⦄ := by
  unfold entry_length
  step_auto

@[step]
theorem FrameSection.entry_id.spec (self : FrameSection) (entry : Slice Std.U8)
    (id_offset : Std.Usize) (offset_size : Std.U8) :
    FrameSection.entry_id self entry id_offset offset_size ⦃ pointer.Past entry id_offset ⦄ := by
  unfold FrameSection.entry_id
  step_auto
  all_goals (try simp only [pointer.Past] at *)
  all_goals (try resolve_branches)
  all_goals finish_auto

/-- What `entry_header` guarantees about the header it returns. -/
def HeaderPost (self : FrameSection) (off : Std.Usize) :
    core.result.Result EntryHeader Error → Prop
  | .Ok h => h.offset = off ∧ off.val + 4 ≤ h.content.val ∧ h.content.val ≤ h.end.val ∧
      h.end.val ≤ self.data.length
  | .Err _ => True

theorem FrameSection.entry_header.spec0 (self : FrameSection) (off : Std.Usize) :
    FrameSection.entry_header self off ⦃ HeaderPost self off ⦄ := by
  unfold FrameSection.entry_header
  step_auto
  all_goals (try simp only [HeaderPost, pointer.Past] at *)
  all_goals (try resolve_branches)
  all_goals finish_auto

/-- `h` is the header `entry_header` returns for the entry at `off`. A `def`, so that `simp`
leaves it alone; `entry_header` is a function, hence `HeaderAt.unique`. -/
def HeaderAt (self : FrameSection) (off : Std.Usize) (h : EntryHeader) : Prop :=
  FrameSection.entry_header self off = ok (.Ok h)

theorem HeaderAt.unique {self : FrameSection} {off : Std.Usize} {h h' : EntryHeader}
    (a : HeaderAt self off h) (b : HeaderAt self off h') : h = h' := by
  unfold HeaderAt at a b; rw [a] at b; simpa using b

/-- **`entry_header`**: on success `off + 4 ≤ content ≤ end ≤ data.len`, and the header is
the function's value (`HeaderAt`). -/
@[step]
theorem FrameSection.entry_header.spec (self : FrameSection) (off : Std.Usize) :
    FrameSection.entry_header self off ⦃ (r : core.result.Result EntryHeader Error) =>
      match r with
      | .Ok h => HeaderAt self off h ∧ h.offset = off ∧ off.val + 4 ≤ h.content.val ∧
          h.content.val ≤ h.end.val ∧ h.end.val ≤ self.data.length
      | .Err _ => True ⦄ := by
  apply WP.spec_mono (spec_self_eq (FrameSection.entry_header.spec0 self off))
  rintro (h | e) ⟨he, hp⟩
  · exact ⟨he, hp⟩
  · trivial

/-- **`next_entry_offset`**: strictly past `off` and inside the section. -/
@[step]
theorem FrameSection.next_entry_offset.spec (self : FrameSection) (off : Std.Usize) :
    FrameSection.next_entry_offset self off ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok n => off.val < n.val ∧ n.val ≤ self.data.length
      | .Err _ => True ⦄ := by
  unfold FrameSection.next_entry_offset
  step_auto
  all_goals (try resolve_branches)
  all_goals finish_auto

/-! ## CIEs -/

@[step]
theorem cie_address_size.spec (buf : Slice Std.U8) (p : Std.Usize) (version default : Std.U8) :
    cie_address_size buf p version default
    ⦃ (_ : core.result.Result (Std.U8 × Std.U8 × Std.Usize) Error) => True ⦄ := by
  unfold cie_address_size
  step_auto

@[step]
theorem return_address_register.spec (buf : Slice Std.U8) (p : Std.Usize) (version : Std.U8) :
    return_address_register buf p version
    ⦃ (_ : core.result.Result (Std.U64 × Std.Usize) Error) => True ⦄ := by
  unfold return_address_register
  step_auto

theorem augmentation_loop.body.spec (buf : Slice Std.U8) (s_end : Std.Usize)
    (ctx : pointer.PointerContext) (a : Augmentation) (i p : Std.Usize) :
    augmentation_loop.body buf s_end ctx a i p
    ⦃ LoopPost (fun _ => True) (fun _ => True) (fun st => s_end.val - st.2.1.val) (a, i, p) ⦄ := by
  unfold augmentation_loop.body LoopPost
  step_auto
  all_goals finish_auto

@[step]
theorem augmentation_loop.spec (buf : Slice Std.U8) (s_end : Std.Usize)
    (ctx : pointer.PointerContext) (a : Augmentation) (i p : Std.Usize) :
    augmentation_loop buf s_end ctx a i p
    ⦃ (_ : core.result.Result Augmentation Error) => True ⦄ := by
  unfold augmentation_loop
  apply loop_spec (fun st => s_end.val - st.2.1.val) (fun _ => True)
  · rintro ⟨a, i, p⟩ _
    exact augmentation_loop.body.spec buf s_end ctx a i p
  · trivial

@[step]
theorem cie_augmentation.spec (buf : Slice Std.U8) (aug aug_len p : Std.Usize)
    (ctx : pointer.PointerContext) :
    cie_augmentation buf aug aug_len p ctx
    ⦃ (_ : core.result.Result (Augmentation × Std.Usize × Std.Usize × Std.Usize) Error) =>
      True ⦄ := by
  unfold cie_augmentation
  step_auto

set_option maxHeartbeats 4000000 in
/-- **`cie_at`**: a CIE is returned only for an entry whose header says it is a CIE. -/
@[step]
theorem FrameSection.cie_at.spec (self : FrameSection) (off : Std.Usize) :
    FrameSection.cie_at self off ⦃ (r : core.result.Result Cie Error) =>
      match r with
      | .Ok c => c.offset = off ∧ c.end.val ≤ self.data.length ∧
          ∃ h, HeaderAt self off h ∧ h.kind = .Cie
      | .Err _ => True ⦄ := by
  unfold FrameSection.cie_at
  step_auto
  all_goals (try resolve_branches)
  all_goals finish_auto

@[step]
theorem FrameSection.augmentation_string.spec (self : FrameSection) (cie : Cie) :
    FrameSection.augmentation_string self cie ⦃ (r : core.result.Result (Slice Std.U8) Error) =>
      match r with
      | .Ok s => s.val <:+: self.data.val
      | .Err _ => True ⦄ := by
  unfold FrameSection.augmentation_string
  step_auto
  all_goals (try resolve_branches)
  all_goals finish_auto

@[step] theorem FrameSection.eh_frame.spec (data : Slice Std.U8) (bases : Bases) :
    FrameSection.eh_frame data bases ⦃ (s : FrameSection) => s.data = data ⦄ := by
  unfold FrameSection.eh_frame; step*
@[step] theorem FrameSection.debug_frame.spec (data : Slice Std.U8) (bases : Bases) :
    FrameSection.debug_frame data bases ⦃ (s : FrameSection) => s.data = data ⦄ := by
  unfold FrameSection.debug_frame; step*
@[step] theorem FrameSection.impl.data.spec (self : FrameSection) :
    FrameSection.impl.data self ⦃ (s : Slice Std.U8) => s = self.data ⦄ := by
  unfold FrameSection.impl.data; step*
@[step] theorem FrameSection.impl.kind.spec (self : FrameSection) :
    FrameSection.impl.kind self ⦃ (k : SectionKind) => k = self.kind ⦄ := by
  unfold FrameSection.impl.kind; step*
@[step] theorem FrameSection.impl.bases.spec (self : FrameSection) :
    FrameSection.impl.bases self ⦃ (b : Bases) => b = self.bases ⦄ := by
  unfold FrameSection.impl.bases; step*

/-- **`offset_of`**: an offset inside the section. -/
@[step]
theorem FrameSection.offset_of.spec (self : FrameSection) (addr : Std.U64) :
    FrameSection.offset_of self addr ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok o => o.val < self.data.length
      | .Err _ => True ⦄ := by
  unfold FrameSection.offset_of
  step_auto
  all_goals finish_auto

/-! ## FDEs -/

@[step]
theorem fde_augmentation.spec (buf : Slice Std.U8) (p : Std.Usize) (cie : Cie)
    (ctx : pointer.PointerContext) :
    fde_augmentation buf p cie ctx
    ⦃ (_ : core.result.Result (pointer.Pointer × Std.Usize × Std.Usize × Std.Usize) Error) =>
      True ⦄ := by
  unfold fde_augmentation
  step_auto

/-- `pc` is in `[initial_location, end_address)`, the end saturated at `u64::MAX`. -/
def Fde.Covers (f : Fde) (pc : Std.U64) : Prop :=
  f.initial_location.val ≤ pc.val ∧
    pc.val < min (f.initial_location.val + f.address_range.val) U64.max

@[step]
theorem Fde.end_address.spec (f : Fde) :
    Fde.end_address f ⦃ (e : Std.U64) =>
      e.val = min (f.initial_location.val + f.address_range.val) U64.max ⦄ := by
  unfold Fde.end_address
  step*
  cases o with
  | none =>
    simp only [core.option.Option.unwrap_or]
    rw [Nat.min_eq_right (Nat.le_of_lt o_post)]
    simp [core.num.U64.MAX, U64.rMax, U64.max, U64.numBits]
  | some z =>
    simp only [core.option.Option.unwrap_or]
    rw [o_post.2.1, Nat.min_eq_left o_post.1]

@[step]
theorem Fde.contains.spec (f : Fde) (pc : Std.U64) :
    Fde.contains f pc ⦃ (b : Bool) => b = true ↔ Fde.Covers f pc ⦄ := by
  unfold Fde.contains Fde.Covers
  step*

/-- What `fde_at` guarantees: the entry at `off` is an FDE whose CIE pointer leads to an
entry that is a CIE (and that CIE is the one returned). -/
def FdePost (self : FrameSection) (off : Std.Usize) :
    core.result.Result (Fde × Cie) Error → Prop
  | .Ok (f, c) => f.offset = off ∧ f.end.val ≤ self.data.length ∧
      c.offset = f.cie_offset ∧ c.end.val ≤ self.data.length ∧
      (∃ h, HeaderAt self off h ∧ h.kind = .Fde f.cie_offset) ∧
      (∃ h, HeaderAt self f.cie_offset h ∧ h.kind = .Cie)
  | .Err _ => True

set_option maxHeartbeats 4000000 in
theorem FrameSection.fde_at.spec0 (self : FrameSection) (off : Std.Usize) :
    FrameSection.fde_at self off ⦃ FdePost self off ⦄ := by
  unfold FrameSection.fde_at FdePost
  step_auto
  all_goals (try resolve_branches)
  all_goals (try finish_auto)
  all_goals
    obtain ⟨hA, hB, hC, hD, hE⟩ := r_post
    simp only [‹r1 = _›] at r1_post
    obtain ⟨h1, h2, h3⟩ := r1_post
    exact ⟨hE, h1, h2, ⟨val, hA, ‹val.kind = _›⟩, h3⟩

/-- `f, c` is what `fde_at` returns for the entry at `off`. -/
def FdeAt (self : FrameSection) (off : Std.Usize) (f : Fde) (c : Cie) : Prop :=
  FrameSection.fde_at self off = ok (.Ok (f, c))

/-- **`fde_at`**: see `FdePost`; the result is the function's value (`FdeAt`). -/
@[step]
theorem FrameSection.fde_at.spec (self : FrameSection) (off : Std.Usize) :
    FrameSection.fde_at self off ⦃ (r : core.result.Result (Fde × Cie) Error) =>
      match r with
      | .Ok (f, c) => FdeAt self off f c ∧ FdePost self off (.Ok (f, c))
      | .Err _ => True ⦄ := by
  apply WP.spec_mono (spec_self_eq (FrameSection.fde_at.spec0 self off))
  rintro (⟨f, c⟩ | e) ⟨he, hp⟩
  · exact ⟨he, hp⟩
  · trivial

/-! ## The linear search -/

/-- Postcondition of `find_fde_linear`: `some o` only for an FDE at `o` covering `pc`. -/
def LinearPost (self : FrameSection) (pc : Std.U64) :
    core.result.Result (Option Std.Usize) Error → Prop
  | .Ok (some o) => ∃ f c, FdeAt self o f c ∧ Fde.Covers f pc
  | _ => True

theorem FrameSection.find_fde_linear_loop.body.spec (s : Slice Std.U8) (sk : SectionKind)
    (b : Bases) (pc : Std.U64) (off : Std.Usize) :
    FrameSection.find_fde_linear_loop.body s sk b pc off
    ⦃ LoopPost (LinearPost { data := s, kind := sk, bases := b } pc) (fun _ => True)
      (fun o => s.length - o.val) off ⦄ := by
  unfold FrameSection.find_fde_linear_loop.body LoopPost LinearPost
  step_auto
  all_goals (try resolve_branches)
  all_goals finish_auto

/-- **`find_fde_linear`**: terminates (every entry is at least 4 bytes, `entry_header`), and
returns `some o` only if `fde_at o` is an FDE covering `pc`. -/
@[step]
theorem FrameSection.find_fde_linear.spec (self : FrameSection) (pc : Std.U64) :
    FrameSection.find_fde_linear self pc ⦃ LinearPost self pc ⦄ := by
  unfold FrameSection.find_fde_linear FrameSection.find_fde_linear_loop
  apply loop_spec (fun o => self.data.length - o.val) (fun _ => True)
  · intro o _
    exact FrameSection.find_fde_linear_loop.body.spec self.data self.kind self.bases pc o
  · trivial

end ldb_core.ldb_cfi
