/-
L1 for `ldb-cfi`, stated plainly, and the main properties. Each `…_total` theorem says the
function returns `ok` on every input (no panic, overflow, out-of-bounds index or divergence);
they are corollaries of the `@[step]` specifications in `Proofs/LdbCfi/*.lean`, which carry
the postconditions. `Usize` is not fixed to 64 bits in the Aeneas model, so all of this holds
on 32-bit hosts too. `AxiomCheck/LdbCfi.lean` checks every theorem here.

Main results:
1. `step_progress`, `step_depth`, `run_depth`: `Program::step` moves the offset strictly
   forward and stays inside the program, so `run` terminates for that reason; the
   remember-stack depth stays in `[0, 8]` (`remember_depth`: clean `StackOverflow` at 8;
   `restore_state_depth`: `StackUnderflow` at 0, never an underflowing index).
2. `next_entry_offset_progress`: entry iteration moves strictly forward inside the section.
   `fde_at_cie`/`fde_at_cie_ne_self`/`fde_at_rejects_non_cie`: the CIE pointer of a returned FDE
   leads to an entry that is a CIE, never the FDE itself nor another FDE; `fde_at` follows one
   pointer and `cie_at` none, so the chase cannot loop.
3. `find_fde_sound`, `find_fde_linear_sound`: `some off` only for an FDE at `off` that
   `contains pc`, whatever the `.eh_frame_hdr` table holds; `count_at_most_le`: the binary
   search's result is at most the table size.
4. `unwind_row_in_section`, `unwind_row_rule_in_section`, `unwind_row_cfa_in_section`: after a
   successful `unwind_row`, every `Expression(off, len)`/`ValExpression(off, len)` rule and an
   expression CFA rule satisfy `off + len ≤ section length` (also in the initial row and the
   remembered rows), for any context passed in.
-/
import Proofs.LdbCfi.Derived

open Aeneas Aeneas.Std Result

namespace ldb_core.ldb_cfi

open pointer hdr program

/-! ## 1. The interpreter -/

/-- **Progress of `step`.** For every program, context and offset, `step` returns `ok`; on
`Next n` or `Advance n _`, `off < n ≤ data.len`; and it keeps the invariant `CtxOk n` for every
`n ≥ data.len`. -/
theorem step_progress (self : Program) (ctx : UnwindContext) (off : Std.Usize) :
    ∃ r ctx', Program.step self ctx off = ok (r, ctx') ∧
      (∀ n, r = .Ok (.Next n) → off.val < n.val ∧ n.val ≤ self.data.length) ∧
      (∀ n loc, r = .Ok (.Advance n loc) → off.val < n.val ∧ n.val ≤ self.data.length) ∧
      (∀ n, self.data.length ≤ n → CtxOk n ctx → CtxOk n ctx') := by
  obtain ⟨⟨r, c⟩, h, hp⟩ := exists_ok_of_spec (Program.step.spec self ctx off)
  refine ⟨r, c, h, ?_, ?_, hp.2⟩
  · rintro n rfl; exact hp.1
  · rintro n loc rfl; exact hp.1

/-- Any context with depth at most 8 satisfies `CtxOk` for a large enough bound: every
range `(o, l)` of `usize`s has `o + l ≤ 2 * usize::MAX`. -/
theorem CtxOk_of_depth (ctx : UnwindContext) (h : ctx.depth.val ≤ 8) :
    CtxOk (2 * Usize.max) ctx := by
  have hr : ∀ r : RegRule, RegOk (2 * Usize.max) r := by
    intro r; cases r <;> simp [RegOk] <;> scalar_tac
  have hc : ∀ r : CfaRule, CfaOk (2 * Usize.max) r := by
    intro r; cases r <;> simp [CfaOk] <;> scalar_tac
  have hs : ∀ rs : RuleSet, RulesOk (2 * Usize.max) rs := fun rs => ⟨hc _, fun r _ => hr r⟩
  exact ⟨h, hs _, hs _, fun rs _ => hs rs⟩

theorem data_length_le (s : Slice Std.U8) : s.length ≤ 2 * Usize.max := by
  have : s.length ≤ Usize.max := by scalar_tac
  omega

/-- **The remember-stack depth stays in `[0, 8]`** across `step`. -/
theorem step_depth (self : Program) (ctx : UnwindContext) (off : Std.Usize)
    (h : ctx.depth.val ≤ 8) :
    ∃ r ctx', Program.step self ctx off = ok (r, ctx') ∧ ctx'.depth.val ≤ 8 := by
  obtain ⟨r, c, he, -, -, hk⟩ := step_progress self ctx off
  exact ⟨r, c, he, (hk _ (data_length_le _) (CtxOk_of_depth ctx h)).1⟩

/-- **`run` terminates** on every program and context, and keeps the depth in `[0, 8]` and
the invariant `CtxOk n` for every `n ≥ data.len`. -/
theorem run_depth (self : Program) (ctx : UnwindContext) (pc : Std.U64) :
    ∃ r ctx', Program.run self ctx pc = ok (r, ctx') ∧
      (ctx.depth.val ≤ 8 → ctx'.depth.val ≤ 8) ∧
      (∀ n, self.data.length ≤ n → CtxOk n ctx → CtxOk n ctx') := by
  obtain ⟨⟨r, c⟩, he, hp⟩ := exists_ok_of_spec (Program.run.spec self ctx pc)
  exact ⟨r, c, he, fun h => (hp _ (data_length_le _) (CtxOk_of_depth ctx h)).1, hp⟩

/-- **`DW_CFA_remember_state`**: below depth 8 it pushes (depth + 1); at depth 8 or more it
fails cleanly with `StackOverflow` and leaves the context unchanged. -/
theorem remember_depth (ctx : UnwindContext) :
    ∃ r ctx', remember ctx = ok (r, ctx') ∧
      (ctx.depth.val < 8 → r = .Ok () ∧ ctx'.depth.val = ctx.depth.val + 1) ∧
      (8 ≤ ctx.depth.val → r = .Err .StackOverflow ∧ ctx' = ctx) := by
  obtain ⟨⟨r, c⟩, he, hp, -⟩ := exists_ok_of_spec (remember.spec ctx)
  refine ⟨r, c, he, fun hd => ?_, fun hd => ?_⟩
  · cases r with
    | Ok u => exact ⟨rfl, hp.2⟩
    | Err e => exact absurd hp.2.1 (by omega)
  · cases r with
    | Ok u => exact absurd hp.1 (by omega)
    | Err e => exact ⟨by rw [hp.1], hp.2.2⟩

/-- **`DW_CFA_restore_state`**: a pop lowers the depth by one; at depth 0 it fails with
`StackUnderflow` and leaves the context unchanged (no index below 0, none at or above 8). -/
theorem restore_state_depth (ctx : UnwindContext) :
    ∃ r ctx', restore_state ctx = ok (r, ctx') ∧
      (r = .Ok () → ctx'.depth.val + 1 = ctx.depth.val) ∧
      (ctx.depth.val = 0 → r = .Err .StackUnderflow ∧ ctx' = ctx) := by
  obtain ⟨⟨r, c⟩, he, hp, -⟩ := exists_ok_of_spec (restore_state.spec ctx)
  refine ⟨r, c, he, fun hr => ?_, fun hd => ?_⟩
  · subst hr; exact hp
  · cases r with
    | Ok u => exact absurd hp (by omega)
    | Err e => exact ⟨by rw [hp.1], hp.2⟩

/-! ## 2. Entries -/

/-- **Entry iteration makes progress**: the next entry starts strictly after `off` and
inside the section. -/
theorem next_entry_offset_progress (self : FrameSection) (off : Std.Usize) :
    ∃ r, FrameSection.next_entry_offset self off = ok r ∧
      ∀ n, r = .Ok n → off.val < n.val ∧ n.val ≤ self.data.length := by
  obtain ⟨r, he, hp⟩ := exists_ok_of_spec (FrameSection.next_entry_offset.spec self off)
  exact ⟨r, he, by rintro n rfl; exact hp⟩

theorem fde_at_post {self : FrameSection} {off : Std.Usize} {f : Fde} {c : Cie}
    (h : FdeAt self off f c) : FdePost self off (.Ok (f, c)) := by
  obtain ⟨r, he, hp⟩ := exists_ok_of_spec (FrameSection.fde_at.spec self off)
  unfold FdeAt at h
  rw [h] at he
  simp only [ok.injEq] at he
  subst he
  exact hp.2

/-- **An FDE's CIE pointer leads to a CIE**: the entry at `f.cie_offset` is a CIE, and it is
the CIE returned. -/
theorem fde_at_cie {self : FrameSection} {off : Std.Usize} {f : Fde} {c : Cie}
    (h : FdeAt self off f c) :
    c.offset = f.cie_offset ∧ ∃ hc, HeaderAt self f.cie_offset hc ∧ hc.kind = .Cie :=
  let hp := fde_at_post h
  ⟨hp.2.2.1, hp.2.2.2.2.2⟩

/-- **An FDE never points at itself.** -/
theorem fde_at_cie_ne_self {self : FrameSection} {off : Std.Usize} {f : Fde} {c : Cie}
    (h : FdeAt self off f c) : f.cie_offset ≠ off := by
  obtain ⟨-, -, -, -, ⟨h1, hh1, hk1⟩, ⟨h2, hh2, hk2⟩⟩ := fde_at_post h
  intro heq
  rw [heq] at hh2
  rw [HeaderAt.unique hh1 hh2] at hk1
  rw [hk1] at hk2
  cases hk2

/-- **The chase cannot go through another FDE**: if the entry at `off` is an FDE whose CIE
pointer `p` leads to an entry that is not a CIE (another FDE, a terminator), `fde_at off`
returns no FDE. -/
theorem fde_at_rejects_non_cie {self : FrameSection} {off p : Std.Usize} {h h' : EntryHeader}
    (hh : HeaderAt self off h) (hk : h.kind = .Fde p) (hh' : HeaderAt self p h')
    (hk' : h'.kind ≠ .Cie) (f : Fde) (c : Cie) : ¬ FdeAt self off f c := by
  intro hf
  obtain ⟨-, -, -, -, ⟨h1, hh1, hk1⟩, ⟨h2, hh2, hk2⟩⟩ := fde_at_post hf
  rw [HeaderAt.unique hh1 hh, hk] at hk1
  cases hk1
  exact hk' (by rw [HeaderAt.unique hh' hh2]; exact hk2)

/-- `cie_at` returns a CIE only for an entry that is one. -/
theorem cie_at_is_cie (self : FrameSection) (off : Std.Usize) :
    ∃ r, FrameSection.cie_at self off = ok r ∧
      ∀ c, r = .Ok c → c.offset = off ∧ ∃ h, HeaderAt self off h ∧ h.kind = .Cie := by
  obtain ⟨r, he, hp⟩ := exists_ok_of_spec (FrameSection.cie_at.spec self off)
  exact ⟨r, he, by rintro c rfl; exact ⟨hp.1, hp.2.2⟩⟩

/-! ## 3. Finding the FDE for a PC -/

theorem contains_of_covers {f : Fde} {pc : Std.U64} (h : Fde.Covers f pc) :
    Fde.contains f pc = ok true := by
  obtain ⟨b, he, hp⟩ := exists_ok_of_spec (Fde.contains.spec f pc)
  rw [he, hp.mpr h]

/-- **`find_fde` is sound**: for every header (unsorted, hostile, anything) and section, an
answer `some off` is an FDE at `off` (with its CIE) whose range contains `pc`. -/
theorem find_fde_sound (hdr : EhFrameHdr) (eh_frame : FrameSection) (pc : Std.U64) :
    ∃ r, find_fde hdr eh_frame pc = ok r ∧
      ∀ off, r = .Ok (some off) → ∃ f c, FrameSection.fde_at eh_frame off = ok (.Ok (f, c)) ∧
        Fde.contains f pc = ok true := by
  obtain ⟨r, he, hp⟩ := exists_ok_of_spec (find_fde.spec hdr eh_frame pc)
  refine ⟨r, he, ?_⟩
  rintro off rfl
  obtain ⟨f, c, hf, hc⟩ := hp
  exact ⟨f, c, hf, contains_of_covers hc⟩

/-- **`find_fde_linear` is sound** (the same for the linear scan). -/
theorem find_fde_linear_sound (self : FrameSection) (pc : Std.U64) :
    ∃ r, FrameSection.find_fde_linear self pc = ok r ∧
      ∀ off, r = .Ok (some off) → ∃ f c, FrameSection.fde_at self off = ok (.Ok (f, c)) ∧
        Fde.contains f pc = ok true := by
  obtain ⟨r, he, hp⟩ := exists_ok_of_spec (FrameSection.find_fde_linear.spec self pc)
  refine ⟨r, he, ?_⟩
  rintro off rfl
  obtain ⟨f, c, hf, hc⟩ := hp
  exact ⟨f, c, hf, contains_of_covers hc⟩

/-- **The binary search terminates and stays in range**: its result is at most `fde_count`
(and every `entry(mid)` it makes has `mid < fde_count`, by its loop invariant). -/
theorem count_at_most_le (self : EhFrameHdr) (pc : Std.U64) :
    ∃ r, EhFrameHdr.count_at_most self pc = ok r ∧
      ∀ k, r = .Ok k → k.val ≤ self.header.fde_count.val := by
  obtain ⟨r, he, hp⟩ := exists_ok_of_spec (EhFrameHdr.count_at_most.spec self pc)
  exact ⟨r, he, by rintro k rfl; exact hp⟩

/-! ## 4. Expression ranges -/

/-- **Expression ranges lie inside the section** after `unwind_row`, whatever context was
passed in. -/
theorem unwind_row_in_section (self : FrameSection) (cie : Cie) (fde : Fde) (pc : Std.U64)
    (ctx : UnwindContext) :
    ∃ r ctx', FrameSection.unwind_row self cie fde pc ctx = ok (r, ctx') ∧
      (r = .Ok () → CtxOk self.data.length ctx') := by
  obtain ⟨⟨r, c⟩, he, hp⟩ := exists_ok_of_spec (FrameSection.unwind_row.spec self cie fde pc ctx)
  exact ⟨r, c, he, by rintro rfl; exact hp⟩

/-- The rule `rule(reg)` returns for a context satisfying `CtxOk n` is in range. -/
theorem rule_in_range {n : Nat} {ctx : UnwindContext} (h : CtxOk n ctx) (reg : Std.U64) :
    ∃ r, UnwindContext.rule ctx reg = ok r ∧ RegOk n r := by
  obtain ⟨r, he, hp⟩ := exists_ok_of_spec (UnwindContext.rule.spec ctx reg)
  refine ⟨r, he, ?_⟩
  rcases hp with hp | hp
  · exact h.2.1.2 r hp
  · rw [hp]; trivial

/-- **Register rules after `unwind_row`**: an `Expression(o, len)` or `ValExpression(o, len)`
rule returned by `rule` has `o + len ≤` the section length. -/
theorem unwind_row_rule_in_section {self : FrameSection} {cie : Cie} {fde : Fde} {pc : Std.U64}
    {ctx ctx' : UnwindContext} (h : FrameSection.unwind_row self cie fde pc ctx = ok (.Ok (), ctx'))
    (reg : Std.U64) :
    ∃ r, UnwindContext.rule ctx' reg = ok r ∧ RegOk self.data.length r := by
  obtain ⟨r, c, he, hp⟩ := unwind_row_in_section self cie fde pc ctx
  rw [h] at he
  simp only [ok.injEq, Prod.mk.injEq] at he
  obtain ⟨rfl, rfl⟩ := he
  exact rule_in_range (hp rfl) reg

/-- **The CFA rule after `unwind_row`**: an `Expression(o, len)` CFA rule has
`o + len ≤` the section length. -/
theorem unwind_row_cfa_in_section {self : FrameSection} {cie : Cie} {fde : Fde} {pc : Std.U64}
    {ctx ctx' : UnwindContext} (h : FrameSection.unwind_row self cie fde pc ctx = ok (.Ok (), ctx')) :
    CfaOk self.data.length ctx'.current.cfa := by
  obtain ⟨r, c, he, hp⟩ := unwind_row_in_section self cie fde pc ctx
  rw [h] at he
  simp only [ok.injEq, Prod.mk.injEq] at he
  obtain ⟨rfl, rfl⟩ := he
  exact (hp rfl).2.1.1

/-! ## L1: every function is total -/

theorem format_size_total (format address_size : Std.U8) : Total (_root_.ldb_core.ldb_cfi.pointer.format_size format address_size) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.pointer.format_size.spec format address_size)
theorem encoding_valid_total (enc : Std.U8) : Total (_root_.ldb_core.ldb_cfi.pointer.encoding_valid enc) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.pointer.encoding_valid.spec enc)
theorem read_address_total (buf : Slice Std.U8) (off : Std.Usize) (address_size : Std.U8) : Total (_root_.ldb_core.ldb_cfi.pointer.read_address buf off address_size) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.pointer.read_address.spec buf off address_size)
theorem read_value_total (buf : Slice Std.U8) (off : Std.Usize) (format address_size : Std.U8) : Total (_root_.ldb_core.ldb_cfi.pointer.read_value buf off format address_size) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.pointer.read_value.spec buf off format address_size)
theorem align_padding_total (addr : Std.U64) (size : Std.U8) : Total (_root_.ldb_core.ldb_cfi.pointer.align_padding addr size) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.pointer.align_padding.spec addr size)
theorem value_start_total (off : Std.Usize) (app : Std.U8) (ctx : PointerContext) : Total (_root_.ldb_core.ldb_cfi.pointer.value_start off app ctx) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.pointer.value_start.spec off app ctx)
theorem application_base_total (app : Std.U8) (p : Std.Usize) (ctx : PointerContext) : Total (_root_.ldb_core.ldb_cfi.pointer.application_base app p ctx) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.pointer.application_base.spec app p ctx)
theorem read_encoded_total (buf : Slice Std.U8) (off : Std.Usize) (enc : Std.U8) (ctx : PointerContext) : Total (_root_.ldb_core.ldb_cfi.pointer.read_encoded buf off enc ctx) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.pointer.read_encoded.spec buf off enc ctx)
theorem read_encoded_value_total (buf : Slice Std.U8) (off : Std.Usize) (enc : Std.U8) (ctx : PointerContext) : Total (_root_.ldb_core.ldb_cfi.pointer.read_encoded_value buf off enc ctx) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.pointer.read_encoded_value.spec buf off enc ctx)
theorem SectionKind_CoreCmpPartialEqSectionKind_eq_total (a b : SectionKind) : Total (_root_.ldb_core.ldb_cfi.SectionKind.Insts.CoreCmpPartialEqSectionKind.eq a b) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.SectionKind.Insts.CoreCmpPartialEqSectionKind.eq.spec a b)
theorem FrameSection_pointer_context_total (self : FrameSection) (address_size : Std.U8) (func : Option Std.U64) : Total (_root_.ldb_core.ldb_cfi.FrameSection.pointer_context self address_size func) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.FrameSection.pointer_context.spec self address_size func)
theorem encoding_at_total (buf : Slice Std.U8) (off : Std.Usize) : Total (_root_.ldb_core.ldb_cfi.encoding_at buf off) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.encoding_at.spec buf off)
theorem entry_length_total (d : Slice Std.U8) (off : Std.Usize) (len32 : Std.U32) : Total (_root_.ldb_core.ldb_cfi.entry_length d off len32) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.entry_length.spec d off len32)
theorem FrameSection_entry_id_total (self : FrameSection) (entry : Slice Std.U8) (id_offset : Std.Usize) (offset_size : Std.U8) : Total (_root_.ldb_core.ldb_cfi.FrameSection.entry_id self entry id_offset offset_size) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.FrameSection.entry_id.spec self entry id_offset offset_size)
theorem FrameSection_entry_header_total (self : FrameSection) (off : Std.Usize) : Total (_root_.ldb_core.ldb_cfi.FrameSection.entry_header self off) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.FrameSection.entry_header.spec self off)
theorem FrameSection_next_entry_offset_total (self : FrameSection) (off : Std.Usize) : Total (_root_.ldb_core.ldb_cfi.FrameSection.next_entry_offset self off) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.FrameSection.next_entry_offset.spec self off)
theorem cie_address_size_total (buf : Slice Std.U8) (p : Std.Usize) (version default : Std.U8) : Total (_root_.ldb_core.ldb_cfi.cie_address_size buf p version default) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.cie_address_size.spec buf p version default)
theorem return_address_register_total (buf : Slice Std.U8) (p : Std.Usize) (version : Std.U8) : Total (_root_.ldb_core.ldb_cfi.return_address_register buf p version) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.return_address_register.spec buf p version)
theorem augmentation_loop_total (buf : Slice Std.U8) (s_end : Std.Usize) (ctx : pointer.PointerContext) (a : Augmentation) (i p : Std.Usize) : Total (_root_.ldb_core.ldb_cfi.augmentation_loop buf s_end ctx a i p) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.augmentation_loop.spec buf s_end ctx a i p)
theorem cie_augmentation_total (buf : Slice Std.U8) (aug aug_len p : Std.Usize) (ctx : pointer.PointerContext) : Total (_root_.ldb_core.ldb_cfi.cie_augmentation buf aug aug_len p ctx) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.cie_augmentation.spec buf aug aug_len p ctx)
theorem FrameSection_cie_at_total (self : FrameSection) (off : Std.Usize) : Total (_root_.ldb_core.ldb_cfi.FrameSection.cie_at self off) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.FrameSection.cie_at.spec self off)
theorem FrameSection_augmentation_string_total (self : FrameSection) (cie : Cie) : Total (_root_.ldb_core.ldb_cfi.FrameSection.augmentation_string self cie) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.FrameSection.augmentation_string.spec self cie)
theorem FrameSection_eh_frame_total (data : Slice Std.U8) (bases : Bases) : Total (_root_.ldb_core.ldb_cfi.FrameSection.eh_frame data bases) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.FrameSection.eh_frame.spec data bases)
theorem FrameSection_debug_frame_total (data : Slice Std.U8) (bases : Bases) : Total (_root_.ldb_core.ldb_cfi.FrameSection.debug_frame data bases) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.FrameSection.debug_frame.spec data bases)
theorem FrameSection_data_total (self : FrameSection) : Total (_root_.ldb_core.ldb_cfi.FrameSection.impl.data self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.FrameSection.impl.data.spec self)
theorem FrameSection_kind_total (self : FrameSection) : Total (_root_.ldb_core.ldb_cfi.FrameSection.impl.kind self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.FrameSection.impl.kind.spec self)
theorem FrameSection_bases_total (self : FrameSection) : Total (_root_.ldb_core.ldb_cfi.FrameSection.impl.bases self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.FrameSection.impl.bases.spec self)
theorem FrameSection_offset_of_total (self : FrameSection) (addr : Std.U64) : Total (_root_.ldb_core.ldb_cfi.FrameSection.offset_of self addr) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.FrameSection.offset_of.spec self addr)
theorem fde_augmentation_total (buf : Slice Std.U8) (p : Std.Usize) (cie : Cie) (ctx : pointer.PointerContext) : Total (_root_.ldb_core.ldb_cfi.fde_augmentation buf p cie ctx) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.fde_augmentation.spec buf p cie ctx)
theorem Fde_end_address_total (f : Fde) : Total (_root_.ldb_core.ldb_cfi.Fde.end_address f) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.Fde.end_address.spec f)
theorem Fde_contains_total (f : Fde) (pc : Std.U64) : Total (_root_.ldb_core.ldb_cfi.Fde.contains f pc) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.Fde.contains.spec f pc)
theorem FrameSection_fde_at_total (self : FrameSection) (off : Std.Usize) : Total (_root_.ldb_core.ldb_cfi.FrameSection.fde_at self off) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.FrameSection.fde_at.spec self off)
theorem FrameSection_find_fde_linear_total (self : FrameSection) (pc : Std.U64) : Total (_root_.ldb_core.ldb_cfi.FrameSection.find_fde_linear self pc) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.FrameSection.find_fde_linear.spec self pc)
theorem table_encoding_fixed_total (enc : Std.U8) : Total (_root_.ldb_core.ldb_cfi.hdr.table_encoding_fixed enc) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.hdr.table_encoding_fixed.spec enc)
theorem read_count_total (data : Slice Std.U8) (p : Std.Usize) (enc : Std.U8) (ctx : pointer.PointerContext) : Total (_root_.ldb_core.ldb_cfi.hdr.read_count data p enc ctx) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.hdr.read_count.spec data p enc ctx)
theorem table_layout_total (data : Slice Std.U8) (table : Std.Usize) (count : Std.U64) (count_enc table_enc address_size : Std.U8) : Total (_root_.ldb_core.ldb_cfi.hdr.table_layout data table count count_enc table_enc address_size) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.hdr.table_layout.spec data table count count_enc table_enc address_size)
theorem EhFrameHdr_parse_total (data : Slice Std.U8) (address : Std.U64) (address_size : Std.U8) : Total (_root_.ldb_core.ldb_cfi.hdr.EhFrameHdr.parse data address address_size) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.hdr.EhFrameHdr.parse.spec data address address_size)
theorem EhFrameHdr_header_total (self : EhFrameHdr) : Total (_root_.ldb_core.ldb_cfi.hdr.EhFrameHdr.impl.header self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.hdr.EhFrameHdr.impl.header.spec self)
theorem EhFrameHdr_entry_total (self : EhFrameHdr) (i : Std.U64) : Total (_root_.ldb_core.ldb_cfi.hdr.EhFrameHdr.entry self i) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.hdr.EhFrameHdr.entry.spec self i)
theorem EhFrameHdr_count_at_most_total (self : EhFrameHdr) (pc : Std.U64) : Total (_root_.ldb_core.ldb_cfi.hdr.EhFrameHdr.count_at_most self pc) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.hdr.EhFrameHdr.count_at_most.spec self pc)
theorem EhFrameHdr_lookup_total (self : EhFrameHdr) (pc : Std.U64) : Total (_root_.ldb_core.ldb_cfi.hdr.EhFrameHdr.lookup self pc) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.hdr.EhFrameHdr.lookup.spec self pc)
theorem find_fde_total (hdr : EhFrameHdr) (eh_frame : FrameSection) (pc : Std.U64) : Total (_root_.ldb_core.ldb_cfi.hdr.find_fde hdr eh_frame pc) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.hdr.find_fde.spec hdr eh_frame pc)
theorem reg_index_total (reg : Std.U64) : Total (_root_.ldb_core.ldb_cfi.program.reg_index reg) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.reg_index.spec reg)
theorem set_rule_total (ctx : UnwindContext) (reg : Std.U64) (rule : RegRule) : Total (_root_.ldb_core.ldb_cfi.program.set_rule ctx reg rule) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.set_rule.spec ctx reg rule)
theorem factor_u_total (v : Std.U64) (daf : Std.I64) : Total (_root_.ldb_core.ldb_cfi.program.factor_u v daf) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.factor_u.spec v daf)
theorem factor_s_total (v daf : Std.I64) : Total (_root_.ldb_core.ldb_cfi.program.factor_s v daf) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.factor_s.spec v daf)
theorem remember_total (ctx : UnwindContext) : Total (_root_.ldb_core.ldb_cfi.program.remember ctx) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.remember.spec ctx)
theorem restore_state_total (ctx : UnwindContext) : Total (_root_.ldb_core.ldb_cfi.program.restore_state ctx) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.restore_state.spec ctx)
theorem def_cfa_register_total (ctx : UnwindContext) (reg : Std.U64) : Total (_root_.ldb_core.ldb_cfi.program.def_cfa_register ctx reg) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.def_cfa_register.spec ctx reg)
theorem def_cfa_offset_total (ctx : UnwindContext) (offset : Std.I64) : Total (_root_.ldb_core.ldb_cfi.program.def_cfa_offset ctx offset) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.def_cfa_offset.spec ctx offset)
theorem Program_start_total (self : Program) : Total (_root_.ldb_core.ldb_cfi.program.Program.impl.start self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.Program.impl.start.spec self)
theorem Program_end_total (self : Program) : Total (_root_.ldb_core.ldb_cfi.program.Program.end self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.Program.end.spec self)
theorem Program_advance_total (self : Program) (ctx : UnwindContext) (next : Std.Usize) (delta : Std.U64) : Total (_root_.ldb_core.ldb_cfi.program.Program.advance self ctx next delta) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.Program.advance.spec self ctx next delta)
theorem Program_set_loc_total (self : Program) (ctx : UnwindContext) (p : Std.Usize) : Total (_root_.ldb_core.ldb_cfi.program.Program.set_loc self ctx p) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.Program.set_loc.spec self ctx p)
theorem Program_restore_total (self : Program) (ctx : UnwindContext) (reg : Std.U64) : Total (_root_.ldb_core.ldb_cfi.program.Program.restore self ctx reg) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.Program.restore.spec self ctx reg)
theorem Program_block_total (self : Program) (p : Std.Usize) : Total (_root_.ldb_core.ldb_cfi.program.Program.block self p) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.Program.block.spec self p)
theorem Program_step_total (self : Program) (ctx : UnwindContext) (off : Std.Usize) : Total (_root_.ldb_core.ldb_cfi.program.Program.step self ctx off) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.Program.step.spec self ctx off)
theorem UnwindContext_new_total  : Total (_root_.ldb_core.ldb_cfi.program.UnwindContext.new) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.UnwindContext.new.spec )
theorem UnwindContext_CoreDefaultDefault_default_total  : Total (_root_.ldb_core.ldb_cfi.program.UnwindContext.Insts.CoreDefaultDefault.default) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.UnwindContext.Insts.CoreDefaultDefault.default.spec )
theorem UnwindContext_reset_total (self : UnwindContext) : Total (_root_.ldb_core.ldb_cfi.program.UnwindContext.reset self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.UnwindContext.reset.spec self)
theorem UnwindContext_set_location_total (self : UnwindContext) (loc : Std.U64) : Total (_root_.ldb_core.ldb_cfi.program.UnwindContext.set_location self loc) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.UnwindContext.set_location.spec self loc)
theorem UnwindContext_location_total (self : UnwindContext) : Total (_root_.ldb_core.ldb_cfi.program.UnwindContext.impl.location self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.UnwindContext.impl.location.spec self)
theorem UnwindContext_end_total (self : UnwindContext) : Total (_root_.ldb_core.ldb_cfi.program.UnwindContext.impl.end self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.UnwindContext.impl.end.spec self)
theorem UnwindContext_cfa_total (self : UnwindContext) : Total (_root_.ldb_core.ldb_cfi.program.UnwindContext.cfa self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.UnwindContext.cfa.spec self)
theorem UnwindContext_rules_total (self : UnwindContext) : Total (_root_.ldb_core.ldb_cfi.program.UnwindContext.rules self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.UnwindContext.rules.spec self)
theorem UnwindContext_args_size_total (self : UnwindContext) : Total (_root_.ldb_core.ldb_cfi.program.UnwindContext.impl.args_size self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.UnwindContext.impl.args_size.spec self)
theorem UnwindContext_stack_depth_total (self : UnwindContext) : Total (_root_.ldb_core.ldb_cfi.program.UnwindContext.stack_depth self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.UnwindContext.stack_depth.spec self)
theorem UnwindContext_rule_total (self : UnwindContext) (reg : Std.U64) : Total (_root_.ldb_core.ldb_cfi.program.UnwindContext.rule self reg) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.UnwindContext.rule.spec self reg)
theorem UnwindContext_initial_rule_total (self : UnwindContext) (reg : Std.U64) : Total (_root_.ldb_core.ldb_cfi.program.UnwindContext.initial_rule self reg) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.UnwindContext.initial_rule.spec self reg)
theorem Program_run_total (self : Program) (ctx : UnwindContext) (pc : Std.U64) : Total (_root_.ldb_core.ldb_cfi.program.Program.run self ctx pc) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.Program.run.spec self ctx pc)
theorem FrameSection_cie_program_total (self : FrameSection) (cie : Cie) : Total (_root_.ldb_core.ldb_cfi.program.FrameSection.cie_program self cie) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.FrameSection.cie_program.spec self cie)
theorem FrameSection_fde_program_total (self : FrameSection) (cie : Cie) (fde : Fde) : Total (_root_.ldb_core.ldb_cfi.program.FrameSection.fde_program self cie fde) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.FrameSection.fde_program.spec self cie fde)
theorem FrameSection_run_cie_total (self : FrameSection) (cie : Cie) (ctx : UnwindContext) : Total (_root_.ldb_core.ldb_cfi.program.FrameSection.run_cie self cie ctx) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.FrameSection.run_cie.spec self cie ctx)
theorem FrameSection_start_fde_total (self : FrameSection) (cie : Cie) (fde : Fde) (ctx : UnwindContext) : Total (_root_.ldb_core.ldb_cfi.program.FrameSection.start_fde self cie fde ctx) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.FrameSection.start_fde.spec self cie fde ctx)
theorem FrameSection_unwind_row_total (self : FrameSection) (cie : Cie) (fde : Fde) (pc : Std.U64) (ctx : UnwindContext) : Total (_root_.ldb_core.ldb_cfi.program.FrameSection.unwind_row self cie fde pc ctx) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.FrameSection.unwind_row.spec self cie fde pc ctx)
theorem hdr_HdrHeader_CoreCloneClone_clone_total (self : hdr.HdrHeader) : Total (_root_.ldb_core.ldb_cfi.hdr.HdrHeader.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.hdr.HdrHeader.Insts.CoreCloneClone.clone.spec self)
theorem hdr_EhFrameHdr_CoreCloneClone_clone_total (self : hdr.EhFrameHdr) : Total (_root_.ldb_core.ldb_cfi.hdr.EhFrameHdr.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.hdr.EhFrameHdr.Insts.CoreCloneClone.clone.spec self)
theorem Error_CoreCloneClone_clone_total (self : Error) : Total (_root_.ldb_core.ldb_cfi.Error.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.Error.Insts.CoreCloneClone.clone.spec self)
theorem SectionKind_CoreCloneClone_clone_total (self : SectionKind) : Total (_root_.ldb_core.ldb_cfi.SectionKind.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.SectionKind.Insts.CoreCloneClone.clone.spec self)
theorem Bases_CoreCloneClone_clone_total (self : Bases) : Total (_root_.ldb_core.ldb_cfi.Bases.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.Bases.Insts.CoreCloneClone.clone.spec self)
theorem FrameSection_CoreCloneClone_clone_total (self : FrameSection) : Total (_root_.ldb_core.ldb_cfi.FrameSection.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.FrameSection.Insts.CoreCloneClone.clone.spec self)
theorem EntryKind_CoreCloneClone_clone_total (self : EntryKind) : Total (_root_.ldb_core.ldb_cfi.EntryKind.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.EntryKind.Insts.CoreCloneClone.clone.spec self)
theorem EntryHeader_CoreCloneClone_clone_total (self : EntryHeader) : Total (_root_.ldb_core.ldb_cfi.EntryHeader.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.EntryHeader.Insts.CoreCloneClone.clone.spec self)
theorem Cie_CoreCloneClone_clone_total (self : Cie) : Total (_root_.ldb_core.ldb_cfi.Cie.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.Cie.Insts.CoreCloneClone.clone.spec self)
theorem Fde_CoreCloneClone_clone_total (self : Fde) : Total (_root_.ldb_core.ldb_cfi.Fde.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.Fde.Insts.CoreCloneClone.clone.spec self)
theorem Augmentation_CoreCloneClone_clone_total (self : Augmentation) : Total (_root_.ldb_core.ldb_cfi.Augmentation.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.Augmentation.Insts.CoreCloneClone.clone.spec self)
theorem pointer_Pointer_CoreCloneClone_clone_total (self : pointer.Pointer) : Total (_root_.ldb_core.ldb_cfi.pointer.Pointer.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.pointer.Pointer.Insts.CoreCloneClone.clone.spec self)
theorem pointer_PointerContext_CoreCloneClone_clone_total (self : pointer.PointerContext) : Total (_root_.ldb_core.ldb_cfi.pointer.PointerContext.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.pointer.PointerContext.Insts.CoreCloneClone.clone.spec self)
theorem program_RegRule_CoreCloneClone_clone_total (self : program.RegRule) : Total (_root_.ldb_core.ldb_cfi.program.RegRule.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.RegRule.Insts.CoreCloneClone.clone.spec self)
theorem program_CfaRule_CoreCloneClone_clone_total (self : program.CfaRule) : Total (_root_.ldb_core.ldb_cfi.program.CfaRule.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.CfaRule.Insts.CoreCloneClone.clone.spec self)
theorem program_RuleSet_CoreCloneClone_clone_total (self : program.RuleSet) : Total (_root_.ldb_core.ldb_cfi.program.RuleSet.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.RuleSet.Insts.CoreCloneClone.clone.spec self)
theorem program_Step_CoreCloneClone_clone_total (self : program.Step) : Total (_root_.ldb_core.ldb_cfi.program.Step.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.Step.Insts.CoreCloneClone.clone.spec self)
theorem program_Program_CoreCloneClone_clone_total (self : program.Program) : Total (_root_.ldb_core.ldb_cfi.program.Program.Insts.CoreCloneClone.clone self) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.Program.Insts.CoreCloneClone.clone.spec self)
theorem pointer_Pointer_CoreCmpPartialEqPointer_eq_total (self other : pointer.Pointer) : Total (_root_.ldb_core.ldb_cfi.pointer.Pointer.Insts.CoreCmpPartialEqPointer.eq self other) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.pointer.Pointer.Insts.CoreCmpPartialEqPointer.eq.spec self other)
theorem hdr_HdrHeader_CoreCmpPartialEqHdrHeader_eq_total (self other : hdr.HdrHeader) : Total (_root_.ldb_core.ldb_cfi.hdr.HdrHeader.Insts.CoreCmpPartialEqHdrHeader.eq self other) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.hdr.HdrHeader.Insts.CoreCmpPartialEqHdrHeader.eq.spec self other)
theorem Error_CoreCmpPartialEqError_eq_total (self other : Error) : Total (_root_.ldb_core.ldb_cfi.Error.Insts.CoreCmpPartialEqError.eq self other) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.Error.Insts.CoreCmpPartialEqError.eq.spec self other)
theorem EntryKind_CoreCmpPartialEqEntryKind_eq_total (self other : EntryKind) : Total (_root_.ldb_core.ldb_cfi.EntryKind.Insts.CoreCmpPartialEqEntryKind.eq self other) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.EntryKind.Insts.CoreCmpPartialEqEntryKind.eq.spec self other)
theorem EntryHeader_CoreCmpPartialEqEntryHeader_eq_total (self other : EntryHeader) : Total (_root_.ldb_core.ldb_cfi.EntryHeader.Insts.CoreCmpPartialEqEntryHeader.eq self other) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.EntryHeader.Insts.CoreCmpPartialEqEntryHeader.eq.spec self other)
theorem Cie_CoreCmpPartialEqCie_eq_total (self other : Cie) : Total (_root_.ldb_core.ldb_cfi.Cie.Insts.CoreCmpPartialEqCie.eq self other) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.Cie.Insts.CoreCmpPartialEqCie.eq.spec self other)
theorem Fde_CoreCmpPartialEqFde_eq_total (self other : Fde) : Total (_root_.ldb_core.ldb_cfi.Fde.Insts.CoreCmpPartialEqFde.eq self other) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.Fde.Insts.CoreCmpPartialEqFde.eq.spec self other)
theorem Augmentation_CoreCmpPartialEqAugmentation_eq_total (self other : Augmentation) : Total (_root_.ldb_core.ldb_cfi.Augmentation.Insts.CoreCmpPartialEqAugmentation.eq self other) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.Augmentation.Insts.CoreCmpPartialEqAugmentation.eq.spec self other)
theorem program_RegRule_CoreCmpPartialEqRegRule_eq_total (self other : program.RegRule) : Total (_root_.ldb_core.ldb_cfi.program.RegRule.Insts.CoreCmpPartialEqRegRule.eq self other) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.RegRule.Insts.CoreCmpPartialEqRegRule.eq.spec self other)
theorem program_CfaRule_CoreCmpPartialEqCfaRule_eq_total (self other : program.CfaRule) : Total (_root_.ldb_core.ldb_cfi.program.CfaRule.Insts.CoreCmpPartialEqCfaRule.eq self other) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.CfaRule.Insts.CoreCmpPartialEqCfaRule.eq.spec self other)
theorem program_Step_CoreCmpPartialEqStep_eq_total (self other : program.Step) : Total (_root_.ldb_core.ldb_cfi.program.Step.Insts.CoreCmpPartialEqStep.eq self other) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.program.Step.Insts.CoreCmpPartialEqStep.eq.spec self other)
theorem Error_CoreConvertFromError_from_total (e : ldb_bytes.read.Error) : Total (_root_.ldb_core.ldb_cfi.Error.Insts.CoreConvertFromError.from e) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.Error.Insts.CoreConvertFromError.from.spec e)
theorem augmentation_total (buf : Slice Std.U8) (s s_end data : Std.Usize) (ctx : pointer.PointerContext) : Total (_root_.ldb_core.ldb_cfi.augmentation buf s s_end data ctx) :=
  total_of_spec (_root_.ldb_core.ldb_cfi.augmentation.spec buf s s_end data ctx)

end ldb_core.ldb_cfi
