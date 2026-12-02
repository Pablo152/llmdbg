/-
Proofs about the Aeneas translation of `core/ldb-inflate/src/huffman.rs`
(namespace `ldb_core.ldb_inflate.huffman`).

L1: every public function is total for all arguments, and every function that takes the
table as `&mut [u32]` returns it with its length unchanged (Aeneas returns the updated slice
next to the result; `t.length = table.length` is the formal "writes stay inside the table").
The private helpers carry explicit preconditions, discharged at their only call site
(`build`):

* `first_index`: every count is at most 288 (so the running sums fit in `u16`);
* `fill_codes`: `root ≤ 10` and `maxlen ≤ 15` (so the shifts are in range).
-/
import Proofs.LdbInflate.Bits

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_inflate.huffman

@[simp, scalar_tac_simps, grind =, agrind =] theorem MAX_BITS_val : MAX_BITS.val = 15 := by
  simp [MAX_BITS]
@[simp, scalar_tac_simps, grind =, agrind =] theorem MAX_SYMBOLS_val : MAX_SYMBOLS.val = 288 := by
  simp [MAX_SYMBOLS]
@[simp, scalar_tac_simps, grind =, agrind =] theorem LIT_ROOT_val : LIT_ROOT.val = 10 := by
  simp [LIT_ROOT]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DIST_ROOT_val : DIST_ROOT.val = 8 := by
  simp [DIST_ROOT]
@[simp, scalar_tac_simps, grind =, agrind =] theorem CL_ROOT_val : CL_ROOT.val = 7 := by
  simp [CL_ROOT]
@[simp, scalar_tac_simps, grind =, agrind =] theorem LIT_TABLE_LEN_val : LIT_TABLE_LEN.val = 5632 := by
  simp [LIT_TABLE_LEN]
@[simp, scalar_tac_simps, grind =, agrind =] theorem DIST_TABLE_LEN_val :
    DIST_TABLE_LEN.val = 2304 := by
  simp [DIST_TABLE_LEN]
@[simp, scalar_tac_simps, grind =, agrind =] theorem CL_TABLE_LEN_val : CL_TABLE_LEN.val = 128 := by
  simp [CL_TABLE_LEN]
@[simp, scalar_tac_simps, grind =, agrind =] theorem EMPTY_val : EMPTY.val = 0 := by simp [EMPTY]
@[simp, scalar_tac_simps, grind =, agrind =] theorem SYMBOL_val : SYMBOL.val = 1 := by simp [SYMBOL]
@[simp, scalar_tac_simps, grind =, agrind =] theorem LINK_val : LINK.val = 2 := by simp [LINK]

/-! ### Entries -/

@[step] theorem entry.spec (kind nbits value : Std.U32) :
    entry kind nbits value ⦃ (_ : Std.U32) => True ⦄ := by
  unfold entry; step*

@[step] theorem entry_kind.spec (e : Std.U32) :
    entry_kind e ⦃ (_ : Std.U32) => True ⦄ := by
  unfold entry_kind; step*

@[step] theorem entry_bits.spec (e : Std.U32) :
    entry_bits e ⦃ (x : Std.U32) => x.val ≤ 255 ⦄ := by
  unfold entry_bits; step*

@[step] theorem entry_value.spec (e : Std.U32) :
    entry_value e ⦃ (x : Std.U32) => x.val ≤ 65535 ⦄ := by
  unfold entry_value; step*

/-! ### `count_lengths` -/

/-- Every count is at most `n`. -/
def CountsLe (counts : Array Std.U16 16#usize) (n : Nat) : Prop :=
  ∀ j, j < 16 → (counts.val[j]!).val ≤ n

theorem count_lengths_loop.body.spec (lens : Slice Std.U8) (counts : Array Std.U16 16#usize)
    (i : Std.Usize) (hl : lens.length ≤ 288) (hi : i.val ≤ lens.length)
    (hc : CountsLe counts i.val) :
    count_lengths_loop.body lens counts i ⦃ r =>
      match r with
      | .done (.Ok c) => CountsLe c lens.length
      | .done (.Err _) => True
      | .cont (c, i') => (i'.val ≤ lens.length ∧ CountsLe c i'.val) ∧
          lens.length - i'.val < lens.length - i.val ⦄ := by
  unfold count_lengths_loop.body
  step*
  · have h := hc l.val (by scalar_tac)
    rw [i4_post, list_getElem_eq_getElem!]
    scalar_tac
  · have h := hc l.val (by scalar_tac)
    rw [← list_getElem_eq_getElem! _ _ (by scalar_tac), ← i4_post] at h
    refine ⟨by scalar_tac, ?_, by scalar_tac⟩
    intro j hj
    rw [a_post, Array.set_val_eq, list_getElem!_set _ _ _ _ (by scalar_tac)]
    split
    · scalar_tac
    · have := hc j hj; scalar_tac

/-- **`count_lengths`** is total; on success there are at most 288 lengths and every count
is at most their number. -/
@[step]
theorem count_lengths.spec (lens : Slice Std.U8) :
    count_lengths lens ⦃ (r : core.result.Result (Array Std.U16 16#usize) Error) =>
      match r with
      | .Ok c => lens.length ≤ 288 ∧ CountsLe c lens.length
      | .Err _ => True ⦄ := by
  unfold count_lengths count_lengths_loop
  step*
  have hl : lens.length ≤ 288 := by scalar_tac
  apply loop.spec_decr_nat
    (fun x : Array Std.U16 16#usize × Std.Usize => lens.length - x.2.val)
    (fun x => x.2.val ≤ lens.length ∧ CountsLe x.1 x.2.val)
  · intro x hx
    apply WP.spec_mono (count_lengths_loop.body.spec lens x.1 x.2 hl hx.1 hx.2)
    rintro (⟨c, i'⟩ | (_ | _)) h <;> simp_all
  · refine ⟨by simp, ?_⟩
    intro j hj
    simp only
    rw [array_repeat_getElem! 16#usize 0#u16 j (by simpa using hj)]
    simp

/-! ### `kraft` -/

theorem kraft_loop.body.spec (counts : Array Std.U16 16#usize) (left maxlen : Std.U32)
    (l : Std.Usize) (h1 : 1 ≤ l.val) (h2 : l.val ≤ 16) (hl : left.val ≤ 2^(l.val - 1))
    (hm : maxlen.val ≤ 15) :
    kraft_loop.body counts left maxlen l ⦃ r =>
      match r with
      | .done (.Ok (_, m)) => m.val ≤ 15
      | .done (.Err _) => True
      | .cont (left', maxlen', l') =>
          (1 ≤ l'.val ∧ l'.val ≤ 16 ∧ left'.val ≤ 2^(l'.val - 1) ∧ maxlen'.val ≤ 15) ∧
          16 - l'.val < 16 - l.val ⦄ := by
  unfold kraft_loop.body
  step*
  all_goals have hl15 : l.val ≤ 15 := by scalar_tac
  · have : 2^(l.val - 1) ≤ 2^14 := Nat.pow_le_pow_right (by decide) (by omega)
    scalar_tac
  · have hp : 2^(l.val - 1) * 2 = 2^l.val := by
      rw [← Nat.pow_succ]; congr 1; omega
    simp only [ite_bind, bind_ok]
    split
    · step*
      refine ⟨by scalar_tac, by scalar_tac, ?_, ?_, by scalar_tac⟩
      · rw [show l1.val - 1 = l.val by scalar_tac, ← hp]; scalar_tac
      · rw [cast_val_of_lt _ _ (by simp; omega)]; omega
    · step*
      refine ⟨by scalar_tac, by scalar_tac, ?_, hm, by scalar_tac⟩
      rw [show l1.val - 1 = l.val by scalar_tac, ← hp]; scalar_tac

/-- **`kraft`** is total; the longest length it reports is at most 15. -/
@[step]
theorem kraft.spec (counts : Array Std.U16 16#usize) :
    kraft counts ⦃ (r : core.result.Result (Std.U32 × Std.U32) Error) =>
      match r with
      | .Ok (_, m) => m.val ≤ 15
      | .Err _ => True ⦄ := by
  unfold kraft kraft_loop
  apply loop.spec_decr_nat
    (fun x : Std.U32 × Std.U32 × Std.Usize => 16 - x.2.2.val)
    (fun x => 1 ≤ x.2.2.val ∧ x.2.2.val ≤ 16 ∧ x.1.val ≤ 2^(x.2.2.val - 1) ∧ x.2.1.val ≤ 15)
  · rintro ⟨left, maxlen, l⟩ ⟨h1, h2, h3, h4⟩
    apply WP.spec_mono (kraft_loop.body.spec counts left maxlen l h1 h2 h3 h4)
    rintro (⟨_, _, _⟩ | (⟨_, _⟩ | _)) h <;> simp_all
  · simp

/-! ### `first_index` -/

theorem first_index_loop.body.spec (counts offs : Array Std.U16 16#usize) (l : Std.Usize)
    (hc : CountsLe counts 288) (h1 : 1 ≤ l.val) (h2 : l.val ≤ 15)
    (ho : (offs.val[l.val]!).val ≤ 288 * l.val) :
    first_index_loop.body counts offs l ⦃ r =>
      match r with
      | .done _ => True
      | .cont (offs', l') => (1 ≤ l'.val ∧ l'.val ≤ 15 ∧ (offs'.val[l'.val]!).val ≤ 288 * l'.val) ∧
          15 - l'.val < 15 - l.val ⦄ := by
  unfold first_index_loop.body
  step*
  all_goals
    have hcl := hc l.val (by scalar_tac)
    rw [← list_getElem_eq_getElem! _ _ (by scalar_tac)] at hcl ho
    have : 288 * l.val ≤ 288 * 15 := Nat.mul_le_mul_left _ h2
  · rw [i_post, i1_post]; scalar_tac
  · refine ⟨by scalar_tac, by scalar_tac, ?_, by scalar_tac⟩
    rw [a_post, Array.set_val_eq, list_getElem!_set _ _ _ _ (by scalar_tac)]
    simp only [↓reduceIte]
    rw [i_post, i1_post] at i2_post
    scalar_tac

/-- **`first_index`** is total when every count is at most 288 (as `count_lengths`
guarantees). -/
@[step]
theorem first_index.spec (counts : Array Std.U16 16#usize) (hc : CountsLe counts 288) :
    first_index counts ⦃ (_ : Array Std.U16 16#usize) => True ⦄ := by
  unfold first_index first_index_loop
  apply loop.spec_decr_nat
    (fun x : Array Std.U16 16#usize × Std.Usize => 15 - x.2.val)
    (fun x => 1 ≤ x.2.val ∧ x.2.val ≤ 15 ∧ (x.1.val[x.2.val]!).val ≤ 288 * x.2.val)
  · rintro ⟨offs, l⟩ ⟨h1, h2, h3⟩
    apply WP.spec_mono (first_index_loop.body.spec counts offs l hc h1 h2 h3)
    rintro (⟨_, _⟩ | _) h <;> simp_all
  · refine ⟨by simp, by simp, ?_⟩
    simp only
    rw [array_repeat_getElem! 16#usize 0#u16 _ (by simp)]
    simp

/-! ### `sort_symbols` -/

theorem sort_symbols_loop.body.spec (lens : Slice Std.U8) (sorted : Array Std.U16 288#usize)
    (next : Array Std.U16 16#usize) (s : Std.Usize) (hs : s.val ≤ lens.length) :
    sort_symbols_loop.body lens sorted next s ⦃ r =>
      match r with
      | .done _ => True
      | .cont (_, _, s') => s'.val ≤ lens.length ∧ lens.length - s'.val < lens.length - s.val ⦄ := by
  unfold sort_symbols_loop.body
  step*

/-- **`sort_symbols`** is total. -/
@[step]
theorem sort_symbols.spec (lens : Slice Std.U8) (offs : Array Std.U16 16#usize) :
    sort_symbols lens offs ⦃ (_ : core.result.Result (Array Std.U16 288#usize) Error) =>
      True ⦄ := by
  unfold sort_symbols sort_symbols_loop
  apply loop.spec_decr_nat
    (fun x : Array Std.U16 288#usize × Array Std.U16 16#usize × Std.Usize =>
      lens.length - x.2.2.val)
    (fun x => x.2.2.val ≤ lens.length)
  · rintro ⟨sorted, next, s⟩ h
    apply WP.spec_mono (sort_symbols_loop.body.spec lens sorted next s h)
    rintro (⟨_, _, _⟩ | _) h <;> simp_all
  · simp

/-! ### `reverse_bits` -/

theorem reverse_bits_loop.body.spec (len r c i : Std.U32) (hi : i.val ≤ len.val)
    (hr : r.val < 2^i.val) :
    reverse_bits_loop.body len r c i ⦃ x =>
      match x with
      | .done y => y.val < 2^len.val
      | .cont (r', _, i') => (i'.val ≤ len.val ∧ r'.val < 2^i'.val) ∧
          len.val - i'.val < len.val - i.val ⦄ := by
  unfold reverse_bits_loop.body
  step*
  refine ⟨by scalar_tac, ?_, by scalar_tac⟩
  rw [r1_post, UScalar.val_or, i3_post]
  apply Nat.or_lt_two_pow
  · rw [i1_post, Nat.shiftLeft_eq, Nat.pow_succ]
    exact lt_of_le_of_lt (Nat.mod_le _ _) (by omega)
  · rw [i2_post, UScalar.val_and]
    exact lt_of_le_of_lt Nat.and_le_right (by simp)

/-- **`reverse_bits`** is total, and the result has at most `len` bits. -/
@[step]
theorem reverse_bits.spec (code len : Std.U32) :
    reverse_bits code len ⦃ (x : Std.U32) => x.val < 2^len.val ⦄ := by
  unfold reverse_bits reverse_bits_loop
  apply loop.spec_decr_nat
    (fun x : Std.U32 × Std.U32 × Std.U32 => len.val - x.2.2.val)
    (fun x => x.2.2.val ≤ len.val ∧ x.1.val < 2^x.2.2.val)
  · rintro ⟨r, c, i⟩ ⟨h1, h2⟩
    apply WP.spec_mono (reverse_bits_loop.body.spec len r c i h1 h2)
    rintro (⟨_, _, _⟩ | _) h <;> simp_all
  · simp

/-! ### `fill` and `clear` -/

theorem fill_loop.body.spec (step «end» : Std.Usize) (e : Std.U32) (table : Slice Std.U32)
    (i : Std.Usize) (T : Nat) (ht : table.length = T) (he : «end».val ≤ T)
    (hs : 0 < step.val) :
    fill_loop.body step «end» e table i ⦃ r =>
      match r with
      | .done t => t.length = T
      | .cont (t, i') => t.length = T ∧ «end».val - i'.val < «end».val - i.val ⦄ := by
  unfold fill_loop.body
  step*
  all_goals rw [index_mut_back_post, Slice.set_length]; scalar_tac

@[step]
theorem fill_loop.spec (table : Slice Std.U32) (step «end» : Std.Usize) (e : Std.U32)
    (i : Std.Usize) (he : «end».val ≤ table.length) (hs : 0 < step.val) :
    fill_loop table step «end» e i ⦃ (t : Slice Std.U32) => t.length = table.length ⦄ := by
  unfold fill_loop
  apply loop.spec_decr_nat
    (fun x : Slice Std.U32 × Std.Usize => «end».val - x.2.val)
    (fun x => x.1.length = table.length)
  · rintro ⟨t, i⟩ h
    apply WP.spec_mono (fill_loop.body.spec step «end» e t i table.length h he hs)
    rintro (⟨_, _⟩ | _) h <;> simp_all
  · simp

/-- **`fill`** is total and keeps the table's length. -/
@[step]
theorem fill.spec (table : Slice Std.U32) (start step «end» : Std.Usize) (e : Std.U32) :
    fill table start step «end» e ⦃ (_ : core.result.Result Unit Error) (t : Slice Std.U32) =>
      t.length = table.length ⦄ := by
  unfold fill
  step*

/-- **`clear`** is total and keeps the table's length. -/
@[step]
theorem clear.spec (table : Slice Std.U32) (n : Std.Usize) :
    clear table n ⦃ (_ : core.result.Result Unit Error) (t : Slice Std.U32) =>
      t.length = table.length ⦄ := by
  unfold clear
  step*

/-! ### `fill_codes` -/

/-- A subtable index `rev >> root` of a codeword of length `l` (`root < l ≤ maxlen`) is below
the subtable size `2^(maxlen - root)`. -/
theorem sub_index_lt (rev l root maxlen sub_bits : Nat) (hrev : rev < 2^l) (hrl : root < l)
    (hlm : l ≤ maxlen) (hsb : root < maxlen → sub_bits = maxlen - root) :
    rev >>> root < 2^sub_bits := by
  have h := shiftRight_lt_two_pow rev l root hrev (by omega)
  rw [hsb (by omega)]
  exact lt_of_lt_of_le h (Nat.pow_le_pow_right (by decide) (by omega))

/-- Loop invariant of `fill_codes`: the table keeps its length `T`, and once a subtable has
been opened (`prefix < root_size`) it lies inside the table. -/
def FillInv (T : Nat) (root_size sub_size : Std.Usize) (table : Slice Std.U32)
    («prefix» sub_off : Std.Usize) : Prop :=
  table.length = T ∧ («prefix».val < root_size.val → sub_off.val + sub_size.val ≤ T)

-- `scalar_tac` on the subtable bounds runs in a context of about 60 hypotheses.
set_option maxHeartbeats 1000000 in
theorem fill_codes_loop.body.spec (lens : Slice Std.U8) (sorted : Array Std.U16 288#usize)
    (count : Std.Usize) (root maxlen sub_bits : Std.U32) (root_size sub_size : Std.Usize)
    (table : Slice Std.U32) (k : Std.Usize) (code len : Std.U32)
    («prefix» sub_off next_free : Std.Usize) (T : Nat)
    (hroot : root.val ≤ 10) (hmax : maxlen.val ≤ 15) (hrs : root_size.val = 2^root.val)
    (hss : sub_size.val = 2^sub_bits.val) (hsb : root.val < maxlen.val → sub_bits.val = maxlen.val - root.val)
    (hinv : FillInv T root_size sub_size table «prefix» sub_off) :
    fill_codes_loop.body lens sorted count root maxlen sub_bits root_size sub_size table k code
      len «prefix» sub_off next_free ⦃ r =>
      match r with
      | .done (_, t) => t.length = T
      | .cont (t, k', _, _, p', so', _) => FillInv T root_size sub_size t p' so' ∧
          count.val - k'.val < count.val - k.val ⦄ := by
  obtain ⟨hT, hsub⟩ := hinv
  have hnb := numBits_ge_32
  have hTm : T ≤ Usize.max := hT ▸ Slice.length_ineq table
  have hUm := usize_max_ge
  have hrs2 : root_size.val ≤ 1024 := by
    rw [hrs]; exact le_trans (Nat.pow_le_pow_right (by decide) hroot) (by decide)
  have hrs1 : 1 ≤ root_size.val := by rw [hrs]; exact Nat.one_le_two_pow
  unfold fill_codes_loop.body
  step*
  all_goals
    have hl : l.val ≤ 15 := by scalar_tac
    have hlm : l.val ≤ maxlen.val := by scalar_tac
  all_goals have hrev : rev.val < 2^l.val := by rw [rev_post, U32.cast_Usize_val_eq]; exact i5_post
  all_goals try have hpi : p.val ≤ i7.val := by rw [p_post, UScalar.val_and]; exact Nat.and_le_right
  · exact ⟨⟨by rw [r_post, hT], hsub⟩, by scalar_tac⟩
  · scalar_tac
  · have hx : i14.val < sub_size.val := by
      rw [i14_post, hss]
      exact sub_index_lt rev.val l.val root.val maxlen.val sub_bits.val hrev (by scalar_tac) hlm hsb
    have h10 : next_free.val + sub_size.val ≤ T := by scalar_tac
    omega
  · have h10 : next_free.val + sub_size.val ≤ T := by scalar_tac
    refine ⟨⟨by rw [r1_post, r_post, hT], fun _ => by omega⟩, by scalar_tac⟩
  · have hx : i8.val < sub_size.val := by
      rw [i8_post, hss]
      exact sub_index_lt rev.val l.val root.val maxlen.val sub_bits.val hrev (by scalar_tac) hlm hsb
    have hp : «prefix».val < root_size.val := by scalar_tac
    have := hsub hp
    omega
  · have hp : «prefix».val < root_size.val := by scalar_tac
    have := hsub hp
    omega
  · exact ⟨⟨by rw [r_post, hT], hsub⟩, by scalar_tac⟩

@[step]
theorem fill_codes_loop.spec (lens : Slice Std.U8) (sorted : Array Std.U16 288#usize)
    (count : Std.Usize) (table : Slice Std.U32) (root maxlen sub_bits : Std.U32)
    (root_size sub_size : Std.Usize) (k : Std.Usize) (code len : Std.U32)
    («prefix» sub_off next_free : Std.Usize)
    (hroot : root.val ≤ 10) (hmax : maxlen.val ≤ 15) (hrs : root_size.val = 2^root.val)
    (hss : sub_size.val = 2^sub_bits.val)
    (hsb : root.val < maxlen.val → sub_bits.val = maxlen.val - root.val)
    (hinv : FillInv table.length root_size sub_size table «prefix» sub_off) :
    fill_codes_loop lens sorted count table root maxlen sub_bits root_size sub_size k code len
      «prefix» sub_off next_free ⦃ (_ : core.result.Result Unit Error) (t : Slice Std.U32) =>
      t.length = table.length ⦄ := by
  unfold fill_codes_loop
  apply loop.spec_decr_nat
    (fun x : Slice Std.U32 × Std.Usize × Std.U32 × Std.U32 × Std.Usize × Std.Usize × Std.Usize =>
      count.val - x.2.1.val)
    (fun x => FillInv table.length root_size sub_size x.1 x.2.2.2.2.1 x.2.2.2.2.2.1)
  · rintro ⟨t, k, code, len, pf, so, nf⟩ h
    apply WP.spec_mono (fill_codes_loop.body.spec lens sorted count root maxlen sub_bits root_size
      sub_size t k code len pf so nf table.length hroot hmax hrs hss hsb h)
    rintro (⟨_, _, _, _, _, _, _⟩ | ⟨_, _⟩) h <;> simp_all
  · exact hinv

/-- **`fill_codes`** is total when `root ≤ 10` and `maxlen ≤ 15` (as in `build`), and keeps
the table's length. -/
@[step]
theorem fill_codes.spec (lens : Slice Std.U8) (sorted : Array Std.U16 288#usize)
    (count : Std.Usize) (table : Slice Std.U32) (root maxlen : Std.U32)
    (hroot : root.val ≤ 10) (hmax : maxlen.val ≤ 15) :
    fill_codes lens sorted count table root maxlen
      ⦃ (_ : core.result.Result Unit Error) (t : Slice Std.U32) => t.length = table.length ⦄ := by
  have hnb := numBits_ge_32
  unfold fill_codes
  simp only [ite_bind]
  split
  all_goals
    step*
    · rw [root_size_post]; exact one_shl_usize _ (by omega)
    · rw [sub_size_post]; exact one_shl_usize _ (by scalar_tac)
    · exact ⟨rfl, fun h => absurd h (lt_irrefl _)⟩

/-! ### `build` and `decode` -/

theorem CountsLe.mono {c : Array Std.U16 16#usize} {m n : Nat} (h : CountsLe c m) (hmn : m ≤ n) :
    CountsLe c n := fun j hj => le_trans (h j hj) hmn

/-- **`build`** is total for all arguments and keeps the table's length: whatever the code
lengths, it never writes outside `table`. -/
@[step]
theorem build.spec (lens : Slice Std.U8) (table : Slice Std.U32) (root : Std.U32)
    (allow_incomplete : Bool) :
    build lens table root allow_incomplete
      ⦃ (_ : core.result.Result Unit Error) (t : Slice Std.U32) => t.length = table.length ⦄ := by
  have hnb := numBits_ge_32
  unfold build
  step*
  obtain ⟨left, maxlen⟩ := val1
  have e := ok_of_branch cf_post ‹_›
  have e1 := ok_of_branch cf1_post ‹_›
  simp only [e] at r_post
  simp only [e1] at r1_post
  obtain ⟨hl288, hcl⟩ := r_post
  have hc288 := hcl.mono hl288
  have h0 : (val.val[0]!).val ≤ lens.length := hcl 0 (by decide)
  rw [← list_getElem_eq_getElem! _ _ (by simp)] at h0
  step*

/-- **`decode`** is total for all arguments (any table, any root); on success the bit
position does not move backwards and stays inside the input. -/
@[step]
theorem decode.spec (input : Slice Std.U8) (pos : Std.Usize) (table : Slice Std.U32)
    (root : Std.U32) :
    decode input pos table root ⦃ (r : core.result.Result (Std.U32 × Std.Usize) Error) =>
      match r with
      | .Ok (_, q) => pos.val ≤ q.val ∧ q.val ≤ input.length * 8
      | .Err _ => True ⦄ := by
  have hnb := numBits_ge_32
  unfold decode
  step* by agrind

end ldb_core.ldb_inflate.huffman
