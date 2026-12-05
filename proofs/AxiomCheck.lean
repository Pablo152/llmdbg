/-
Root module of the `AxiomCheck` library (`proofs/lakefile.lean`): imports the axiom check of
every crate, `AxiomCheck/<Crate>.lean`. Each imports its crate's proof root
(`Proofs.<Crate>`), checks the main theorems with `#assert_standard_axioms` and sweeps
every module below `Proofs.<Crate>` with `#assert_standard_axioms_in_modules`; either fails
the build on an axiom other than `propext`, `Classical.choice` and `Quot.sound`.
`scripts/check.sh` fails if a proof module is not swept by one of these files.
-/
import AxiomCheck.LdbBytes
import AxiomCheck.LdbElf
import AxiomCheck.LdbInflate
import AxiomCheck.LdbLine
import AxiomCheck.LdbDwarf
import AxiomCheck.LdbX86
import AxiomCheck.LdbCfi
import AxiomCheck.LdbExpr
