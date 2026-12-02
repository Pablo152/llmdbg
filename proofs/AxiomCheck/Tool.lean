/-
Commands used by the per-crate axiom checks in this directory (one file per crate,
`AxiomCheck/<Crate>.lean`). They replace the former `#print axioms` list, whose output
`scripts/check.sh` had to parse (and which Lean wraps for long names). Here the check
is done in Lean, and a violation is an elaboration error, so it fails `lake build`.

* `#assert_standard_axioms n₁ n₂ …`: each named constant must exist and depend only on
  `propext`, `Classical.choice` and `Quot.sound`.
* `#assert_standard_axioms_in_modules M`: the same, for every declaration (theorems,
  definitions, instances, auxiliary declarations) defined in module `M` or in a module
  below it (`Proofs.LdbElf` covers `Proofs.LdbElf.Elf`, `Proofs.LdbElf.Derived`, …).
  Fails if no imported module matches, so a typo cannot make it vacuous.

The explicit list names the main results; the module sweep makes sure nothing in the
proof files was forgotten.
-/
import Lean

open Lean Elab Command

namespace AxiomCheck

/-- The axioms every Lean proof may use. -/
def standardAxioms : List Name := [``propext, ``Classical.choice, ``Quot.sound]

/-- Checks `names`; logs one summary line, or throws listing every offender. -/
def checkConstants (names : Array Name) (what : MessageData) : CommandElabM Unit := do
  let mut bad : Array MessageData := #[]
  for n in names do
    let axs ← collectAxioms n
    let extra := axs.filter (fun a => !standardAxioms.contains a)
    unless extra.isEmpty do
      bad := bad.push m!"{n} depends on {extra.toList}"
  if bad.isEmpty then
    logInfo m!"axiom check: {names.size} {what}: standard axioms only"
  else
    throwError m!"axiom check failed, non-standard axioms:\n{MessageData.joinSep bad.toList "\n"}"

syntax (name := assertStandardAxioms) "#assert_standard_axioms" (ppSpace ident)+ : command

@[command_elab assertStandardAxioms]
def elabAssertStandardAxioms : CommandElab := fun stx => do
  match stx with
  | `(#assert_standard_axioms $ids*) =>
    let names ← ids.mapM fun id => liftCoreM <| realizeGlobalConstNoOverloadWithInfo id
    checkConstants names m!"listed theorems"
  | _ => throwUnsupportedSyntax

syntax (name := assertStandardAxiomsInModules)
  "#assert_standard_axioms_in_modules" ident : command

@[command_elab assertStandardAxiomsInModules]
def elabAssertStandardAxiomsInModules : CommandElab := fun stx => do
  match stx with
  | `(#assert_standard_axioms_in_modules $m:ident) =>
    let pfx := m.getId
    let env ← getEnv
    let mods := env.header.moduleNames
    let matching := mods.filter (fun mod => pfx.isPrefixOf mod)
    if matching.isEmpty then
      throwError m!"no imported module is {pfx} or below it"
    let mut names : Array Name := #[]
    for (n, _) in env.constants.map₁.toList do
      if let some idx := env.getModuleIdxFor? n then
        if pfx.isPrefixOf mods[idx.toNat]! then
          names := names.push n
    names := names.qsort Name.quickLt
    checkConstants names m!"declarations of {matching.size} modules under {pfx}"
  | _ => throwUnsupportedSyntax

end AxiomCheck
