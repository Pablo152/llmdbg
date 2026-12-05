/-
Root of the `ldb-dwarf` proofs: imports every proof file of the crate (`Proofs/LdbDwarf/`).
`lake build` builds a file there only once it is imported here (directly or through another
file listed here), and `scripts/check.sh` fails while one is not. `AxiomCheck/LdbDwarf.lean`
imports this file and sweeps every module below `Proofs.LdbDwarf`.
-/
import Proofs.LdbDwarf.Lib
import Proofs.LdbDwarf.Abbrev
import Proofs.LdbDwarf.Unit
import Proofs.LdbDwarf.Tables
import Proofs.LdbDwarf.Form
import Proofs.LdbDwarf.Die
import Proofs.LdbDwarf.Lists
import Proofs.LdbDwarf.Derived
import Proofs.LdbDwarf.Total
