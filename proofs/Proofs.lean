/-
Root module of the `Proofs` library (`proofs/lakefile.lean`). `lake build` builds exactly
the modules imported from here and from `AxiomCheck.lean`, transitively: the shared
infrastructure and one root file per crate (`Proofs/LdbX86.lean` imports the files of
`Proofs/LdbX86/`). A new proof file is built once its crate's root file imports it; a new
crate once its root file is imported here and its axiom check in `AxiomCheck.lean`.
Until then other agents' `lake build`s never see it, so a draft next to finished proofs
breaks no one else's proof work (build one alone with `lake build Proofs.LdbX86.Draft`).
`scripts/check.sh` does fail while a `.lean` file under `Proofs/` or `AxiomCheck/` is not
reachable from these roots, or is not swept by an axiom check.
-/
import Proofs.Common
import Proofs.LdbBytes
import Proofs.LdbElf
import Proofs.LdbInflate
import Proofs.LdbLine
import Proofs.LdbDwarf
import Proofs.LdbX86
import Proofs.LdbCfi
import Proofs.LdbExpr
