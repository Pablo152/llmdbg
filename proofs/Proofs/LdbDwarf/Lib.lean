/-
Proofs about the Aeneas translation of `core/ldb-dwarf/src/lib.rs`
(`Generated/LdbDwarf.lean`, namespace `ldb_core.ldb_dwarf`).

L1: every function is total. Each `@[step]` theorem is a total-correctness triple with no
precondition (see `Proofs/LdbElf/Elf.lean`), so `step*` uses it in every later file of the
crate. The postconditions carry what the cursor proofs of the later modules need: the
LEB128 readers return an offset strictly past the input and inside the buffer, and
`read_uint` reads `size ∈ {1, 2, 3, 4, 8}` bytes inside the buffer.
-/
import Generated.LdbDwarf
import Proofs.LdbBytes.Read
import Proofs.LdbBytes.Leb128

set_option linter.unusedTactic false
set_option linter.unreachableTactic false

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_dwarf

/-- See the instance for `ldb_bytes.read.Error`: needed by `step*` to split a `match` on a
`Result` with an unused error binder. -/
instance : Nonempty Error := ⟨.Truncated⟩

/-! ## `?` on `ldb_bytes::read::Error` (the `From` impl maps every error to `Truncated`) -/

@[step]
theorem from_residual_read_spec (T : Type) (r : core.result.Result Never ldb_bytes.read.Error) :
    core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual T
      Error.Insts.CoreConvertFromError r
    ⦃ (out : core.result.Result T Error) => out = .Err .Truncated ⦄ := by
  match r with
  | .Ok x => cases x
  | .Err e =>
    simp [core.result.Result.Insts.CoreOpsTry_traitFromResidualResult.from_residual,
      Error.Insts.CoreConvertFromError.from]

@[step]
theorem Error.Insts.CoreConvertFromError.from.spec (e : ldb_bytes.read.Error) :
    Error.Insts.CoreConvertFromError.from e ⦃ (r : Error) => r = .Truncated ⦄ := by
  unfold Error.Insts.CoreConvertFromError.from; step*

/-! ## LEB128 (`ldb_bytes.leb128.read_unsigned_spec'`/`read_signed_spec'` are `@[step]`) -/

@[step]
theorem leb_error.spec (e : ldb_bytes.leb128.Error) :
    leb_error e ⦃ (_ : Error) => True ⦄ := by
  unfold leb_error; split <;> step*

/-- **`uleb`**: on success the offset after the number is past `off` and inside `buf`. -/
@[step]
theorem uleb.spec (buf : Slice Std.U8) (off : Std.Usize) :
    uleb buf off ⦃ (r : core.result.Result (Std.U64 × Std.Usize) Error) =>
      match r with
      | .Ok (_, p) => off.val < p.val ∧ p.val ≤ buf.length
      | .Err _ => True ⦄ := by
  unfold uleb
  step*
  obtain ⟨_, _⟩ := ‹Std.U64 × Std.Usize›
  simp_all

/-- **`sleb`**: on success the offset after the number is past `off` and inside `buf`. -/
@[step]
theorem sleb.spec (buf : Slice Std.U8) (off : Std.Usize) :
    sleb buf off ⦃ (r : core.result.Result (Std.I64 × Std.Usize) Error) =>
      match r with
      | .Ok (_, p) => off.val < p.val ∧ p.val ≤ buf.length
      | .Err _ => True ⦄ := by
  unfold sleb
  step*
  obtain ⟨_, _⟩ := ‹Std.I64 × Std.Usize›
  simp_all

/-! ## Arithmetic helpers -/

@[step]
theorem to_usize.spec (v : Std.U64) :
    to_usize v ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok x => x.val = v.val
      | .Err _ => True ⦄ := by
  unfold to_usize
  step*

@[step]
theorem add.spec (a b : Std.Usize) :
    add a b ⦃ (r : core.result.Result Std.Usize Error) =>
      match r with
      | .Ok x => x.val = a.val + b.val
      | .Err _ => True ⦄ := by
  unfold add
  step*

@[step]
theorem add64.spec (a b : Std.U64) :
    add64 a b ⦃ (r : core.result.Result Std.U64 Error) =>
      match r with
      | .Ok x => x.val = a.val + b.val
      | .Err _ => True ⦄ := by
  unfold add64
  step*

/-- **`read_uint`**: on success `size` is one of 1, 2, 3, 4, 8 and the bytes read lie in
`buf`. -/
@[step]
theorem read_uint.spec (buf : Slice Std.U8) (off : Std.Usize) (size : Std.U8) :
    read_uint buf off size ⦃ (r : core.result.Result Std.U64 Error) =>
      match r with
      | .Ok _ => 1 ≤ size.val ∧ size.val ≤ 8 ∧ off.val + size.val ≤ buf.length
      | .Err _ => True ⦄ := by
  unfold read_uint
  step* by agrind
  all_goals (have e := ok_of_branch cf_post ‹_›; simp only [e] at r_post; scalar_tac)

/-- **`address_size_ok`**: exactly the sizes 1, 2, 4, 8. -/
@[step]
theorem address_size_ok.spec (size : Std.U8) :
    address_size_ok size ⦃ (b : Bool) =>
      b = true ↔ (size.val = 1 ∨ size.val = 2 ∨ size.val = 4 ∨ size.val = 8) ⦄ := by
  unfold address_size_ok
  step*

@[step]
theorem max_address.spec (size : Std.U8) :
    max_address size ⦃ (_ : Std.U64) => True ⦄ := by
  unfold max_address
  step*

/-! ## Constants from `consts.rs` used by the code, for the arithmetic solvers (Aeneas makes them
`@[irreducible]`) -/

@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_AT_addr_base_val : consts.DW_AT_addr_base.val = 115 := by
  simp [consts.DW_AT_addr_base]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_AT_GNU_addr_base_val : consts.DW_AT_GNU_addr_base.val = 8499 := by
  simp [consts.DW_AT_GNU_addr_base]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_AT_GNU_dwo_id_val : consts.DW_AT_GNU_dwo_id.val = 8497 := by
  simp [consts.DW_AT_GNU_dwo_id]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_AT_GNU_ranges_base_val : consts.DW_AT_GNU_ranges_base.val = 8498 := by
  simp [consts.DW_AT_GNU_ranges_base]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_AT_loclists_base_val : consts.DW_AT_loclists_base.val = 140 := by
  simp [consts.DW_AT_loclists_base]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_AT_low_pc_val : consts.DW_AT_low_pc.val = 17 := by
  simp [consts.DW_AT_low_pc]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_AT_rnglists_base_val : consts.DW_AT_rnglists_base.val = 116 := by
  simp [consts.DW_AT_rnglists_base]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_AT_sibling_val : consts.DW_AT_sibling.val = 1 := by
  simp [consts.DW_AT_sibling]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_AT_str_offsets_base_val : consts.DW_AT_str_offsets_base.val = 114 := by
  simp [consts.DW_AT_str_offsets_base]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_CHILDREN_no_val : consts.DW_CHILDREN_no.val = 0 := by
  simp [consts.DW_CHILDREN_no]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_CHILDREN_yes_val : consts.DW_CHILDREN_yes.val = 1 := by
  simp [consts.DW_CHILDREN_yes]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_FORM_exprloc_val : consts.DW_FORM_exprloc.val = 24 := by
  simp [consts.DW_FORM_exprloc]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_FORM_implicit_const_val : consts.DW_FORM_implicit_const.val = 33 := by
  simp [consts.DW_FORM_implicit_const]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_FORM_indirect_val : consts.DW_FORM_indirect.val = 22 := by
  simp [consts.DW_FORM_indirect]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LLE_base_address_val : consts.DW_LLE_base_address.val = 6 := by
  simp [consts.DW_LLE_base_address]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LLE_base_addressx_val : consts.DW_LLE_base_addressx.val = 1 := by
  simp [consts.DW_LLE_base_addressx]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LLE_default_location_val : consts.DW_LLE_default_location.val = 5 := by
  simp [consts.DW_LLE_default_location]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LLE_end_of_list_val : consts.DW_LLE_end_of_list.val = 0 := by
  simp [consts.DW_LLE_end_of_list]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LLE_GNU_view_pair_val : consts.DW_LLE_GNU_view_pair.val = 9 := by
  simp [consts.DW_LLE_GNU_view_pair]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LLE_offset_pair_val : consts.DW_LLE_offset_pair.val = 4 := by
  simp [consts.DW_LLE_offset_pair]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LLE_start_end_val : consts.DW_LLE_start_end.val = 7 := by
  simp [consts.DW_LLE_start_end]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LLE_start_length_val : consts.DW_LLE_start_length.val = 8 := by
  simp [consts.DW_LLE_start_length]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LLE_startx_endx_val : consts.DW_LLE_startx_endx.val = 2 := by
  simp [consts.DW_LLE_startx_endx]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_LLE_startx_length_val : consts.DW_LLE_startx_length.val = 3 := by
  simp [consts.DW_LLE_startx_length]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_RLE_base_address_val : consts.DW_RLE_base_address.val = 5 := by
  simp [consts.DW_RLE_base_address]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_RLE_base_addressx_val : consts.DW_RLE_base_addressx.val = 1 := by
  simp [consts.DW_RLE_base_addressx]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_RLE_end_of_list_val : consts.DW_RLE_end_of_list.val = 0 := by
  simp [consts.DW_RLE_end_of_list]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_RLE_offset_pair_val : consts.DW_RLE_offset_pair.val = 4 := by
  simp [consts.DW_RLE_offset_pair]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_RLE_start_end_val : consts.DW_RLE_start_end.val = 6 := by
  simp [consts.DW_RLE_start_end]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_RLE_start_length_val : consts.DW_RLE_start_length.val = 7 := by
  simp [consts.DW_RLE_start_length]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_RLE_startx_endx_val : consts.DW_RLE_startx_endx.val = 2 := by
  simp [consts.DW_RLE_startx_endx]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_RLE_startx_length_val : consts.DW_RLE_startx_length.val = 3 := by
  simp [consts.DW_RLE_startx_length]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_UT_compile_val : consts.DW_UT_compile.val = 1 := by
  simp [consts.DW_UT_compile]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_UT_partial_val : consts.DW_UT_partial.val = 3 := by
  simp [consts.DW_UT_partial]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_UT_skeleton_val : consts.DW_UT_skeleton.val = 4 := by
  simp [consts.DW_UT_skeleton]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_UT_split_compile_val : consts.DW_UT_split_compile.val = 5 := by
  simp [consts.DW_UT_split_compile]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_UT_split_type_val : consts.DW_UT_split_type.val = 6 := by
  simp [consts.DW_UT_split_type]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DW_UT_type_val : consts.DW_UT_type.val = 2 := by
  simp [consts.DW_UT_type]

end ldb_core.ldb_dwarf
