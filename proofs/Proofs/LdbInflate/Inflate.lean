/-
Proofs about the Aeneas translation of `core/ldb-inflate/src/inflate.rs`
(namespace `ldb_core.ldb_inflate.inflate`).

L1: every public function is total for all arguments, and every function that takes `out`
(or the tables `lit`/`dist`) as `&mut [_]` returns it with its length unchanged: the decoder
never grows or shrinks the caller's buffer, which is the formal content of "never writes
outside the buffer" (every write goes through `Slice.update`, whose bounds the proofs check).

Termination measures:

* `blocks`: `8 * input.length - p`. Each pass reads the 3-bit block header with `get`, which
  succeeds only if those bits exist (so `p < 8 * input.length`), and every block decoder returns
  a position at or after the one it started from (`pos ≤ p` in all the specs below).
* `codes`: `out.length - q`. Each pass writes a literal (`q + 1`, only if `q < out.length`) or a
  match of length `LEN_BASE[li] + extra ≥ 3` that fits in `out`, or returns.
* `code_lens`: `n - i`; each pass sets one length or a run of at least 3.
* the copy loops: their counters, against `n`/`end`.

Private helpers and their preconditions: `copy_match` needs `o + len` not to overflow (its
caller checks `o + len ≤ out.length`). `copy_bytes` and `repeat_len` need none: their loop
conditions already keep every index in range.
-/
import Proofs.LdbInflate.Huffman
import Proofs.LdbBytes.Read

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_inflate.inflate

@[simp, scalar_tac_simps, grind =, agrind =] theorem MAX_LIT_CODES_val : MAX_LIT_CODES.val = 286 := by
  simp [MAX_LIT_CODES]
@[simp, scalar_tac_simps, grind =, agrind =] theorem MAX_DIST_CODES_val : MAX_DIST_CODES.val = 30 := by
  simp [MAX_DIST_CODES]
@[simp, scalar_tac_simps, grind =, agrind =] theorem LENS_LEN_val : LENS_LEN.val = 320 := by
  simp [LENS_LEN]

theorem LEN_BASE_bound : ∀ x ∈ LEN_BASE.val, 3 ≤ x.val ∧ x.val ≤ 258 := by
  simp [LEN_BASE]
theorem LEN_EXTRA_bound : ∀ x ∈ LEN_EXTRA.val, x.val ≤ 5 := by
  simp [LEN_EXTRA]
theorem DIST_BASE_bound : ∀ x ∈ DIST_BASE.val, x.val ≤ 24577 := by
  simp [DIST_BASE]
theorem DIST_EXTRA_bound : ∀ x ∈ DIST_EXTRA.val, x.val ≤ 13 := by
  simp [DIST_EXTRA]
theorem CL_ORDER_bound : ∀ x ∈ CL_ORDER.val, x.val ≤ 18 := by
  simp [CL_ORDER]

/-! ### Byte copies -/

theorem copy_bytes_loop.body.spec (src : Slice Std.U8) (s d n : Std.Usize) (dst : Slice Std.U8)
    (i : Std.Usize) (D : Nat) (hD : dst.length = D)
    (hi : i.val = 0 ∨ (s.val + i.val ≤ src.length ∧ d.val + i.val ≤ D)) :
    copy_bytes_loop.body src s d n dst i ⦃ r =>
      match r with
      | .done t => t.length = D
      | .cont (t, i') => (t.length = D ∧
          (i'.val = 0 ∨ (s.val + i'.val ≤ src.length ∧ d.val + i'.val ≤ D))) ∧
          n.val - i'.val < n.val - i.val ⦄ := by
  unfold copy_bytes_loop.body
  step*
  refine ⟨by rw [s1_post, Slice.set_length]; exact hD, Or.inr ⟨by scalar_tac, by scalar_tac⟩,
    by scalar_tac⟩

/-- **`copy_bytes`** is total for all arguments (no precondition: the loop stops at the end
of either slice) and keeps `dst`'s length. -/
@[step]
theorem copy_bytes.spec (src : Slice Std.U8) (s : Std.Usize) (dst : Slice Std.U8)
    (d n : Std.Usize) :
    copy_bytes src s dst d n ⦃ (t : Slice Std.U8) => t.length = dst.length ⦄ := by
  unfold copy_bytes copy_bytes_loop
  apply loop.spec_decr_nat (fun x : Slice Std.U8 × Std.Usize => n.val - x.2.val)
    (fun x => x.1.length = dst.length ∧
      (x.2.val = 0 ∨ (s.val + x.2.val ≤ src.length ∧ d.val + x.2.val ≤ dst.length)))
  · rintro ⟨t, i⟩ ⟨h1, h2⟩
    apply WP.spec_mono (copy_bytes_loop.body.spec src s d n t i dst.length h1 h2)
    rintro (⟨_, _⟩ | _) h <;> simp_all
  · simp

theorem copy_match_loop.body.spec (dist «end» : Std.Usize) (out : Slice Std.U8) (i : Std.Usize)
    (N : Nat) (hN : out.length = N) :
    copy_match_loop.body dist «end» out i ⦃ r =>
      match r with
      | .done t => t.length = N
      | .cont (t, i') => t.length = N ∧ «end».val - i'.val < «end».val - i.val ⦄ := by
  unfold copy_match_loop.body
  step*

/-- **`copy_match`** is total if `o + len` does not overflow (its caller has checked
`o + len ≤ out.length`), and keeps `out`'s length. -/
@[step]
theorem copy_match.spec (out : Slice Std.U8) (o dist len : Std.Usize)
    (h : o.val + len.val ≤ Usize.max) :
    copy_match out o dist len ⦃ (t : Slice Std.U8) => t.length = out.length ⦄ := by
  unfold copy_match copy_match_loop
  step*
  apply loop.spec_decr_nat (fun x : Slice Std.U8 × Std.Usize => «end».val - x.2.val)
    (fun x => x.1.length = out.length)
  · rintro ⟨t, i⟩ h1
    apply WP.spec_mono (copy_match_loop.body.spec dist «end» t i out.length h1)
    rintro (⟨_, _⟩ | _) h <;> simp_all
  · rfl

/-! ### Code lengths -/

theorem repeat_len_loop.body.spec (i n : Std.Usize) (v : Std.U8) (lens : Array Std.U8 320#usize)
    (k : Std.Usize) (hk : k.val = 0 ∨ i.val + k.val ≤ 320) :
    repeat_len_loop.body i n v lens k ⦃ r =>
      match r with
      | .done _ => True
      | .cont (_, k') => (k'.val = 0 ∨ i.val + k'.val ≤ 320) ∧ n.val - k'.val < n.val - k.val ⦄ := by
  unfold repeat_len_loop.body
  step*
  exact ⟨Or.inr (by scalar_tac), by scalar_tac⟩

/-- **`repeat_len`** is total for all arguments (the loop also stops at the end of `lens`). -/
@[step]
theorem repeat_len.spec (lens : Array Std.U8 320#usize) (i n : Std.Usize) (v : Std.U8) :
    repeat_len lens i n v ⦃ (_ : Array Std.U8 320#usize) => True ⦄ := by
  unfold repeat_len repeat_len_loop
  apply loop.spec_decr_nat (fun x : Array Std.U8 320#usize × Std.Usize => n.val - x.2.val)
    (fun x => x.2.val = 0 ∨ i.val + x.2.val ≤ 320)
  · rintro ⟨a, k⟩ h
    apply WP.spec_mono (repeat_len_loop.body.spec i n v a k h)
    rintro (⟨_, _⟩ | _) h <;> simp_all
  · simp

@[step] theorem fixed_lit_len.spec (s : Std.Usize) :
    fixed_lit_len s ⦃ (_ : Std.U8) => True ⦄ := by
  unfold fixed_lit_len; step*

/-- **`fixed_lit_lens`** is total. -/
@[step]
theorem fixed_lit_lens.spec : fixed_lit_lens ⦃ (_ : Array Std.U8 288#usize) => True ⦄ := by
  unfold fixed_lit_lens fixed_lit_lens_loop
  apply loop.spec_decr_nat (fun x : Array Std.U8 288#usize × Std.Usize => 288 - x.2.val)
    (fun x => x.2.val ≤ 288)
  · rintro ⟨a, s⟩ h
    unfold fixed_lit_lens_loop.body
    step*
  · simp

/-- **`fixed_tables`** is total and keeps both tables' lengths. -/
@[step]
theorem fixed_tables.spec (lit dist : Slice Std.U32) :
    fixed_tables lit dist ⦃ (_ : core.result.Result Unit Error) (l d : Slice Std.U32) =>
      l.length = lit.length ∧ d.length = dist.length ⦄ := by
  unfold fixed_tables
  step*

theorem cl_lens_loop.body.spec (input : Slice Std.U8) (hclen : Std.Usize)
    (lens : Array Std.U8 19#usize) (pos p i : Std.Usize) (hp : pos.val ≤ p.val) :
    cl_lens_loop.body input hclen lens p i ⦃ r =>
      match r with
      | .done (.Ok (_, q)) => pos.val ≤ q.val
      | .done (.Err _) => True
      | .cont (_, p', i') => pos.val ≤ p'.val ∧ hclen.val - i'.val < hclen.val - i.val ⦄ := by
  unfold cl_lens_loop.body
  step*
  obtain ⟨v, p1⟩ := val
  have e := ok_of_branch cf_post ‹_›
  simp only [e] at r_post
  step*
  have := CL_ORDER_bound i1 (by rw [i1_post]; exact List.getElem_mem _)
  · rw [i2_post, U8.cast_Usize_val_eq]; simp; omega

/-- **`cl_lens`** is total; the position does not move backwards. -/
@[step]
theorem cl_lens.spec (input : Slice Std.U8) (pos hclen : Std.Usize) :
    cl_lens input pos hclen ⦃ (r : core.result.Result (Array Std.U8 19#usize × Std.Usize) Error) =>
      match r with
      | .Ok (_, q) => pos.val ≤ q.val
      | .Err _ => True ⦄ := by
  unfold cl_lens cl_lens_loop
  apply loop.spec_decr_nat
    (fun x : Array Std.U8 19#usize × Std.Usize × Std.Usize => hclen.val - x.2.2.val)
    (fun x => pos.val ≤ x.2.1.val)
  · rintro ⟨a, p, i⟩ h
    apply WP.spec_mono (cl_lens_loop.body.spec input hclen a pos p i h)
    rintro (⟨_, _, _⟩ | (⟨_, _⟩ | _)) h <;> simp_all
  · simp

theorem code_lens_loop.body.spec (input : Slice Std.U8) (cl : Slice Std.U32) (n : Std.Usize)
    (lens : Array Std.U8 320#usize) (pos p i : Std.Usize) (hp : pos.val ≤ p.val) :
    code_lens_loop.body input cl n lens p i ⦃ r =>
      match r with
      | .done (.Ok (_, q)) => pos.val ≤ q.val
      | .done (.Err _) => True
      | .cont (_, p', i') => pos.val ≤ p'.val ∧ n.val - i'.val < n.val - i.val ⦄ := by
  unfold code_lens_loop.body
  step*
  obtain ⟨sym, p1⟩ := val
  have e := ok_of_branch cf_post ‹_›
  simp only [e] at r_post
  simp only [ite_bind, bind_ok]
  step*
  all_goals
    obtain ⟨r2, p2⟩ := val1
    have e1 := ok_of_branch cf1_post ‹_›
    simp only [e1] at r1_post
    step*
  all_goals
    have hc : 3 ≤ count.val := by rw [count_post, U32.cast_Usize_val_eq]; scalar_tac
    exact ⟨by scalar_tac, by scalar_tac⟩

/-- **`code_lens`** is total for all arguments (`n` too: lengths past the 320-entry array are
rejected); the position does not move backwards. -/
@[step]
theorem code_lens.spec (input : Slice Std.U8) (pos : Std.Usize) (cl : Slice Std.U32)
    (n : Std.Usize) :
    code_lens input pos cl n
      ⦃ (r : core.result.Result (Array Std.U8 320#usize × Std.Usize) Error) =>
      match r with
      | .Ok (_, q) => pos.val ≤ q.val
      | .Err _ => True ⦄ := by
  unfold code_lens code_lens_loop
  apply loop.spec_decr_nat
    (fun x : Array Std.U8 320#usize × Std.Usize × Std.Usize => n.val - x.2.2.val)
    (fun x => pos.val ≤ x.2.1.val)
  · rintro ⟨a, p, i⟩ h
    apply WP.spec_mono (code_lens_loop.body.spec input cl n a pos p i h)
    rintro (⟨_, _, _⟩ | (⟨_, _⟩ | _)) h <;> simp_all
  · simp

/-- **`dynamic_tables`** is total for all arguments and keeps both tables' lengths; the
position does not move backwards. -/
@[step]
theorem dynamic_tables.spec (input : Slice Std.U8) (pos : Std.Usize) (lit dist : Slice Std.U32) :
    dynamic_tables input pos lit dist ⦃ (r : core.result.Result Std.Usize Error)
      (l d : Slice Std.U32) =>
      (match r with
       | .Ok q => pos.val ≤ q.val
       | .Err _ => True) ∧ l.length = lit.length ∧ d.length = dist.length ⦄ := by
  unfold dynamic_tables
  step*
  obtain ⟨hlit, p1⟩ := val
  have e := ok_of_branch cf_post ‹_›
  simp only [e] at r_post
  step*
  obtain ⟨hdist, p2⟩ := val1
  have e1 := ok_of_branch cf1_post ‹_›
  simp only [e1] at r1_post
  step*
  obtain ⟨hclen, p3⟩ := val2
  have e2 := ok_of_branch cf2_post ‹_›
  simp only [e2] at r2_post
  step*
  obtain ⟨cls, p4⟩ := val3
  have e3 := ok_of_branch cf3_post ‹_›
  simp only [e3] at r3_post
  step*
  obtain ⟨lens, p5⟩ := val4
  have e5 := ok_of_branch cf5_post ‹_›
  simp only [e5] at r5_post
  step*

/-! ### Blocks -/

/-- **`stored`** is total for all arguments and keeps `out`'s length. On success the
position moves forward and the output position stays inside `out`. -/
@[step]
theorem stored.spec (input : Slice Std.U8) (pos : Std.Usize) (out : Slice Std.U8) (o : Std.Usize) :
    stored input pos out o ⦃ (r : core.result.Result (Std.Usize × Std.Usize) Error)
      (t : Slice Std.U8) =>
      (match r with
       | .Ok (p, q) => pos.val ≤ p.val ∧ o.val ≤ q.val ∧ q.val ≤ out.length
       | .Err _ => True) ∧ t.length = out.length ⦄ := by
  unfold stored
  step*
  have e0 := ok_of_branch cf_post ‹_›
  simp only [e0] at r_post
  simp only [‹r3 = _›] at r3_post
  simp only [‹o1 = _›] at o1_post
  refine ⟨?_, by scalar_tac, by scalar_tac, out1_post⟩
  scalar_tac

/-- **`length_distance`** is total for all arguments (any `dist` table, any `o`) and keeps
`out`'s length. On success at least 3 bytes were written, all inside `out`. -/
@[step]
theorem length_distance.spec (input : Slice Std.U8) (pos : Std.Usize) (sym : Std.U32)
    (out : Slice Std.U8) (o : Std.Usize) (dist : Slice Std.U32) :
    length_distance input pos sym out o dist ⦃ (r : core.result.Result (Std.Usize × Std.Usize) Error)
      (t : Slice Std.U8) =>
      (match r with
       | .Ok (p, q) => pos.val ≤ p.val ∧ o.val < q.val ∧ q.val ≤ out.length
       | .Err _ => True) ∧ t.length = out.length ⦄ := by
  unfold length_distance
  step*
  obtain ⟨le, p1⟩ := val
  have e := ok_of_branch cf_post ‹_›
  simp only [e] at r_post
  have hx := LEN_EXTRA_bound i1 (by rw [i1_post]; exact List.getElem_mem _)
  have hle : le.val < 2^5 := by
    have h := r_post.2.2 (by rw [i2_post, U8.cast_U32_val_eq]; omega)
    rw [i2_post, U8.cast_U32_val_eq] at h
    exact lt_of_lt_of_le h (Nat.pow_le_pow_right (by decide) hx)
  step*
  have hb := LEN_BASE_bound i3 (by rw [i3_post]; exact List.getElem_mem _)
  obtain ⟨dsym, p2⟩ := val1
  have e1 := ok_of_branch cf1_post ‹_›
  simp only [e1] at r1_post
  step*
  have hdx := DIST_EXTRA_bound i6 (by rw [i6_post]; exact List.getElem_mem _)
  obtain ⟨de, p3⟩ := val2
  have e2 := ok_of_branch cf2_post ‹_›
  simp only [e2] at r2_post
  have hde : de.val < 2^13 := by
    have h := r2_post.2.2 (by rw [i7_post, U8.cast_U32_val_eq]; omega)
    rw [i7_post, U8.cast_U32_val_eq] at h
    exact lt_of_lt_of_le h (Nat.pow_le_pow_right (by decide) hdx)
  step*
  have hlen : 3 ≤ len.val := by rw [len_post, i4_post, U16.cast_Usize_val_eq]; omega
  exact ⟨by scalar_tac, by scalar_tac, by scalar_tac, out1_post⟩

/-- Result of a block decoder that started at bit position `pos`. -/
def PosPost (pos : Nat) : core.result.Result (Std.Usize × Std.Usize) Error → Prop
  | .Ok (p, _) => pos ≤ p.val
  | .Err _ => True

theorem PosPost.mono {a b : Nat} {r : core.result.Result (Std.Usize × Std.Usize) Error}
    (h : a ≤ b) (hr : PosPost b r) : PosPost a r := by
  cases r with
  | Ok x => exact le_trans h hr
  | Err _ => trivial

theorem codes_loop.body.spec (input : Slice Std.U8) (lit dist : Slice Std.U32)
    (out : Slice Std.U8) (p q pos : Std.Usize) (N : Nat) (hN : out.length = N)
    (hp : pos.val ≤ p.val) :
    codes_loop.body input lit dist out p q ⦃ r =>
      match r with
      | .done (res, t) => PosPost pos.val res ∧ t.length = N
      | .cont (t, p', q') => (t.length = N ∧ pos.val ≤ p'.val) ∧ N - q'.val < N - q.val ⦄ := by
  unfold codes_loop.body
  step*
  · obtain ⟨sym, p1⟩ := val
    have e := ok_of_branch cf_post ‹_›
    simp only [e] at r_post
    step*
    · exact ⟨trivial, hN⟩
    · exact ⟨by simp only [PosPost]; omega, hN⟩
    · obtain ⟨p2, q2⟩ := val1
      have e1 := ok_of_branch cf1_post ‹_›
      simp only [e1] at r1_post
      step*
    · obtain ⟨_, _, rfl⟩ := r2_post
      exact ⟨trivial, by rw [r1_post1, hN]⟩
  · obtain ⟨_, _, rfl⟩ := r1_post
    exact ⟨trivial, hN⟩

/-- **`codes`** is total for all arguments (any tables, any `o`) and keeps `out`'s length:
the symbol loop ends because each pass writes at least one byte inside `out` or returns. -/
@[step]
theorem codes.spec (input : Slice Std.U8) (pos : Std.Usize) (out : Slice Std.U8) (o : Std.Usize)
    (lit dist : Slice Std.U32) :
    codes input pos out o lit dist ⦃ (r : core.result.Result (Std.Usize × Std.Usize) Error)
      (t : Slice Std.U8) => PosPost pos.val r ∧ t.length = out.length ⦄ := by
  unfold codes codes_loop
  apply loop.spec_decr_nat
    (fun x : Slice Std.U8 × Std.Usize × Std.Usize => out.length - x.2.2.val)
    (fun x => x.1.length = out.length ∧ pos.val ≤ x.2.1.val)
  · rintro ⟨t, p, q⟩ ⟨h1, h2⟩
    apply WP.spec_mono (codes_loop.body.spec input lit dist t p q pos out.length h1 h2)
    rintro (⟨_, _, _⟩ | ⟨_, _⟩) h <;> simp_all
  · simp

/-- **`block`** is total for all arguments (any block type) and keeps the lengths of `out`
and of both tables; the position does not move backwards. -/
@[step]
theorem block.spec (input : Slice Std.U8) (pos : Std.Usize) (btype : Std.U32)
    (out : Slice Std.U8) (o : Std.Usize) (lit dist : Slice Std.U32) :
    block input pos btype out o lit dist ⦃ (r : core.result.Result (Std.Usize × Std.Usize) Error)
      (t : Slice Std.U8) (l d : Slice Std.U32) =>
      PosPost pos.val r ∧ t.length = out.length ∧ l.length = lit.length ∧
        d.length = dist.length ⦄ := by
  unfold block
  step*
  all_goals try (obtain ⟨_, _, rfl⟩ := r1_post)
  all_goals first
    | (simp_all [PosPost]; done)
    | exact ⟨PosPost.mono (b := val.val) (by rw [ok_of_branch cf_post ‹_›] at r_post; exact r_post)
        r1_post, by simp_all⟩
    | (rcases r with ⟨⟨_, _⟩⟩ | _ <;> simp_all [PosPost]; done)

/-- Loop invariant of `blocks`: the three buffers keep their lengths. -/
def BlocksInv (N L D : Nat) (out : Slice Std.U8) (lit dist : Slice Std.U32) : Prop :=
  out.length = N ∧ lit.length = L ∧ dist.length = D

theorem blocks_loop.body.spec (input out : Slice Std.U8) (lit dist : Slice Std.U32)
    (p o : Std.Usize) (N L D : Nat) (hinv : BlocksInv N L D out lit dist) :
    blocks_loop.body input out lit dist p o ⦃ r =>
      match r with
      | .done (_, t, l, d) => BlocksInv N L D t l d
      | .cont (t, l, d, p', _) => BlocksInv N L D t l d ∧
          input.length * 8 - p'.val < input.length * 8 - p.val ⦄ := by
  obtain ⟨hN, hL, hD⟩ := hinv
  unfold blocks_loop.body
  step*
  · obtain ⟨bfinal, p1⟩ := val
    have e := ok_of_branch cf_post ‹_›
    simp only [e] at r_post
    step*
    · obtain ⟨btype, p2⟩ := val1
      have e1 := ok_of_branch cf1_post ‹_›
      simp only [e1] at r1_post
      step*
      · obtain ⟨p3, o3⟩ := val2
        have e2 := ok_of_branch cf2_post ‹_›
        simp only [e2, PosPost] at r2_post
        step*
        · simp_all [BlocksInv]
        · refine ⟨by simp_all [BlocksInv], ?_⟩
          have := r2_post
          omega
      · exact ⟨by rw [r2_post1, hN], by rw [r2_post2, hL], by rw [r2_post3, hD]⟩
    · exact ⟨hN, hL, hD⟩
  · exact ⟨hN, hL, hD⟩

/-- **`blocks`** is total for all arguments (any start position, any tables) and keeps the
lengths of `out` and of both tables. The block loop ends because each pass consumes at least
the 3 header bits and no block decoder moves the position backwards. -/
@[step]
theorem blocks.spec (input : Slice Std.U8) (pos : Std.Usize) (out : Slice Std.U8)
    (lit dist : Slice Std.U32) :
    blocks input pos out lit dist ⦃ (_ : core.result.Result (Std.Usize × Std.Usize) Error)
      (t : Slice Std.U8) (l d : Slice Std.U32) =>
      t.length = out.length ∧ l.length = lit.length ∧ d.length = dist.length ⦄ := by
  unfold blocks blocks_loop
  apply loop.spec_decr_nat
    (fun x : Slice Std.U8 × Slice Std.U32 × Slice Std.U32 × Std.Usize × Std.Usize =>
      input.length * 8 - x.2.2.2.1.val)
    (fun x => BlocksInv out.length lit.length dist.length x.1 x.2.1 x.2.2.1)
  · rintro ⟨t, l, d, p, o⟩ h
    apply WP.spec_mono (blocks_loop.body.spec input t l d p o _ _ _ h)
    rintro (⟨_, _, _, _, _⟩ | ⟨_, _, _, _⟩) h <;> simp_all [BlocksInv]
  · exact ⟨rfl, rfl, rfl⟩

/-- **`inflate`** is total for all arguments and returns `out` with its length unchanged:
whatever the input, the decoder neither panics nor writes outside `out`, and it terminates.
The returned byte count is at most `usize::MAX / 8` (it comes from a bit position). -/
@[step]
theorem inflate.spec (input out : Slice Std.U8) :
    inflate input out ⦃ (r : core.result.Result Std.Usize Error) (t : Slice Std.U8) =>
      (match r with
       | .Ok n => 8 * n.val ≤ Usize.max
       | .Err _ => True) ∧ t.length = out.length ⦄ := by
  unfold inflate
  step*
  · obtain ⟨pos, o⟩ := val
    step*

end ldb_core.ldb_inflate.inflate
