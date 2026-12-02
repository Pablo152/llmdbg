/-
Proofs about the Aeneas translation of `core/ldb-elf/src/dynamic.rs`
(namespace `ldb_core.ldb_elf.dynamic`).

L1: every function is total (see `Proofs/LdbElf/Elf.lean` for what the triples mean). A
dynamic table counts only entries that lie inside its bytes, and the tables `Elf::dynamic`
builds borrow contiguous parts of the file.
-/
import Proofs.LdbElf.Elf

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_elf.dynamic

-- `Elf::dynamic` lives in the Rust module `dynamic`, hence `…dynamic.Elf.dynamic`.
set_option linter.dupNamespace false

/-- **`entry_at`** is total; on success the 16-byte entry lies inside the data. -/
@[step]
theorem entry_at.spec (data : Slice Std.U8) (i : Std.Usize) :
    entry_at data i ⦃ (r : core.result.Result DynamicEntry Error) =>
      match r with
      | .Ok _ => i.val * 16 + 16 ≤ data.length
      | .Err _ => True ⦄ := by
  unfold entry_at
  step* by agrind

theorem count_until_null_loop.body.spec (data : Slice Std.U8) (slots i : Std.Usize)
    (h : i.val ≤ slots.val) :
    count_until_null_loop.body data slots i ⦃ r =>
      match r with
      | .done n => n.val ≤ slots.val
      | .cont j => j.val ≤ slots.val ∧ slots.val - j.val < slots.val - i.val ⦄ := by
  unfold count_until_null_loop.body
  step*

/-- **`count_until_null`** is total and counts at most the whole entries in `data`. -/
@[step]
theorem count_until_null.spec (data : Slice Std.U8) :
    count_until_null data ⦃ (n : Std.Usize) => n.val * 16 ≤ data.length ⦄ := by
  unfold count_until_null count_until_null_loop
  step as ⟨slots, hslots⟩
  apply WP.spec_mono
  · apply loop.spec_decr_nat (fun j : Std.Usize => slots.val - j.val) (fun j => j.val ≤ slots.val)
      (fun n : Std.Usize => n.val ≤ slots.val)
    · intro j hj
      apply WP.spec_mono (count_until_null_loop.body.spec data slots j hj)
      rintro (_ | _) h <;> simpa using h
    · simp
  · intro n hn
    have : slots.val * 16 ≤ data.length := by
      rw [hslots, Slice.len_val, DYN_SIZE_val]; exact Nat.div_mul_le_self _ _
    have : n.val * 16 ≤ slots.val * 16 := Nat.mul_le_mul_right 16 hn
    scalar_tac

/-- **`DynamicTable::new`** is total. -/
@[step]
theorem DynamicTable.new.spec (data strings : Slice Std.U8) :
    DynamicTable.new data strings ⦃ (t : DynamicTable) =>
      t.data = data ∧ t.strings = strings ∧ t.count.val * 16 ≤ data.length ⦄ := by
  unfold DynamicTable.new
  step*

@[step]
theorem DynamicTable.impl.count.spec (t : DynamicTable) :
    DynamicTable.impl.count t ⦃ (n : Std.Usize) => n = t.count ⦄ := by
  unfold DynamicTable.impl.count; step*

/-- **`DynamicTable::entry`** is total for every table value; on success `i < count`. -/
@[step]
theorem DynamicTable.entry.spec (t : DynamicTable) (i : Std.Usize) :
    DynamicTable.entry t i ⦃ (r : core.result.Result DynamicEntry Error) =>
      match r with
      | .Ok _ => i.val < t.count.val
      | .Err _ => True ⦄ := by
  unfold DynamicTable.entry
  step* by agrind

/-- **`DynamicTable::string`** is total; the string is part of the table's string data. -/
@[step]
theorem DynamicTable.string.spec (t : DynamicTable) (e : DynamicEntry) :
    DynamicTable.string t e ⦃ (r : core.result.Result (Slice Std.U8) Error) =>
      match r with
      | .Ok s => s.val <:+: t.strings.val
      | .Err _ => True ⦄ := by
  unfold DynamicTable.string
  step*
  exact r_post

theorem DynamicTable.find_loop.body.spec (s s1 : Slice Std.U8) (i : Std.Usize) (tag : Std.I64)
    (i1 : Std.Usize) (h : i1.val ≤ i.val) :
    DynamicTable.find_loop.body s s1 i tag i1 ⦃ r =>
      match r with
      | .done _ => True
      | .cont j => j.val ≤ i.val ∧ i.val - j.val < i.val - i1.val ⦄ := by
  unfold DynamicTable.find_loop.body
  step*

/-- **`DynamicTable::find`** is total. -/
@[step]
theorem DynamicTable.find.spec (t : DynamicTable) (tag : Std.I64) :
    DynamicTable.find t tag ⦃ (_ : core.result.Result (Option Std.U64) Error) => True ⦄ := by
  unfold DynamicTable.find DynamicTable.find_loop
  apply loop.spec_decr_nat (fun j : Std.Usize => t.count.val - j.val)
    (fun j => j.val ≤ t.count.val)
  · intro j hj
    apply WP.spec_mono (DynamicTable.find_loop.body.spec _ _ _ tag j hj)
    rintro (_ | _) h <;> simp_all
  · simp

/-- **`Elf::dynamic_strings`** is total; the strings are a contiguous part of the file. -/
@[step]
theorem Elf.dynamic_strings.spec (self : Elf) (table : DynamicTable) :
    Elf.dynamic_strings self table ⦃ (r : core.result.Result (Slice Std.U8) Error) =>
      match r with
      | .Ok s => s.val <:+: self.data.val
      | .Err _ => True ⦄ := by
  unfold Elf.dynamic_strings
  step* by agrind

/-- What `Elf::dynamic` guarantees about the table it returns. -/
def TableIn (self : Elf) (t : DynamicTable) : Prop :=
  t.data.val <:+: self.data.val ∧ t.strings.val <:+: self.data.val ∧
    t.count.val * 16 ≤ t.data.length

/-- **`Elf::dynamic`** is total. -/
@[step]
theorem Elf.dynamic.spec (self : Elf) :
    Elf.dynamic self ⦃ (r : core.result.Result (Option DynamicTable) Error) =>
      match r with
      | .Ok (some t) => TableIn self t
      | _ => True ⦄ := by
  unfold Elf.dynamic
  step* by agrind
  all_goals (simp only [TableIn]; agrind)

end ldb_core.ldb_elf.dynamic
