/-
Proofs about the Aeneas translation of `core/ldb-dwarf/src/die.rs`
(namespace `ldb_core.ldb_dwarf.die`).

L1: every function is total (no precondition on any `@[step]` triple), for every `Unit` value,
not only one built by `Unit::new`. The cursor walks terminate:

* `skip_attrs`, `attr`, `collect_bases` advance the specification offset in `.debug_abbrev` by
  at least two bytes per attribute (`next_attr`);
* `skip_children` advances the entry offset by at least one byte per entry (`die_at`
  returns `attrs_off > off`, and `skip_attrs` does not go backwards); the depth counter
  never underflows (it is at least 1 inside the loop).

Progress, for driver loops over a unit:

* `die_at off` gives `off < attrs_off ≤ data.length`;
* `next_attr` moves the specification cursor forward by at least two bytes, inside
  `.debug_abbrev`, and the value cursor never backwards (inside the unit when it moves);
* `attrs_end`/`skip_attrs` return an offset at or past `attrs_off` (inside the unit if past);
* `skip_children off` returns an offset at most `data.length`, strictly past `off` if `off`
  was inside the unit;
* `sibling die`, for an entry read by `die_at`, returns an offset strictly past the entry.
-/
import Proofs.LdbDwarf.Abbrev
import Proofs.LdbDwarf.Form
import Proofs.LdbDwarf.Tables

set_option linter.unusedTactic false
set_option linter.unreachableTactic false

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_dwarf.die

@[simp, scalar_tac_simps, grind =, agrind =] theorem NO_ATTRS_val : NO_ATTRS.val = Usize.max := by
  simp [NO_ATTRS]

@[step] theorem Die.is_null.spec (self : Die) :
    Die.is_null self ⦃ (b : Bool) => b = true ↔ self.code.val = 0 ⦄ := by
  unfold Die.is_null; step*

@[step] theorem UnitBases.for_unit.spec (h : unit.UnitHeader) :
    UnitBases.for_unit h ⦃ (_ : UnitBases) => True ⦄ := by
  unfold UnitBases.for_unit
  step*
  all_goals (simp only [ite_bind, bind_ok, Std.bind_assoc]; step*)

@[step] theorem UnitBases.with_skeleton.spec (self skeleton : UnitBases) (addr : Slice Std.U8)
    (address_size : Std.U8) :
    UnitBases.with_skeleton self skeleton addr address_size
      ⦃ (_ : core.result.Result UnitBases Error) => True ⦄ := by
  unfold UnitBases.with_skeleton
  step*

/-- **`Unit::new`**: the unit's bytes are the first `header.end` bytes of the section. -/
@[step] theorem Unit.new.spec (sec : Slice Std.U8) (header : unit.UnitHeader)
    (abbrevs : abbrev.Abbrevs) :
    Unit.new sec header abbrevs ⦃ (r : core.result.Result Unit Error) =>
      match r with
      | .Ok u => u.header = header ∧ u.abbrevs = abbrevs ∧ u.data.length = header.«end».val ∧
          u.data.val <:+: sec.val
      | .Err _ => True ⦄ := by
  unfold Unit.new
  step_auto
  all_goals
    resolve_branches
    first | (refine ⟨rfl, rfl, ?_, ?_⟩ <;> simp_all) | agrind

@[step] theorem Unit.encoding.spec (self : Unit) :
    Unit.encoding self ⦃ (_ : form.Encoding) => True ⦄ := by
  unfold Unit.encoding; step*

/-- What a successful `die_at off` guarantees. -/
def DiePost (self : Unit) (off : Std.Usize) (d : Die) : Prop :=
  d.offset = off ∧ off.val < d.attrs_off.val ∧ d.attrs_off.val ≤ self.data.length ∧
  (d.code.val = 0 → d.specs_off.val = Usize.max ∧ d.has_children = false)

/-- **`die_at`**: on success the attributes start past `off`, inside the unit. -/
@[step]
theorem Unit.die_at.spec (self : Unit) (off : Std.Usize) :
    Unit.die_at self off ⦃ (r : core.result.Result Die Error) =>
      match r with
      | .Ok d => DiePost self off d
      | .Err _ => True ⦄ := by
  unfold Unit.die_at
  step_auto
  all_goals
    resolve_branches
    try simp only [DiePost] at *
    first | scalar_tac | agrind

@[step]
theorem Unit.root.spec (self : Unit) :
    Unit.root self ⦃ (r : core.result.Result Die Error) =>
      match r with
      | .Ok d => DiePost self self.header.entries_off d
      | .Err _ => True ⦄ := by
  unfold Unit.root; step*

@[step]
theorem Unit.attrs.spec (self : Unit) (die : Die) :
    Unit.attrs self die ⦃ (c : AttrCursor) =>
      c.spec_off = die.specs_off ∧ c.value_off = die.attrs_off ⦄ := by
  unfold Unit.attrs; step*

/-- What a successful `next_attr c` that found an attribute guarantees. -/
def NextAttrPost (self : Unit) (c : AttrCursor) (a : Attribute) (c' : AttrCursor) : Prop :=
  c.spec_off.val + 2 ≤ c'.spec_off.val ∧ c'.spec_off.val ≤ self.abbrevs.data.length ∧
  a.offset = c.value_off ∧ form.ValuePost self.data c.value_off a.value c'.value_off

/-- **`next_attr`**: on success with an attribute, the specification cursor moves forward by
at least two bytes inside `.debug_abbrev`, and the value lies in the unit. -/
@[step]
theorem Unit.next_attr.spec (self : Unit) (c : AttrCursor) :
    Unit.next_attr self c ⦃ (r : core.result.Result (Option (Attribute × AttrCursor)) Error) =>
      match r with
      | .Ok (some (a, c')) => NextAttrPost self c a c'
      | _ => True ⦄ := by
  unfold Unit.next_attr
  step_auto
  all_goals
    resolve_branches
    try simp only [NextAttrPost] at *
    first | scalar_tac | agrind

/-! ### `skip_attrs`, `attrs_end` -/

/-- The value cursor never moves backwards, and once it has moved it is inside the unit. -/
def Fwd (n start p : Nat) : Prop := start ≤ p ∧ (start < p → p ≤ n)

theorem Unit.skip_attrs_loop.body.spec (s s1 : Slice Std.U8) (enc : form.Encoding)
    (start : Nat) (spec_off value_off : Std.Usize) (h : Fwd s.length start value_off.val) :
    Unit.skip_attrs_loop.body s s1 enc spec_off value_off ⦃ r =>
      match r with
      | .done (.Ok e) => Fwd s.length start e.val
      | .done (.Err _) => True
      | .cont (so, vo) => Fwd s.length start vo.val ∧
          s1.length - so.val < s1.length - spec_off.val ⦄ := by
  unfold Unit.skip_attrs_loop.body
  simp only [Fwd] at *
  step_auto
  all_goals
    resolve_branches
    try simp only [form.ValuePost] at *
    first | scalar_tac | agrind

/-- **`skip_attrs`**: on success at or past `attrs_off`, inside the unit if past. -/
@[step]
theorem Unit.skip_attrs.spec (self : Unit) (specs_off attrs_off : Std.Usize) :
    Unit.skip_attrs self specs_off attrs_off ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok e => Fwd self.data.length attrs_off.val e.val
      | .Err _ => True ⦄ := by
  unfold Unit.skip_attrs Unit.skip_attrs_loop
  step as ⟨enc⟩
  apply loop.spec_decr_nat
    (fun (x : Std.Usize × Std.Usize) => self.abbrevs.data.length - x.1.val)
    (fun x => Fwd self.data.length attrs_off.val x.2.val)
  · rintro ⟨so, vo⟩ h
    apply WP.spec_mono
      (Unit.skip_attrs_loop.body.spec self.data self.abbrevs.data enc attrs_off.val so vo h)
    rintro (⟨_, _⟩ | ⟨_ | _⟩) <;> simp
  · simp [Fwd]

/-- **`attrs_end`**: on success at or past `die.attrs_off`, inside the unit if past. -/
@[step]
theorem Unit.attrs_end.spec (self : Unit) (die : Die) :
    Unit.attrs_end self die ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok e => Fwd self.data.length die.attrs_off.val e.val
      | .Err _ => True ⦄ := by
  unfold Unit.attrs_end
  step*
  simp [Fwd]

/-! ### `attr` -/

theorem Unit.attr_loop.body.spec (uh : unit.UnitHeader) (s s1 : Slice Std.U8) (i : Std.Usize)
    (s2 : Slice Std.Usize) (b : Bool) («name» : Std.U64) (c : AttrCursor) :
    Unit.attr_loop.body uh s s1 i s2 b «name» c ⦃ r =>
      match r with
      | .done (.Ok (some a)) => a.value.InBounds s.length
      | .done _ => True
      | .cont c' => s1.length - c'.spec_off.val < s1.length - c.spec_off.val ⦄ := by
  unfold Unit.attr_loop.body
  step_auto
  all_goals
    resolve_branches
    try simp only [NextAttrPost, form.ValuePost] at *
    first | scalar_tac | agrind

/-- **`attr`**: on success with an attribute, a block, expression or inline string value lies
in the unit. -/
@[step]
theorem Unit.attr.spec (self : Unit) (die : Die) («name» : Std.U64) :
    Unit.attr self die «name» ⦃ (r : core.result.Result (Option Attribute) Error) =>
      match r with
      | .Ok (some a) => a.value.InBounds self.data.length
      | _ => True ⦄ := by
  unfold Unit.attr Unit.attr_loop
  step*
  apply loop.spec_decr_nat (fun c : AttrCursor => self.abbrevs.data.length - c.spec_off.val)
    (fun _ => True)
  · intro c _
    apply WP.spec_mono (Unit.attr_loop.body.spec self.header self.data self.abbrevs.data
      self.abbrevs.start self.abbrevs.slots self.abbrevs.complete «name» c)
    rintro (_ | ⟨⟨_ | _⟩ | _⟩) <;> simp_all
  · trivial

/-! ### `skip_children`, `sibling`, `first_child` -/

theorem Unit.skip_children_loop.body.spec (uh : unit.UnitHeader) (s s1 : Slice Std.U8)
    (i : Std.Usize) (s2 : Slice Std.Usize) (b : Bool) (off pos depth : Std.Usize)
    (h : off.val ≤ pos.val ∧ 1 ≤ depth.val) :
    Unit.skip_children_loop.body uh s s1 i s2 b pos depth ⦃ r =>
      match r with
      | .done (.Ok e) => e.val ≤ s.length ∧ (off.val < s.length → off.val < e.val) ∧
          (s.length ≤ off.val → e.val = s.length)
      | .done (.Err _) => True
      | .cont (pos', depth') => (off.val ≤ pos'.val ∧ 1 ≤ depth'.val) ∧
          s.length - pos'.val < s.length - pos.val ⦄ := by
  unfold Unit.skip_children_loop.body
  step_auto
  all_goals
    resolve_branches
    try simp only [DiePost, Fwd] at *
    first | scalar_tac | agrind

/-- **`skip_children`**: at most the unit length, strictly past `off` if `off` is inside
the unit, and the unit length otherwise. The depth counter starts at 1 and never underflows. -/
@[step]
theorem Unit.skip_children.spec (self : Unit) (off : Std.Usize) :
    Unit.skip_children self off ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok e => e.val ≤ self.data.length ∧ (off.val < self.data.length → off.val < e.val) ∧
          (self.data.length ≤ off.val → e.val = self.data.length)
      | .Err _ => True ⦄ := by
  unfold Unit.skip_children Unit.skip_children_loop
  apply loop.spec_decr_nat
    (fun (x : Std.Usize × Std.Usize) => self.data.length - x.1.val)
    (fun x => off.val ≤ x.1.val ∧ 1 ≤ x.2.val)
  · rintro ⟨pos, depth⟩ h
    apply WP.spec_mono (Unit.skip_children_loop.body.spec self.header self.data
      self.abbrevs.data self.abbrevs.start self.abbrevs.slots self.abbrevs.complete off pos depth h)
    rintro (⟨_, _⟩ | ⟨_ | _⟩) <;> simp
  · simp

set_option maxHeartbeats 4000000 in
/-- **`sibling`** is total. For an entry as `die_at` returns it (attributes after the entry's
offset, inside the unit), the next sibling is strictly past the entry, so a walk over
siblings terminates. -/
@[step]
theorem Unit.sibling.spec (self : Unit) (die : Die) :
    Unit.sibling self die ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok s => die.offset.val < die.attrs_off.val → die.attrs_off.val ≤ self.data.length →
          die.offset.val < s.val
      | .Err _ => True ⦄ := by
  unfold Unit.sibling
  step_auto
  all_goals
    resolve_branches
    try simp only [Fwd] at *
    try (cases ‹core.result.Result Std.Usize Error› <;> simp only at * <;> intro _ _)
    first | scalar_tac | agrind

/-- **`first_child`**: at or past the entry's attributes. -/
@[step]
theorem Unit.first_child.spec (self : Unit) (die : Die) :
    Unit.first_child self die ⦃ (r : core.result.Result (Option Std.Usize) Error) =>
      match r with
      | .Ok (some c) => die.attrs_off.val ≤ c.val
      | _ => True ⦄ := by
  unfold Unit.first_child
  step_auto
  all_goals
    resolve_branches
    try simp only [Fwd] at *
    first | scalar_tac | agrind

/-! ### Bases -/

@[step]
theorem apply_base_attr.spec (b : UnitBases) (a : Attribute) :
    apply_base_attr b a ⦃ (_ : UnitBases) => True ⦄ := by
  unfold apply_base_attr
  split <;> step*

theorem Unit.collect_bases_loop.body.spec (uh : unit.UnitHeader) (s s1 : Slice Std.U8)
    (i : Std.Usize) (s2 : Slice Std.Usize) (b : Bool) (b1 : UnitBases) (c : AttrCursor) :
    Unit.collect_bases_loop.body uh s s1 i s2 b b1 c ⦃ r =>
      match r with
      | .done _ => True
      | .cont (_, c') => s1.length - c'.spec_off.val < s1.length - c.spec_off.val ⦄ := by
  unfold Unit.collect_bases_loop.body
  step_auto
  all_goals
    resolve_branches
    try simp only [NextAttrPost] at *
    first | scalar_tac | agrind

@[step]
theorem Unit.collect_bases.spec (self : Unit) (root : Die) (start : UnitBases) :
    Unit.collect_bases self root start ⦃ (_ : core.result.Result UnitBases Error) => True ⦄ := by
  unfold Unit.collect_bases Unit.collect_bases_loop
  step*
  apply loop.spec_decr_nat
    (fun (x : UnitBases × AttrCursor) => self.abbrevs.data.length - x.2.spec_off.val)
    (fun _ => True)
  · rintro ⟨b1, c⟩ _
    apply WP.spec_mono (Unit.collect_bases_loop.body.spec self.header self.data
      self.abbrevs.data self.abbrevs.start self.abbrevs.slots self.abbrevs.complete b1 c)
    rintro (_ | ⟨_, _⟩) <;> simp_all
  · trivial

@[step]
theorem Unit.resolve_base_address.spec (self : Unit) (b : UnitBases) (addr : Slice Std.U8) :
    Unit.resolve_base_address self b addr ⦃ (_ : core.result.Result UnitBases Error) => True ⦄ := by
  unfold Unit.resolve_base_address
  step*

/-- **`bases`** is total. -/
@[step]
theorem Unit.bases.spec (self : Unit) (addr : Slice Std.U8) :
    Unit.bases self addr ⦃ (_ : core.result.Result UnitBases Error) => True ⦄ := by
  unfold Unit.bases
  step*

end ldb_core.ldb_dwarf.die
