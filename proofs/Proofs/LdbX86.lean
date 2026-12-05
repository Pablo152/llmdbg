/-
Root of the `ldb-x86` proofs: imports every proof file of the crate (`Proofs/LdbX86/`).
`lake build` builds a file there only once it is imported here (directly or through another
file listed here), and `scripts/check.sh` fails while one is not. `AxiomCheck/LdbX86.lean`
imports this file and sweeps every module below `Proofs.LdbX86`.
-/
import Proofs.LdbX86.Util
import Proofs.LdbX86.Decode
import Proofs.LdbX86.Window
import Proofs.LdbX86.Flow
import Proofs.LdbX86.Derived
import Proofs.LdbX86.Total
