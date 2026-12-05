/-
Root of the `ldb-elf` proofs: imports every proof file of the crate (`Proofs/LdbElf/`).
`lake build` builds a file there only once it is imported here (directly or through another
file listed here), and `scripts/check.sh` fails while one is not. `AxiomCheck/LdbElf.lean`
imports this file and sweeps every module below `Proofs.LdbElf`.
-/
import Proofs.LdbElf.Elf
import Proofs.LdbElf.Symbols
import Proofs.LdbElf.Notes
import Proofs.LdbElf.Dynamic
import Proofs.LdbElf.Derived
import Proofs.LdbElf.Total
