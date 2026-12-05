/-
Proofs about the Aeneas translation of `core/ldb-inflate/src/adler.rs`
(namespace `ldb_core.ldb_inflate.adler`).

L1 and functional correctness: `adler32` returns the Adler-32 checksum (RFC 1950, 8.2) of its
input as given by the plain Lean specification `adlerSpec` (both sums reduced modulo 65521
after every byte), for every input. The Rust code reduces only every `NMAX` = 5552 bytes; the
proof of `sum_run` carries zlib's bound `255 n (n + 1) / 2 + (n + 1) (BASE - 1) < 2^32`
to show that the unreduced `u32` sums never overflow.
-/
import Generated.LdbInflate
import Proofs.Common

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_inflate.adler

@[simp, scalar_tac_simps, grind =, agrind =] theorem BASE_val : BASE.val = 65521 := by
  simp [BASE]
@[simp, scalar_tac_simps, grind =, agrind =] theorem NMAX_val : NMAX.val = 5552 := by
  simp [NMAX]

/-- One byte of Adler-32, both sums reduced modulo 65521. -/
def adlerStep (s : Nat × Nat) (x : Std.U8) : Nat × Nat :=
  ((s.1 + x.val) % 65521, (s.2 + (s.1 + x.val) % 65521) % 65521)

/-- The Adler-32 checksum of a byte list: `B * 65536 + A`. -/
def adlerSpec (l : List Std.U8) : Nat :=
  let s := l.foldl adlerStep (1, 0)
  s.2 * 65536 + s.1

theorem take_succ_drop (l : List Std.U8) (s k : Nat) (h : s + k < l.length) :
    (l.drop s).take (k + 1) = (l.drop s).take k ++ [l[s + k]] := by
  rw [List.take_add_one]
  simp [List.getElem?_drop, h]

/-! ### `sum_run` -/

/-- zlib's overflow argument for one more byte after `k` bytes (`k + 1 ≤ NMAX`). -/
theorem run_bound (a b k s1 s2 x : Nat) (ha : a < 65521) (hb : b < 65521) (hk : k + 1 ≤ 5552)
    (hx : x ≤ 255) (h5 : s1 ≤ a + 255 * k)
    (h6 : 2 * s2 ≤ 2 * b + 2 * k * a + 255 * k * (k + 1)) :
    s1 + x ≤ a + 255 * (k + 1) ∧
    2 * (s2 + (s1 + x)) ≤ 2 * b + 2 * (k + 1) * a + 255 * (k + 1) * (k + 1 + 1) ∧
    s2 + (s1 + x) ≤ 4294967295 := by
  have e1 : 255 * (k + 1) * (k + 1 + 1) = 255 * k * (k + 1) + 510 * k + 510 := by ring
  have e2 : 2 * (k + 1) * a = 2 * k * a + 2 * a := by ring
  have m1 : (k + 1) * a ≤ 5552 * 65520 := Nat.mul_le_mul hk (by omega)
  have m2 : (k + 1) * (k + 1 + 1) ≤ 5552 * 5553 := Nat.mul_le_mul hk (by omega)
  have e3 : 2 * (k + 1) * a = 2 * ((k + 1) * a) := by ring
  have e4 : 255 * (k + 1) * (k + 1 + 1) = 255 * ((k + 1) * (k + 1 + 1)) := by ring
  refine ⟨by omega, by omega, ?_⟩
  have h7 : 2 * (s2 + (s1 + x)) ≤ 2 * b + 2 * (k + 1) * a + 255 * (k + 1) * (k + 1 + 1) := by
    omega
  omega

/-- Loop invariant of `sum_run` started at `start` with sums `a`, `b`: `k = i - start` bytes
were added; the sums are congruent to the reduced ones and bounded as in zlib. -/
def RunInv (l : List Std.U8) (start «end» a b i s1 s2 : Nat) : Prop :=
  start ≤ i ∧ (i = start ∨ (i ≤ «end» ∧ i ≤ l.length)) ∧
  s1 % 65521 = (((l.drop start).take (i - start)).foldl adlerStep (a, b)).1 ∧
  s2 % 65521 = (((l.drop start).take (i - start)).foldl adlerStep (a, b)).2 ∧
  s1 ≤ a + 255 * (i - start) ∧
  2 * s2 ≤ 2 * b + 2 * (i - start) * a + 255 * (i - start) * (i - start + 1)

/-- What `sum_run` returns: unreduced sums congruent to the reduced ones over
`l[start..min end len]`. -/
def RunPost (l : List Std.U8) (start «end» a b : Nat) (x y : Nat) : Prop :=
  x % 65521 = (((l.drop start).take (min «end» l.length - start)).foldl adlerStep (a, b)).1 ∧
  y % 65521 = (((l.drop start).take (min «end» l.length - start)).foldl adlerStep (a, b)).2

theorem sum_run_loop.body.spec (data : Slice Std.U8) («end» : Std.Usize) (start a b : Nat)
    (ha : a < 65521) (hb : b < 65521) (hend : «end».val ≤ start + 5552)
    (i : Std.Usize) (s1 s2 : Std.U32)
    (hinv : RunInv data.val start «end».val a b i.val s1.val s2.val) :
    sum_run_loop.body data «end» i s1 s2 ⦃ r =>
      match r with
      | .done (x, y) => RunPost data.val start «end».val a b x.val y.val
      | .cont (i', s1', s2') => RunInv data.val start «end».val a b i'.val s1'.val s2'.val ∧
          «end».val - i'.val < «end».val - i.val ⦄ := by
  obtain ⟨h1, h2, h3, h4, h5, h6⟩ := hinv
  unfold sum_run_loop.body
  step*
  · have hi : i.val < «end».val := by scalar_tac
    have hx : i3.val ≤ 255 := by rw [i3_post, U8.cast_U32_val_eq]; scalar_tac
    have := run_bound a b (i.val - start) s1.val s2.val i3.val ha hb (by omega) hx h5 h6
    scalar_tac
  · have hi : i.val < «end».val := by scalar_tac
    have hil : i.val < data.length := by scalar_tac
    have hx : i3.val ≤ 255 := by rw [i3_post, U8.cast_U32_val_eq]; scalar_tac
    have hb' := run_bound a b (i.val - start) s1.val s2.val i3.val ha hb (by omega) hx h5 h6
    have hk : i4.val - start = (i.val - start) + 1 := by omega
    have ht := take_succ_drop data.val start (i.val - start) (by scalar_tac)
    have hsi : start + (i.val - start) = i.val := by omega
    simp only [hsi] at ht
    have hx' : i3.val = (data.val[i.val]'(by scalar_tac)).val := by
      rw [i3_post, U8.cast_U32_val_eq, i2_post]
    refine ⟨⟨by omega, Or.inr ⟨by omega, by scalar_tac⟩, ?_, ?_, ?_, ?_⟩, by omega⟩
    · rw [hk, ht, List.foldl_append, List.foldl_cons, List.foldl_nil, adlerStep, ← h3, s11_post,
        hx']
      dsimp only; omega
    · rw [hk, ht, List.foldl_append, List.foldl_cons, List.foldl_nil, adlerStep, ← h3, ← h4,
        s21_post, s11_post, hx']
      dsimp only; omega
    · rw [hk, s11_post]; exact hb'.1
    · rw [hk, s21_post, s11_post]; exact hb'.2.1
  · have hil : ¬ i.val < data.val.length := by scalar_tac
    have hm : min «end».val data.val.length - start = i.val - start := by omega
    simp only [RunPost, hm]; exact ⟨h3, h4⟩
  · have hi : ¬ i.val < «end».val := by scalar_tac
    have hm : min «end».val data.val.length - start = i.val - start := by omega
    simp only [RunPost, hm]; exact ⟨h3, h4⟩

/-- **`sum_run`** (private helper) under its documented preconditions: sums below `BASE` and
at most `NMAX` bytes. It does not overflow, and its unreduced sums are congruent to the
reduced Adler sums over `data[start..min end len]`. -/
@[step]
theorem sum_run.spec (data : Slice Std.U8) (start «end» : Std.Usize) (a b : Std.U32)
    (ha : a.val < 65521) (hb : b.val < 65521) (hend : «end».val ≤ start.val + 5552) :
    sum_run data start «end» a b ⦃ x y =>
      RunPost data.val start.val «end».val a.val b.val x.val y.val ⦄ := by
  unfold sum_run sum_run_loop
  apply loop.spec_decr_nat (fun (p : Std.Usize × Std.U32 × Std.U32) => «end».val - p.1.val)
    (fun p => RunInv data.val start.val «end».val a.val b.val p.1.val p.2.1.val p.2.2.val)
  · rintro ⟨i, s1, s2⟩ hinv
    apply WP.spec_mono (sum_run_loop.body.spec data «end» start.val a.val b.val ha hb hend
      i s1 s2 hinv)
    rintro (⟨i', s1', s2'⟩ | ⟨x, y⟩) h <;> exact h
  · dsimp only
    refine ⟨le_refl _, Or.inl rfl, ?_, ?_, by omega, by simp⟩ <;>
      simp [Nat.mod_eq_of_lt ha, Nat.mod_eq_of_lt hb]

/-! ### `adler32_sums` -/

/-- Loop invariant of `adler32_sums`: the sums are the reduced Adler sums over
`l[start..off]`, starting from `(a0, b0)`. -/
def SumsInv (l : List Std.U8) (start a0 b0 off s1 s2 : Nat) : Prop :=
  start ≤ off ∧ (off = start ∨ off ≤ l.length) ∧ s1 < 65521 ∧ s2 < 65521 ∧
  (s1, s2) = ((l.drop start).take (off - start)).foldl adlerStep (a0, b0)

/-- The result of `adler32_sums`. -/
def SumsPost (l : List Std.U8) (start a0 b0 x y : Nat) : Prop :=
  x < 65521 ∧ y < 65521 ∧ (x, y) = (l.drop start).foldl adlerStep (a0, b0)

/-- One pass of the `adler32_sums` loop: `n` more bytes through `sum_run`, then reduced. -/
theorem sums_step (l : List Std.U8) (start a0 b0 off n i2 s1 s2 x y s11 s21 : Nat)
    (hinv : SumsInv l start a0 b0 off s1 s2) (hn : off + n ≤ l.length)
    (hi2 : i2 = off + n) (hx : RunPost l off i2 s1 s2 x y)
    (h11 : s11 = x % 65521) (h21 : s21 = y % 65521) :
    SumsInv l start a0 b0 i2 s11 s21 := by
  obtain ⟨h1, _, _, _, h5⟩ := hinv
  obtain ⟨hx1, hx2⟩ := hx
  have hm : min i2 l.length - off = n := by omega
  rw [hm] at hx1 hx2
  have ht : (l.drop start).take (i2 - start) =
      (l.drop start).take (off - start) ++ (l.drop off).take n := by
    rw [show i2 - start = (off - start) + n by omega, List.take_add, List.drop_drop,
      show start + (off - start) = off by omega]
  refine ⟨by omega, Or.inr (by omega), by omega, by omega, ?_⟩
  rw [ht, List.foldl_append, ← h5, h11, h21, hx1, hx2]

theorem adler32_sums_loop.body.spec (data : Slice Std.U8) (start a0 b0 : Nat)
    (off : Std.Usize) (s1 s2 : Std.U32)
    (hinv : SumsInv data.val start a0 b0 off.val s1.val s2.val) :
    adler32_sums_loop.body data off s1 s2 ⦃ r =>
      match r with
      | .done (x, y) => SumsPost data.val start a0 b0 x.val y.val
      | .cont (off', s1', s2') => SumsInv data.val start a0 b0 off'.val s1'.val s2'.val ∧
          data.length - off'.val < data.length - off.val ⦄ := by
  obtain ⟨h1, h2, h3, h4, h5⟩ := hinv
  unfold adler32_sums_loop.body
  step*
  simp only [ite_bind, bind_ok]
  step*
  · refine ⟨sums_step data.val start a0 b0 off.val rest.val i2.val s1.val s2.val x.val y.val
      s11.val s21.val ⟨h1, h2, h3, h4, h5⟩ (by scalar_tac) i2_post x_post
      (by rw [s11_post, BASE_val]) (by rw [s21_post, BASE_val]), by scalar_tac⟩
  · refine ⟨sums_step data.val start a0 b0 off.val 5552 i2.val s1.val s2.val x.val y.val
      s11.val s21.val ⟨h1, h2, h3, h4, h5⟩ (by scalar_tac) (by rw [i2_post, NMAX_val]) x_post
      (by rw [s11_post, BASE_val]) (by rw [s21_post, BASE_val]), by scalar_tac⟩
  · have hge : data.val.length ≤ off.val := by scalar_tac
    refine ⟨h3, h4, ?_⟩
    rw [h5, List.take_of_length_le (by simp; omega)]

@[step]
theorem adler32_sums_loop.spec (data : Slice Std.U8) (off : Std.Usize) (s1 s2 : Std.U32)
    (h1 : s1.val < 65521) (h2 : s2.val < 65521) :
    adler32_sums_loop data off s1 s2 ⦃ x y =>
      SumsPost data.val off.val s1.val s2.val x.val y.val ⦄ := by
  unfold adler32_sums_loop
  apply loop.spec_decr_nat (fun (p : Std.Usize × Std.U32 × Std.U32) => data.length - p.1.val)
    (fun p => SumsInv data.val off.val s1.val s2.val p.1.val p.2.1.val p.2.2.val)
  · rintro ⟨o, t1, t2⟩ hinv
    apply WP.spec_mono (adler32_sums_loop.body.spec data off.val s1.val s2.val o t1 t2 hinv)
    rintro (⟨o', t1', t2'⟩ | ⟨x, y⟩) h <;> exact h
  · exact ⟨le_refl _, Or.inl rfl, h1, h2, by simp⟩

/-- **`adler32_sums`** is total, and returns the Adler sums (reduced) over `data[start..]`,
starting from `a mod 65521` and `b mod 65521`. -/
@[step]
theorem adler32_sums.spec (data : Slice Std.U8) (start : Std.Usize) (a b : Std.U32) :
    adler32_sums data start a b ⦃ x y =>
      x.val < 65521 ∧ y.val < 65521 ∧
      (x.val, y.val) = (data.val.drop start.val).foldl adlerStep (a.val % 65521, b.val % 65521) ⦄ := by
  unfold adler32_sums
  step*
  rw [s1_post, s2_post, BASE_val] at x_post
  exact x_post

/-- **`adler32`** is total and computes the Adler-32 checksum `adlerSpec` of `data`. -/
@[step]
theorem adler32.spec (data : Slice Std.U8) :
    adler32 data ⦃ (x : Std.U32) => x.val = adlerSpec data.val ⦄ := by
  unfold adler32
  step*
  simp only [Nat.reduceMod, List.drop_zero] at a_post2
  have hs : U32.size = 2^32 := by simp [U32.size, U32.numBits]
  rw [UScalar.val_or, i_post, hs, Nat.or_comm,
    or_shl_eq_add _ _ 16 32 (by omega) (by omega), adlerSpec, ← a_post2]
  ring

end ldb_core.ldb_inflate.adler
