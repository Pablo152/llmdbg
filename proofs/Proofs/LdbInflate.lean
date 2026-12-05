/-
Root of the `ldb-inflate` proofs: imports every proof file of the crate (`Proofs/LdbInflate/`).
`lake build` builds a file there only once it is imported here (directly or through another
file listed here), and `scripts/check.sh` fails while one is not. `AxiomCheck/LdbInflate.lean`
imports this file and sweeps every module below `Proofs.LdbInflate`.
-/
import Proofs.LdbInflate.Lib
import Proofs.LdbInflate.Bits
import Proofs.LdbInflate.Adler
import Proofs.LdbInflate.Huffman
import Proofs.LdbInflate.Inflate
import Proofs.LdbInflate.Zlib
import Proofs.LdbInflate.Total
