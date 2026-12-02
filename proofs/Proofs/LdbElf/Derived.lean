/-
Totality of the trait impls derived in `ldb-elf` (`Clone`, `PartialEq`): generated code too,
so it is covered like the rest (the derived `PartialEq` of structs with slice fields compares
slices).
-/
import Proofs.LdbElf.Elf

open Aeneas Aeneas.Std Result

namespace ldb_core

@[step] theorem ldb_elf.dynamic.DynamicEntry.Insts.CoreCloneClone.clone.spec (self : ldb_core.ldb_elf.dynamic.DynamicEntry) :
    ldb_elf.dynamic.DynamicEntry.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_core.ldb_elf.dynamic.DynamicEntry) => True ⦄ := by
  unfold ldb_elf.dynamic.DynamicEntry.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_elf.dynamic.DynamicEntry.Insts.CoreCmpPartialEqDynamicEntry.eq.spec (self : ldb_core.ldb_elf.dynamic.DynamicEntry) (other : ldb_core.ldb_elf.dynamic.DynamicEntry) :
    ldb_elf.dynamic.DynamicEntry.Insts.CoreCmpPartialEqDynamicEntry.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_elf.dynamic.DynamicEntry.Insts.CoreCmpPartialEqDynamicEntry.eq; step*

@[step] theorem ldb_elf.dynamic.DynamicTable.Insts.CoreCloneClone.clone.spec (self : ldb_core.ldb_elf.dynamic.DynamicTable) :
    ldb_elf.dynamic.DynamicTable.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_core.ldb_elf.dynamic.DynamicTable) => True ⦄ := by
  unfold ldb_elf.dynamic.DynamicTable.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_elf.dynamic.DynamicTable.Insts.CoreCmpPartialEqDynamicTable.eq.spec (self : ldb_core.ldb_elf.dynamic.DynamicTable) (other : ldb_core.ldb_elf.dynamic.DynamicTable) :
    ldb_elf.dynamic.DynamicTable.Insts.CoreCmpPartialEqDynamicTable.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_elf.dynamic.DynamicTable.Insts.CoreCmpPartialEqDynamicTable.eq; step*

@[step] theorem ldb_elf.Error.Insts.CoreCloneClone.clone.spec (self : ldb_core.ldb_elf.Error) :
    ldb_elf.Error.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_core.ldb_elf.Error) => True ⦄ := by
  unfold ldb_elf.Error.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_elf.Error.Insts.CoreCmpPartialEqError.eq.spec (self : ldb_core.ldb_elf.Error) (other : ldb_core.ldb_elf.Error) :
    ldb_elf.Error.Insts.CoreCmpPartialEqError.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_elf.Error.Insts.CoreCmpPartialEqError.eq; step*

@[step] theorem ldb_elf.FileHeader.Insts.CoreCloneClone.clone.spec (self : ldb_core.ldb_elf.FileHeader) :
    ldb_elf.FileHeader.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_core.ldb_elf.FileHeader) => True ⦄ := by
  unfold ldb_elf.FileHeader.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_elf.FileHeader.Insts.CoreCmpPartialEqFileHeader.eq.spec (self : ldb_core.ldb_elf.FileHeader) (other : ldb_core.ldb_elf.FileHeader) :
    ldb_elf.FileHeader.Insts.CoreCmpPartialEqFileHeader.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_elf.FileHeader.Insts.CoreCmpPartialEqFileHeader.eq; step*

@[step] theorem ldb_elf.SectionHeader.Insts.CoreCloneClone.clone.spec (self : ldb_core.ldb_elf.SectionHeader) :
    ldb_elf.SectionHeader.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_core.ldb_elf.SectionHeader) => True ⦄ := by
  unfold ldb_elf.SectionHeader.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_elf.SectionHeader.Insts.CoreCmpPartialEqSectionHeader.eq.spec (self : ldb_core.ldb_elf.SectionHeader) (other : ldb_core.ldb_elf.SectionHeader) :
    ldb_elf.SectionHeader.Insts.CoreCmpPartialEqSectionHeader.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_elf.SectionHeader.Insts.CoreCmpPartialEqSectionHeader.eq; step*

@[step] theorem ldb_elf.ProgramHeader.Insts.CoreCloneClone.clone.spec (self : ldb_core.ldb_elf.ProgramHeader) :
    ldb_elf.ProgramHeader.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_core.ldb_elf.ProgramHeader) => True ⦄ := by
  unfold ldb_elf.ProgramHeader.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_elf.ProgramHeader.Insts.CoreCmpPartialEqProgramHeader.eq.spec (self : ldb_core.ldb_elf.ProgramHeader) (other : ldb_core.ldb_elf.ProgramHeader) :
    ldb_elf.ProgramHeader.Insts.CoreCmpPartialEqProgramHeader.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_elf.ProgramHeader.Insts.CoreCmpPartialEqProgramHeader.eq; step*

@[step] theorem ldb_elf.CompressionHeader.Insts.CoreCloneClone.clone.spec (self : ldb_core.ldb_elf.CompressionHeader) :
    ldb_elf.CompressionHeader.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_core.ldb_elf.CompressionHeader) => True ⦄ := by
  unfold ldb_elf.CompressionHeader.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_elf.CompressionHeader.Insts.CoreCmpPartialEqCompressionHeader.eq.spec (self : ldb_core.ldb_elf.CompressionHeader) (other : ldb_core.ldb_elf.CompressionHeader) :
    ldb_elf.CompressionHeader.Insts.CoreCmpPartialEqCompressionHeader.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_elf.CompressionHeader.Insts.CoreCmpPartialEqCompressionHeader.eq; step*

@[step] theorem ldb_elf.Elf.Insts.CoreCloneClone.clone.spec (self : ldb_core.ldb_elf.Elf) :
    ldb_elf.Elf.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_core.ldb_elf.Elf) => True ⦄ := by
  unfold ldb_elf.Elf.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_elf.notes.Note.Insts.CoreCloneClone.clone.spec (self : ldb_core.ldb_elf.notes.Note) :
    ldb_elf.notes.Note.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_core.ldb_elf.notes.Note) => True ⦄ := by
  unfold ldb_elf.notes.Note.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_elf.notes.Note.Insts.CoreCmpPartialEqNote.eq.spec (self : ldb_core.ldb_elf.notes.Note) (other : ldb_core.ldb_elf.notes.Note) :
    ldb_elf.notes.Note.Insts.CoreCmpPartialEqNote.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_elf.notes.Note.Insts.CoreCmpPartialEqNote.eq; step*

@[step] theorem ldb_elf.notes.NoteHeader.Insts.CoreCloneClone.clone.spec (self : ldb_core.ldb_elf.notes.NoteHeader) :
    ldb_elf.notes.NoteHeader.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_core.ldb_elf.notes.NoteHeader) => True ⦄ := by
  unfold ldb_elf.notes.NoteHeader.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_elf.notes.NoteHeader.Insts.CoreCmpPartialEqNoteHeader.eq.spec (self : ldb_core.ldb_elf.notes.NoteHeader) (other : ldb_core.ldb_elf.notes.NoteHeader) :
    ldb_elf.notes.NoteHeader.Insts.CoreCmpPartialEqNoteHeader.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_elf.notes.NoteHeader.Insts.CoreCmpPartialEqNoteHeader.eq; step*

@[step] theorem ldb_elf.symbols.Symbol.Insts.CoreCloneClone.clone.spec (self : ldb_core.ldb_elf.symbols.Symbol) :
    ldb_elf.symbols.Symbol.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_core.ldb_elf.symbols.Symbol) => True ⦄ := by
  unfold ldb_elf.symbols.Symbol.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_elf.symbols.Symbol.Insts.CoreCmpPartialEqSymbol.eq.spec (self : ldb_core.ldb_elf.symbols.Symbol) (other : ldb_core.ldb_elf.symbols.Symbol) :
    ldb_elf.symbols.Symbol.Insts.CoreCmpPartialEqSymbol.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_elf.symbols.Symbol.Insts.CoreCmpPartialEqSymbol.eq; step*

@[step] theorem ldb_elf.symbols.SymbolTable.Insts.CoreCloneClone.clone.spec (self : ldb_core.ldb_elf.symbols.SymbolTable) :
    ldb_elf.symbols.SymbolTable.Insts.CoreCloneClone.clone self ⦃ (_ : ldb_core.ldb_elf.symbols.SymbolTable) => True ⦄ := by
  unfold ldb_elf.symbols.SymbolTable.Insts.CoreCloneClone.clone; step*

@[step] theorem ldb_elf.symbols.SymbolTable.Insts.CoreCmpPartialEqSymbolTable.eq.spec (self : ldb_core.ldb_elf.symbols.SymbolTable) (other : ldb_core.ldb_elf.symbols.SymbolTable) :
    ldb_elf.symbols.SymbolTable.Insts.CoreCmpPartialEqSymbolTable.eq self other ⦃ (_ : Bool) => True ⦄ := by
  unfold ldb_elf.symbols.SymbolTable.Insts.CoreCmpPartialEqSymbolTable.eq; step*

end ldb_core
