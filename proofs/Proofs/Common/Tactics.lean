/-
Tactics for proofs about Aeneas output, shared by every crate. See `docs/proof-guide.md`.

* `step_auto`: the standard stepping tactic. `step* by agrind`, then repeatedly (on every
  goal) get past the two shapes `step*` stops at and step again:
  - `let (a, b) := v` (Aeneas' translation of `let (x, q) = f(..)?;` is a `match` on the
    unwrapped pair, and `step*` does not split a `match` on a variable): `case_pair`;
  - `let x ← if c then a else b; …` (a Rust `let x = if …`): push the bind into the
    branches with `ite_bind`.
* `case_pair`: case-split the first local of a product type that occurs in the goal.
  `split_pairs`: case-split every local of a product type (also nested ones). One
  implementation (`splitPairs`).
* `resolve_branches`: after `step*`, turn every `h : cf = .Continue v` (a `?` that went on)
  plus its branch postcondition into `r = .Ok v`, substitute, and reduce the matches, so the
  facts `step*` left behind `match r with …` become plain hypotheses for
  `scalar_tac`/`agrind`.
* `case_result`, `finish_results`: close the goals left after a chain of `?`s by splitting
  every `Result` local (most cases contradict the `ControlFlow` facts). `finish_auto`: try the
  cheap closers first (`simp`, `scalar_tac`, `simp_all`), `finish_results` last.
* `step_fast`: `step_auto` without `agrind` (large contexts, simple side conditions).
* `step_split`: step and `split` one branch at a time (`match` on many literals).
-/
import Proofs.Common.Basic

open Aeneas Aeneas.Std Result

namespace ldb_core.Tactics

open Lean Elab Tactic Meta

/-- Case-split locals of a product type (`Prod`, up to reducible unfolding). With
`onlyInGoal`, only locals that occur in the goal are considered; with `onlyFirst`, at most one
local is split. Returns whether anything was split. -/
def splitPairs (onlyInGoal onlyFirst : Bool) : TacticM Bool := do
  let mut any := false
  let mut progress := true
  while progress do
    progress := false
    let g ← getMainGoal
    let found ← g.withContext do
      let t ← instantiateMVars (← g.getType)
      for d in (← getLCtx) do
        if d.isImplementationDetail then continue
        let ty ← whnfR (← instantiateMVars d.type)
        if ty.isAppOfArity ``Prod 2 && (!onlyInGoal || t.containsFVar d.fvarId) then
          return some d.fvarId
      return none
    if let some fv := found then
      let gs ← g.cases fv
      replaceMainGoal (gs.toList.map (·.mvarId))
      any := true
      progress := !onlyFirst
  return any

end ldb_core.Tactics

open Lean Elab Tactic Meta in
/-- Case-split the first local variable of a product type that occurs in the goal; fails if
there is none. -/
elab "case_pair" : tactic => withMainContext do
  unless ← ldb_core.Tactics.splitPairs true true do
    throwError "case_pair: no variable of a product type in the goal"

open Lean Elab Tactic Meta in
/-- Destructure every local variable of a product type (repeatedly, so nested pairs too).
Never fails. -/
elab "split_pairs" : tactic => withMainContext do
  discard <| ldb_core.Tactics.splitPairs false false

open Lean Elab Tactic Meta in
/-- Case-split the first local variable of type `core.result.Result _ _` that `cases` accepts. -/
elab "case_result" : tactic => withMainContext do
  let g ← getMainGoal
  for d in (← getLCtx) do
    if d.isImplementationDetail then continue
    let ty ← whnfR (← instantiateMVars d.type)
    if ty.isAppOfArity ``core.result.Result 2 then
      try
        let gs ← g.cases d.fvarId
        replaceMainGoal (gs.map (·.mvarId)).toList
        return
      catch _ => continue
  throwError "case_result: no variable of type `core.result.Result`"

/-- Close the goals `step*` leaves behind a chain of `?`s: split every `Result` in the
context (most cases contradict the `ControlFlow` facts), then `simp_all` and arithmetic. -/
macro "finish_results" : tactic =>
  `(tactic| (repeat case_result) <;> simp_all <;> scalar_tac)

open Lean Elab Tactic Meta in
/-- After `step*`: for every `h : cf = .Continue v` (a `?` that went on) and the branch
postcondition `cf_post : match r with | .Ok v => cf = .Continue v | …` in scope, substitute
`r := .Ok v` and reduce the `match` in every postcondition about `r`. Facts that `step*`
left behind `match r with …` become plain hypotheses, for `scalar_tac`/`agrind`. -/
elab "resolve_branches" : tactic => do
  let mut progress := true
  while progress do
    progress := false
    let g ← getMainGoal
    let found ← g.withContext do
      let lctx ← getLCtx
      for h in lctx do
        if h.isImplementationDetail then continue
        let ty ← instantiateMVars h.type
        let some (_, lhs, rhs) := ty.eq? | continue
        unless lhs.isFVar && rhs.isAppOf ``core.ops.control_flow.ControlFlow.Continue do continue
        for hp in lctx do
          if hp.isImplementationDetail || hp.fvarId == h.fvarId then continue
          try
            let e ← mkAppM ``ldb_core.ok_of_branch #[hp.toExpr, h.toExpr]
            let ety ← inferType e
            let some (_, r, _) := ety.eq? | continue
            unless r.isFVar do continue
            return some (e, ety)
          catch _ => continue
      return none
    if let some (e, ety) := found then
      let g ← getMainGoal
      let (fv, g) ← (← g.assert `hok ety e).intro1P
      let g ← Lean.Meta.subst g fv
      replaceMainGoal [g]
      progress := true
  evalTactic (← `(tactic| try simp only [] at *))

/-- The standard stepping tactic: `step* by agrind`, then on every goal, as long as one
applies, get past what `step*` stops at and step again:
* `let (a, b) := v`: `case_pair` (when the pattern has a `_`, `dsimp only` does not reduce the
  `match` on the new pair, a full `simp` does);
* `let x ← if c then a else b; …`: rewrite with `ite_bind`, `bind_ok`, `bind_assoc`. -/
macro "step_auto" : tactic =>
  `(tactic| ((step* by agrind); all_goals (repeat' (first
    | (case_pair; (try dsimp only); (step* by agrind))
    | (case_pair; (try dsimp only); step*)
    | (case_pair; simp; (step* by agrind))
    | (simp only [ldb_core.ite_bind, Aeneas.Std.bind_ok, Aeneas.Std.bind_assoc];
       (step* by agrind))))))

/-- `step_auto` with `step*`'s own side-condition solver instead of `agrind`: much faster on
functions whose side conditions are small offsets (`p.len + 3 ≤ usize::MAX` with `p.len < 15`
in `ldb-x86`'s decoder) but whose contexts are large (`agrind` spent most of the time in
e-matching over the bit-vector facts of the field computations). Use `step_auto` where a fact
sits behind `match r with …` and needs `agrind` to case-split it. -/
macro "step_fast" : tactic =>
  `(tactic| ((step*); all_goals (repeat' (first
    | (case_pair; (try dsimp only); step*)
    | (case_pair; simp; step*)
    | (simp only [ldb_core.ite_bind, Aeneas.Std.bind_ok, Aeneas.Std.bind_assoc];
       step*)))))

/-- For functions that are a tree of `if`s and `match`es on literals (opcode tables written as
code): step through binds and split the branches, one at a time, until every leaf is `ok`.
`step*` alone stops at (or times out on) a `match` with many `u8` literal arms. Leaves whose
postcondition is not `True` are left open. -/
macro "step_split" : tactic =>
  `(tactic| repeat' (first
    | (simp only [Aeneas.Std.WP.spec_ok]; done)
    | step
    | split))

/-- Close a goal left by `step_auto`/`resolve_branches`: try, in order, nothing, `simp`,
arithmetic, `simp_all` (+ arithmetic), and splitting every `Result` (`finish_results`). Fails
if none closes the goal. -/
macro "finish_auto" : tactic =>
  `(tactic| first
    | done
    | (simp at *; done)
    | scalar_tac
    | (simp_all; done)
    | (simp_all <;> scalar_tac)
    | ((repeat' case_result) <;> simp_all <;> scalar_tac))
