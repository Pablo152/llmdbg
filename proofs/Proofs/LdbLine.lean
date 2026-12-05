/-
Root of the `ldb-line` proofs: imports every proof file of the crate (`Proofs/LdbLine/`).
`lake build` builds a file there only once it is imported here (directly or through another
file listed here), and `scripts/check.sh` fails while one is not. `AxiomCheck/LdbLine.lean`
imports this file and sweeps every module below `Proofs.LdbLine`.
-/
import Proofs.LdbLine.Util
import Proofs.LdbLine.Helpers
import Proofs.LdbLine.Tables
import Proofs.LdbLine.Header
import Proofs.LdbLine.Program
import Proofs.LdbLine.Derived
import Proofs.LdbLine.Total
