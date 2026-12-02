/-
Proofs about the Aeneas translation of `core/ldb-elf/src/symbols.rs`
(namespace `ldb_core.ldb_elf.symbols`).

L1: every function is total (see `Proofs/LdbElf/Elf.lean` for what the triples mean). A
symbol table built by `symbol_table_at` borrows two contiguous parts of the file, holds whole
24-byte entries only, and names a valid section; symbol names are parts of its string table.
-/
import Proofs.LdbElf.Elf

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_elf.symbols

@[step] theorem Symbol.bind.spec (sym : Symbol) : Symbol.bind sym ⦃ (_ : Std.U8) => True ⦄ := by
  unfold Symbol.bind; step*
@[step] theorem Symbol.kind.spec (sym : Symbol) : Symbol.kind sym ⦃ (_ : Std.U8) => True ⦄ := by
  unfold Symbol.kind; step*
@[step] theorem Symbol.visibility.spec (sym : Symbol) :
    Symbol.visibility sym ⦃ (_ : Std.U8) => True ⦄ := by
  unfold Symbol.visibility; step*
@[step] theorem SymbolTable.impl.count.spec (t : SymbolTable) :
    SymbolTable.impl.count t ⦃ (n : Std.Usize) => n = t.count ⦄ := by
  unfold SymbolTable.impl.count; step*
@[step] theorem SymbolTable.impl.strings.spec (t : SymbolTable) :
    SymbolTable.impl.strings t ⦃ (s : Slice Std.U8) => s = t.strings ⦄ := by
  unfold SymbolTable.impl.strings; step*

/-- **`SymbolTable::symbol`** is total for every table value (the bounds are re-checked
against the table's bytes); on success `i` is below the count. -/
@[step]
theorem SymbolTable.symbol.spec (t : SymbolTable) (i : Std.Usize) :
    SymbolTable.symbol t i ⦃ (r : core.result.Result Symbol Error) =>
      match r with
      | .Ok _ => i.val < t.count.val
      | .Err _ => True ⦄ := by
  unfold SymbolTable.symbol
  step* by agrind

/-- **`SymbolTable::symbol_name`** is total; the name is part of the string table. -/
@[step]
theorem SymbolTable.symbol_name.spec (t : SymbolTable) (sym : Symbol) :
    SymbolTable.symbol_name t sym ⦃ (r : core.result.Result (Slice Std.U8) Error) =>
      match r with
      | .Ok s => s.val <:+: t.strings.val
      | .Err _ => True ⦄ := by
  unfold SymbolTable.symbol_name
  step*
  exact r_post

/-- What `symbol_table_at` guarantees about the table it returns. -/
def TableOf (self : Elf) (t : SymbolTable) : Prop :=
  t.data.val <:+: self.data.val ∧ t.strings.val <:+: self.data.val ∧
    t.count.val * 24 ≤ t.data.length ∧ t.section_index.val < self.shnum.val

/-- **`Elf::symbol_table_at`** is total. -/
@[step]
theorem Elf.symbol_table_at.spec (self : Elf) (index : Std.Usize) :
    Elf.symbol_table_at self index ⦃ (r : core.result.Result SymbolTable Error) =>
      match r with
      | .Ok t => TableOf self t
      | .Err _ => True ⦄ := by
  unfold Elf.symbol_table_at
  step* by agrind
  all_goals
    have e := ok_of_branch cf_post ‹_›
    have e1 := ok_of_branch cf1_post ‹_›
    have e3 := ok_of_branch cf3_post ‹_›
    simp only [e, e1, e3] at r_post r1_post r3_post
    refine ⟨r1_post, r3_post, ?_, r_post⟩
    rw [i3_post, Slice.len_val, SYM_SIZE_val]
    exact Nat.div_mul_le_self _ _

/-- **`Elf::symtab`** is total. -/
@[step]
theorem Elf.symtab.spec (self : Elf) :
    Elf.symtab self ⦃ (r : core.result.Result (Option SymbolTable) Error) =>
      match r with
      | .Ok (some t) => TableOf self t
      | _ => True ⦄ := by
  unfold Elf.symtab
  step* by agrind

/-- **`Elf::dynsym`** is total. -/
@[step]
theorem Elf.dynsym.spec (self : Elf) :
    Elf.dynsym self ⦃ (r : core.result.Result (Option SymbolTable) Error) =>
      match r with
      | .Ok (some t) => TableOf self t
      | _ => True ⦄ := by
  unfold Elf.dynsym
  step* by agrind

end ldb_core.ldb_elf.symbols
