/-
Axiom check for `ldb-inflate` (run by `lake build`, so by `scripts/check.sh`): every theorem
listed, and every declaration of the proof modules under `Proofs.LdbInflate`, depends only on
`propext`, `Classical.choice` and `Quot.sound`; otherwise this file fails to build.
Add the main theorems of each new proof file of the crate to the list.
-/
import AxiomCheck.Tool
import Proofs.LdbInflate.Total

-- L1, plain statements (Proofs/LdbInflate/Total.lean)
#assert_standard_axioms
  ldb_core.ldb_inflate.adler32_total
  ldb_core.ldb_inflate.adler32_sums_total
  ldb_core.ldb_inflate.bit_len_total
  ldb_core.ldb_inflate.word_at_total
  ldb_core.ldb_inflate.peek_total
  ldb_core.ldb_inflate.consume_total
  ldb_core.ldb_inflate.low_bits_total
  ldb_core.ldb_inflate.get_total
  ldb_core.ldb_inflate.align_to_byte_total
  ldb_core.ldb_inflate.entry_total
  ldb_core.ldb_inflate.entry_kind_total
  ldb_core.ldb_inflate.entry_bits_total
  ldb_core.ldb_inflate.entry_value_total
  ldb_core.ldb_inflate.count_lengths_total
  ldb_core.ldb_inflate.kraft_total
  ldb_core.ldb_inflate.sort_symbols_total
  ldb_core.ldb_inflate.reverse_bits_total
  ldb_core.ldb_inflate.fill_total
  ldb_core.ldb_inflate.clear_total
  ldb_core.ldb_inflate.build_total
  ldb_core.ldb_inflate.decode_total
  ldb_core.ldb_inflate.stored_total
  ldb_core.ldb_inflate.fixed_lit_lens_total
  ldb_core.ldb_inflate.fixed_tables_total
  ldb_core.ldb_inflate.cl_lens_total
  ldb_core.ldb_inflate.code_lens_total
  ldb_core.ldb_inflate.dynamic_tables_total
  ldb_core.ldb_inflate.length_distance_total
  ldb_core.ldb_inflate.codes_total
  ldb_core.ldb_inflate.block_total
  ldb_core.ldb_inflate.blocks_total
  ldb_core.ldb_inflate.inflate_total
  ldb_core.ldb_inflate.check_header_total
  ldb_core.ldb_inflate.u32_be_total
  ldb_core.ldb_inflate.zlib_decompress_total

-- @[step] specifications (Proofs/LdbInflate/Lib.lean)
#assert_standard_axioms
  ldb_core.ldb_inflate.Error.Insts.CoreCloneClone.clone.spec
  ldb_core.ldb_inflate.Error.Insts.CoreCmpPartialEqError.eq.spec

-- @[step] specifications (Proofs/LdbInflate/Bits.lean)
#assert_standard_axioms
  ldb_core.ldb_inflate.bits.bit_len.spec
  ldb_core.ldb_inflate.bits.byte_or_zero.spec
  ldb_core.ldb_inflate.bits.byte_at_or_zero.spec
  ldb_core.ldb_inflate.bits.word_at.spec
  ldb_core.ldb_inflate.bits.peek.spec
  ldb_core.ldb_inflate.bits.consume.spec
  ldb_core.ldb_inflate.bits.low_bits.spec
  ldb_core.ldb_inflate.bits.get.spec
  ldb_core.ldb_inflate.bits.align_to_byte.spec

-- @[step] specifications (Proofs/LdbInflate/Adler.lean)
#assert_standard_axioms
  ldb_core.ldb_inflate.adler.sum_run_loop.body.spec
  ldb_core.ldb_inflate.adler.sum_run.spec
  ldb_core.ldb_inflate.adler.adler32_sums_loop.body.spec
  ldb_core.ldb_inflate.adler.adler32_sums_loop.spec
  ldb_core.ldb_inflate.adler.adler32_sums.spec
  ldb_core.ldb_inflate.adler.adler32.spec

-- @[step] specifications (Proofs/LdbInflate/Huffman.lean)
#assert_standard_axioms
  ldb_core.ldb_inflate.huffman.entry.spec
  ldb_core.ldb_inflate.huffman.entry_kind.spec
  ldb_core.ldb_inflate.huffman.entry_bits.spec
  ldb_core.ldb_inflate.huffman.entry_value.spec
  ldb_core.ldb_inflate.huffman.count_lengths_loop.body.spec
  ldb_core.ldb_inflate.huffman.count_lengths.spec
  ldb_core.ldb_inflate.huffman.kraft_loop.body.spec
  ldb_core.ldb_inflate.huffman.kraft.spec
  ldb_core.ldb_inflate.huffman.first_index_loop.body.spec
  ldb_core.ldb_inflate.huffman.first_index.spec
  ldb_core.ldb_inflate.huffman.sort_symbols_loop.body.spec
  ldb_core.ldb_inflate.huffman.sort_symbols.spec
  ldb_core.ldb_inflate.huffman.reverse_bits_loop.body.spec
  ldb_core.ldb_inflate.huffman.reverse_bits.spec
  ldb_core.ldb_inflate.huffman.fill_loop.body.spec
  ldb_core.ldb_inflate.huffman.fill_loop.spec
  ldb_core.ldb_inflate.huffman.fill.spec
  ldb_core.ldb_inflate.huffman.clear.spec
  ldb_core.ldb_inflate.huffman.fill_codes_loop.body.spec
  ldb_core.ldb_inflate.huffman.fill_codes_loop.spec
  ldb_core.ldb_inflate.huffman.fill_codes.spec
  ldb_core.ldb_inflate.huffman.build.spec
  ldb_core.ldb_inflate.huffman.decode.spec

-- @[step] specifications (Proofs/LdbInflate/Inflate.lean)
#assert_standard_axioms
  ldb_core.ldb_inflate.inflate.copy_bytes_loop.body.spec
  ldb_core.ldb_inflate.inflate.copy_bytes.spec
  ldb_core.ldb_inflate.inflate.copy_match_loop.body.spec
  ldb_core.ldb_inflate.inflate.copy_match.spec
  ldb_core.ldb_inflate.inflate.repeat_len_loop.body.spec
  ldb_core.ldb_inflate.inflate.repeat_len.spec
  ldb_core.ldb_inflate.inflate.fixed_lit_len.spec
  ldb_core.ldb_inflate.inflate.fixed_lit_lens.spec
  ldb_core.ldb_inflate.inflate.fixed_tables.spec
  ldb_core.ldb_inflate.inflate.cl_lens_loop.body.spec
  ldb_core.ldb_inflate.inflate.cl_lens.spec
  ldb_core.ldb_inflate.inflate.code_lens_loop.body.spec
  ldb_core.ldb_inflate.inflate.code_lens.spec
  ldb_core.ldb_inflate.inflate.dynamic_tables.spec
  ldb_core.ldb_inflate.inflate.stored.spec
  ldb_core.ldb_inflate.inflate.length_distance.spec
  ldb_core.ldb_inflate.inflate.codes_loop.body.spec
  ldb_core.ldb_inflate.inflate.codes.spec
  ldb_core.ldb_inflate.inflate.block.spec
  ldb_core.ldb_inflate.inflate.blocks_loop.body.spec
  ldb_core.ldb_inflate.inflate.blocks.spec
  ldb_core.ldb_inflate.inflate.inflate.spec

-- @[step] specifications (Proofs/LdbInflate/Zlib.lean)
#assert_standard_axioms
  ldb_core.ldb_inflate.zlib.check_header.spec
  ldb_core.ldb_inflate.zlib.u32_be.spec
  ldb_core.ldb_inflate.zlib.zlib_decompress.spec

#assert_standard_axioms_in_modules Proofs.LdbInflate
