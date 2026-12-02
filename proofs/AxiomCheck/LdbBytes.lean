/-
Axiom check for `ldb-bytes` (run by `lake build`, so by `scripts/check.sh`): every theorem
listed, and every declaration of the proof modules under `Proofs.LdbBytes` (and the shared `Proofs.Common`), depends only on
`propext`, `Classical.choice` and `Quot.sound`; otherwise this file fails to build.
Add the main theorems of each new proof file of the crate to the list. Files of other
crates go in their own `AxiomCheck/<Crate>.lean`; the gate picks every file here up.
-/
import AxiomCheck.Tool
import Proofs.LdbBytes.Leb128
import Proofs.LdbBytes.Read

-- LEB128: totality, functional specifications, round trips (Proofs/LdbBytes/Leb128.lean)
#assert_standard_axioms
  ldb_core.ldb_bytes.leb128.read_unsigned_total'
  ldb_core.ldb_bytes.leb128.read_signed_total'
  ldb_core.ldb_bytes.leb128.write_unsigned_total
  ldb_core.ldb_bytes.leb128.write_signed_total
  ldb_core.ldb_bytes.leb128.read_unsigned_spec
  ldb_core.ldb_bytes.leb128.read_signed_spec
  ldb_core.ldb_bytes.leb128.write_unsigned_spec
  ldb_core.ldb_bytes.leb128.write_signed_spec
  ldb_core.ldb_bytes.leb128.roundtrip_unsigned
  ldb_core.ldb_bytes.leb128.roundtrip_signed
  ldb_core.ldb_bytes.leb128.roundtrip_unsigned_empty
  ldb_core.ldb_bytes.leb128.roundtrip_signed_empty

-- ldb_bytes::read: L1 with exact error condition and value (Proofs/LdbBytes/Read.lean)
#assert_standard_axioms
  ldb_core.ldb_bytes.read.range_end.spec
  ldb_core.ldb_bytes.read.u8_at.spec
  ldb_core.ldb_bytes.read.u16_le.spec
  ldb_core.ldb_bytes.read.u24_le.spec
  ldb_core.ldb_bytes.read.u32_le.spec
  ldb_core.ldb_bytes.read.u64_le.spec
  ldb_core.ldb_bytes.read.i64_le.spec
  ldb_core.ldb_bytes.read.sub.spec
  ldb_core.ldb_bytes.read.tail.spec
  ldb_core.ldb_bytes.read.usize_from_u64.spec
  ldb_core.ldb_bytes.read.sub_u64.spec
  ldb_core.ldb_bytes.read.cstr_at.spec
  ldb_core.ldb_bytes.read.Error.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_bytes.read.Error.Insts.CoreCmpPartialEqError.eq.spec

#assert_standard_axioms_in_modules Proofs.LdbBytes
#assert_standard_axioms_in_modules Proofs.Common
