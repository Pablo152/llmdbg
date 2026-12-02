/-
L1 for `ldb-inflate`, stated plainly: each public function returns `ok` on every input (no
panic, overflow, out-of-bounds access or divergence), and each one that takes a buffer as
`&mut [_]` gives it back with the same length. Corollaries of the `@[step]` specifications
in the other files of this directory; `AxiomCheck/LdbInflate.lean` checks both.

`Usize` is not fixed to 64 bits in the Aeneas model, so these hold on 32-bit hosts too.
-/
import Proofs.LdbInflate.Zlib

open Aeneas Aeneas.Std Result

namespace ldb_core.ldb_inflate

/-- `m` returns `ok` with a value whose buffer component `buf x` has length `n`. -/
def KeepsLength {α β : Type} (m : Result α) (buf : α → Slice β) (n : Nat) : Prop :=
  ∃ x, m = ok x ∧ (buf x).length = n

-- adler
theorem adler32_total (data : Slice Std.U8) :
    ∃ x, adler.adler32 data = ok x ∧ x.val = adler.adlerSpec data.val :=
  exists_ok_of_spec (adler.adler32.spec data)
theorem adler32_sums_total (data : Slice Std.U8) (start : Std.Usize) (a b : Std.U32) :
    Total (adler.adler32_sums data start a b) :=
  total_of_spec (adler.adler32_sums.spec data start a b)

-- bits
theorem bit_len_total (input : Slice Std.U8) : Total (bits.bit_len input) :=
  total_of_spec (bits.bit_len.spec input)
theorem word_at_total (input : Slice Std.U8) (b : Std.Usize) : Total (bits.word_at input b) :=
  total_of_spec (bits.word_at.spec input b)
theorem peek_total (input : Slice Std.U8) (pos : Std.Usize) : Total (bits.peek input pos) :=
  total_of_spec (bits.peek.spec input pos)
theorem consume_total (input : Slice Std.U8) (pos n : Std.Usize) :
    Total (bits.consume input pos n) :=
  total_of_spec (bits.consume.spec input pos n)
theorem low_bits_total (v : Std.U64) (n : Std.U32) : Total (bits.low_bits v n) :=
  total_of_spec (bits.low_bits.spec v n)
theorem get_total (input : Slice Std.U8) (pos : Std.Usize) (n : Std.U32) :
    Total (bits.get input pos n) :=
  total_of_spec (bits.get.spec input pos n)
theorem align_to_byte_total (pos : Std.Usize) : Total (bits.align_to_byte pos) :=
  total_of_spec (bits.align_to_byte.spec pos)

-- huffman
theorem entry_total (kind nbits value : Std.U32) : Total (huffman.entry kind nbits value) :=
  total_of_spec (huffman.entry.spec kind nbits value)
theorem entry_kind_total (e : Std.U32) : Total (huffman.entry_kind e) :=
  total_of_spec (huffman.entry_kind.spec e)
theorem entry_bits_total (e : Std.U32) : Total (huffman.entry_bits e) :=
  total_of_spec (huffman.entry_bits.spec e)
theorem entry_value_total (e : Std.U32) : Total (huffman.entry_value e) :=
  total_of_spec (huffman.entry_value.spec e)
theorem count_lengths_total (lens : Slice Std.U8) : Total (huffman.count_lengths lens) :=
  total_of_spec (huffman.count_lengths.spec lens)
theorem kraft_total (counts : Array Std.U16 16#usize) : Total (huffman.kraft counts) :=
  total_of_spec (huffman.kraft.spec counts)
theorem sort_symbols_total (lens : Slice Std.U8) (offs : Array Std.U16 16#usize) :
    Total (huffman.sort_symbols lens offs) :=
  total_of_spec (huffman.sort_symbols.spec lens offs)
theorem reverse_bits_total (code len : Std.U32) : Total (huffman.reverse_bits code len) :=
  total_of_spec (huffman.reverse_bits.spec code len)
theorem fill_total (table : Slice Std.U32) (start step «end» : Std.Usize) (e : Std.U32) :
    KeepsLength (huffman.fill table start step «end» e) Prod.snd table.length := by
  obtain ⟨⟨a, b⟩, h1, h2⟩ := exists_ok_of_spec (huffman.fill.spec table start step «end» e)
  exact ⟨_, h1, h2⟩
theorem clear_total (table : Slice Std.U32) (n : Std.Usize) :
    KeepsLength (huffman.clear table n) Prod.snd table.length := by
  obtain ⟨⟨a, b⟩, h1, h2⟩ := exists_ok_of_spec (huffman.clear.spec table n)
  exact ⟨_, h1, h2⟩
theorem build_total (lens : Slice Std.U8) (table : Slice Std.U32) (root : Std.U32)
    (allow_incomplete : Bool) :
    KeepsLength (huffman.build lens table root allow_incomplete) Prod.snd table.length := by
  obtain ⟨⟨a, b⟩, h1, h2⟩ := exists_ok_of_spec (huffman.build.spec lens table root allow_incomplete)
  exact ⟨_, h1, h2⟩
theorem decode_total (input : Slice Std.U8) (pos : Std.Usize) (table : Slice Std.U32)
    (root : Std.U32) : Total (huffman.decode input pos table root) :=
  total_of_spec (huffman.decode.spec input pos table root)

-- inflate
theorem stored_total (input : Slice Std.U8) (pos : Std.Usize) (out : Slice Std.U8)
    (o : Std.Usize) :
    KeepsLength (inflate.stored input pos out o) Prod.snd out.length := by
  obtain ⟨x, h1, h2⟩ := exists_ok_of_spec (inflate.stored.spec input pos out o)
  exact ⟨x, h1, by simp at h2; exact h2.2⟩
theorem fixed_lit_lens_total : Total inflate.fixed_lit_lens :=
  total_of_spec inflate.fixed_lit_lens.spec
theorem fixed_tables_total (lit dist : Slice Std.U32) :
    ∃ x, inflate.fixed_tables lit dist = ok x ∧ x.2.1.length = lit.length ∧
      x.2.2.length = dist.length := by
  obtain ⟨⟨a, b, c⟩, h1, h2⟩ := exists_ok_of_spec (inflate.fixed_tables.spec lit dist)
  exact ⟨_, h1, h2⟩
theorem cl_lens_total (input : Slice Std.U8) (pos hclen : Std.Usize) :
    Total (inflate.cl_lens input pos hclen) :=
  total_of_spec (inflate.cl_lens.spec input pos hclen)
theorem code_lens_total (input : Slice Std.U8) (pos : Std.Usize) (cl : Slice Std.U32)
    (n : Std.Usize) : Total (inflate.code_lens input pos cl n) :=
  total_of_spec (inflate.code_lens.spec input pos cl n)
theorem dynamic_tables_total (input : Slice Std.U8) (pos : Std.Usize) (lit dist : Slice Std.U32) :
    ∃ x, inflate.dynamic_tables input pos lit dist = ok x ∧ x.2.1.length = lit.length ∧
      x.2.2.length = dist.length := by
  obtain ⟨x, h1, h2⟩ := exists_ok_of_spec (inflate.dynamic_tables.spec input pos lit dist)
  exact ⟨x, h1, by simp at h2; exact h2.2⟩
theorem length_distance_total (input : Slice Std.U8) (pos : Std.Usize) (sym : Std.U32)
    (out : Slice Std.U8) (o : Std.Usize) (dist : Slice Std.U32) :
    KeepsLength (inflate.length_distance input pos sym out o dist) Prod.snd out.length := by
  obtain ⟨x, h1, h2⟩ := exists_ok_of_spec (inflate.length_distance.spec input pos sym out o dist)
  exact ⟨x, h1, by simp at h2; exact h2.2⟩
theorem codes_total (input : Slice Std.U8) (pos : Std.Usize) (out : Slice Std.U8)
    (o : Std.Usize) (lit dist : Slice Std.U32) :
    KeepsLength (inflate.codes input pos out o lit dist) Prod.snd out.length := by
  obtain ⟨x, h1, h2⟩ := exists_ok_of_spec (inflate.codes.spec input pos out o lit dist)
  exact ⟨x, h1, by simp at h2; exact h2.2⟩
theorem block_total (input : Slice Std.U8) (pos : Std.Usize) (btype : Std.U32)
    (out : Slice Std.U8) (o : Std.Usize) (lit dist : Slice Std.U32) :
    ∃ x, inflate.block input pos btype out o lit dist = ok x ∧ x.2.1.length = out.length ∧
      x.2.2.1.length = lit.length ∧ x.2.2.2.length = dist.length := by
  obtain ⟨x, h1, h2⟩ := exists_ok_of_spec (inflate.block.spec input pos btype out o lit dist)
  exact ⟨x, h1, by simp at h2; exact h2.2⟩
theorem blocks_total (input : Slice Std.U8) (pos : Std.Usize) (out : Slice Std.U8)
    (lit dist : Slice Std.U32) :
    ∃ x, inflate.blocks input pos out lit dist = ok x ∧ x.2.1.length = out.length ∧
      x.2.2.1.length = lit.length ∧ x.2.2.2.length = dist.length := by
  obtain ⟨⟨a, b, c, d⟩, h1, h2⟩ := exists_ok_of_spec (inflate.blocks.spec input pos out lit dist)
  exact ⟨_, h1, h2⟩
/-- **`inflate`**: total on every input, and `out` keeps its length. -/
theorem inflate_total (input out : Slice Std.U8) :
    KeepsLength (inflate.inflate input out) Prod.snd out.length := by
  obtain ⟨x, h1, h2⟩ := exists_ok_of_spec (inflate.inflate.spec input out)
  exact ⟨x, h1, by simp at h2; exact h2.2⟩

-- zlib
theorem check_header_total (cmf flg : Std.U8) : Total (zlib.check_header cmf flg) :=
  total_of_spec (zlib.check_header.spec cmf flg)
theorem u32_be_total (input : Slice Std.U8) (off : Std.Usize) : Total (zlib.u32_be input off) :=
  total_of_spec (zlib.u32_be.spec input off)
/-- **`zlib_decompress`**: total on every input, and `out` keeps its length. -/
theorem zlib_decompress_total (input out : Slice Std.U8) :
    KeepsLength (zlib.zlib_decompress input out) Prod.snd out.length := by
  obtain ⟨x, h1, h2⟩ := exists_ok_of_spec (zlib.zlib_decompress.spec input out)
  exact ⟨x, h1, by simp at h2; exact h2.2⟩

end ldb_core.ldb_inflate
