/-
`eval::step` and `eval::run` (namespace `ldb_core.ldb_expr.eval`).

* `step.spec`: L1 for every state, expression and reply; the invariant `Inv` is preserved
  (`OPost`); `step` never returns `OutOfFuel`.
* `run.spec`: L1, and an exact account of what `run` did in terms of `step`: `ContSteps expr st
  reply k s` says that `k` consecutive calls of `step` (the first with `reply`, the others with
  `Reply::None`) all returned `Continue`, ending in `s`. `run … fuel` returns
  - `Err OutOfFuel` exactly when `fuel` such steps happened (so only when the fuel is used up),
  - otherwise the result of step number `k + 1` for some `k < fuel`, which is not `Continue`.
  So `run` performs at most `fuel` steps.
-/
import Proofs.LdbExpr.Eval

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_expr.eval

set_option maxHeartbeats 4000000 in
/-- **`step`**: total; preserves `Inv`; never `OutOfFuel`. -/
@[step]
theorem step.spec (expr : Slice Std.U8) (st : State) (reply : Reply) :
    step expr st reply ⦃ OPost st.len.val st.depth.val ⦄ := by
  unfold step
  cases hl : st.loc <;> (try simp only [hl]) <;> step_auto <;> ev_finish

/-- `Trace expr st reply k s r`: starting from `st` with `reply`, `k` calls of `step` all
returned `Continue`; the last one returned `s`, and `r` is the reply for the next call. -/
inductive Trace (expr : Slice Std.U8) (st : State) (reply : Reply) :
    Nat → State → Reply → Prop
  | zero : Trace expr st reply 0 st reply
  | snoc {k : Nat} {s s' : State} {r : Reply} :
      Trace expr st reply k s r → step expr s r = ok (.Ok (.Continue s')) →
      Trace expr st reply (k + 1) s' .None

/-- What `run expr st reply fuel` returns. -/
def RunPost (expr : Slice Std.U8) (st : State) (reply : Reply) (fuel : Nat) :
    core.result.Result Outcome Error → Prop
  | .Err .OutOfFuel => ∃ s r, Trace expr st reply fuel s r
  | res => ∃ k s r, k < fuel ∧ Trace expr st reply k s r ∧ step expr s r = ok res ∧
      ∀ s', res ≠ .Ok (.Continue s')

theorem step_ok (expr : Slice Std.U8) (s : State) (r : Reply) :
    ∃ x, step expr s r = ok x ∧ OPost s.len.val s.depth.val x :=
  exists_ok_of_spec (step.spec expr s r)

/-- `Inv` holds along a trace. -/
theorem Trace.inv {expr : Slice Std.U8} {st : State} {reply : Reply} {k : Nat} {s : State}
    {r : Reply} (h : Trace expr st reply k s r) (hst : Inv st) : Inv s := by
  induction h with
  | zero => exact hst
  | @snoc k0 s0 s1 r0 _ hs ih =>
    obtain ⟨x, hx, hp⟩ := step_ok expr s0 r0
    rw [hs] at hx
    have hx' : x = .Ok (.Continue s1) := by simpa using hx.symm
    subst hx'
    exact hp ih.1 ih.2

def RunInv (expr : Slice Std.U8) (st : State) (reply : Reply) (fuel : Nat)
    (x : State × Reply × Std.U64) : Prop :=
  x.2.2.val ≤ fuel ∧ Trace expr st reply (fuel - x.2.2.val) x.1 x.2.1

theorem run_loop.body.spec (expr : Slice Std.U8) (st : State) (reply : Reply) (fuel : Nat)
    (x : State × Reply × Std.U64) (hx : RunInv expr st reply fuel x) :
    run_loop.body expr x.1 x.2.1 x.2.2 ⦃ LoopPost (RunPost expr st reply fuel)
      (RunInv expr st reply fuel) (fun y => y.2.2.val) x ⦄ := by
  obtain ⟨s, r, left⟩ := x
  obtain ⟨hl, ht⟩ := hx
  simp only at hl ht
  unfold run_loop.body
  obtain ⟨y, hy, hp⟩ := step_ok expr s r
  by_cases h0 : left.val > 0
  · have hlt : left > 0#u64 := by scalar_tac
    simp only [hlt, ite_true, hy, Std.bind_ok]
    cases y with
    | Ok o =>
      simp only [core.result.Result.Insts.CoreOpsTry.branch, Std.bind_ok]
      cases o with
      | Continue n =>
        simp only
        step*
        simp only [LoopPost_cont, RunInv]
        refine ⟨⟨by scalar_tac, ?_⟩, by scalar_tac⟩
        have : fuel - left1.val = (fuel - left.val) + 1 := by scalar_tac
        rw [this]
        exact Trace.snoc ht hy
      | Need a b =>
        simp only [WP.spec_ok, LoopPost_done, RunPost]
        exact ⟨_, _, _, by omega, ht, hy, by simp⟩
      | Piece a b =>
        simp only [WP.spec_ok, LoopPost_done, RunPost]
        exact ⟨_, _, _, by omega, ht, hy, by simp⟩
      | Done a =>
        simp only [WP.spec_ok, LoopPost_done, RunPost]
        exact ⟨_, _, _, by omega, ht, hy, by simp⟩
    | Err e =>
      simp only [OPost] at hp
      simp only [core.result.Result.Insts.CoreOpsTry.branch, Std.bind_ok]
      step*
      simp only [core.result.Result.Err.injEq] at r2_post
      subst r2_post r2_post1
      simp only [LoopPost_done, RunPost]
      split
      · rename_i h; simp only [core.result.Result.Err.injEq] at h; exact absurd h hp
      · exact ⟨_, _, _, by omega, ht, hy, by simp⟩
  · have hlt : ¬ left > 0#u64 := by scalar_tac
    simp only [hlt, ite_false, WP.spec_ok, LoopPost_done, RunPost]
    have : fuel - left.val = fuel := by scalar_tac
    rw [this] at ht
    exact ⟨_, _, ht⟩

/-- **`run`**: total, and returns exactly what `RunPost` says. -/
@[step]
theorem run.spec (expr : Slice Std.U8) (st : State) (reply : Reply) (fuel : Std.U64) :
    run expr st reply fuel ⦃ RunPost expr st reply fuel.val ⦄ := by
  unfold run run_loop
  apply loop_spec (fun y : State × Reply × Std.U64 => y.2.2.val) (RunInv expr st reply fuel.val)
    (RunPost expr st reply fuel.val) _ (st, reply, fuel) _ ⟨le_refl _, by simpa using Trace.zero⟩
  intro x hx
  exact run_loop.body.spec expr st reply fuel.val x hx

end ldb_core.ldb_expr.eval
