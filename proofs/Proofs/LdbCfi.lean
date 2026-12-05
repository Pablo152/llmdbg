/-
Root of the `ldb-cfi` proofs: imports every proof file of the crate (`Proofs/LdbCfi/`).
`lake build` builds a file there only once it is imported here (directly or through another
file listed here), and `scripts/check.sh` fails while one is not. `AxiomCheck/LdbCfi.lean`
imports this file and sweeps every module below `Proofs.LdbCfi`.
-/
import Proofs.LdbCfi.Util
import Proofs.LdbCfi.Pointer
import Proofs.LdbCfi.Entry
import Proofs.LdbCfi.Hdr
import Proofs.LdbCfi.Rules
import Proofs.LdbCfi.Program
import Proofs.LdbCfi.Run
import Proofs.LdbCfi.Derived
import Proofs.LdbCfi.Total
