/-
Shapes of specifications shared by the crates.

* `LoopPost` + `loop_spec`: a loop body's postcondition in the shape `loop.spec_decr_nat`
  wants, stated through a `def` so that the `match` in the body lemma and in the loop lemma
  is the same matcher (written inline, `exact` rejects an identical-looking type).
* `Total` + `total_of_spec`: L1 stated plainly, `∃ x, m = ok x`, as a corollary of a
  `@[step]` triple. Every crate's `Total.lean` uses these.
-/
import Proofs.Common.Basic

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core

/-- Postcondition of one iteration of a loop body, in the shape `loop.spec_decr_nat` wants:
`done y` satisfies the loop's postcondition, `cont x'` keeps the invariant and decreases the
measure. A `def` so that the `match` is the same in the body lemma and in `loop_spec`. -/
def LoopPost {α β : Type} (post : β → Prop) (inv : α → Prop) (measure : α → Nat) (x : α) :
    ControlFlow α β → Prop
  | .done y => post y
  | .cont x' => inv x' ∧ measure x' < measure x

@[simp] theorem LoopPost_done {α β : Type} (post : β → Prop) (inv : α → Prop)
    (measure : α → Nat) (x : α) (y : β) : LoopPost post inv measure x (.done y) = post y := rfl
@[simp] theorem LoopPost_cont {α β : Type} (post : β → Prop) (inv : α → Prop)
    (measure : α → Nat) (x x' : α) :
    LoopPost post inv measure x (.cont x') = (inv x' ∧ measure x' < measure x) := rfl

/-- `loop.spec_decr_nat` with the body's postcondition stated through `LoopPost`. -/
theorem loop_spec {α β : Type} (measure : α → Nat) (inv : α → Prop) (post : β → Prop)
    (body : α → Result (ControlFlow α β)) (x : α)
    (hbody : ∀ x, inv x → body x ⦃ LoopPost post inv measure x ⦄) (hinv : inv x) :
    loop body x ⦃ post ⦄ :=
  loop.spec_decr_nat measure inv post body x
    (fun x hx => by
      apply WP.spec_mono (hbody x hx)
      rintro (_ | _) h <;> simpa using h)
    hinv

/-- `m` returns normally (`ok`), whatever its value: no panic, overflow, out-of-bounds
access or divergence. -/
def Total {α : Type} (m : Result α) : Prop := ∃ x, m = ok x

theorem total_of_spec {α : Type} {m : Result α} {p : α → Prop} (h : m ⦃ p ⦄) : Total m :=
  let ⟨x, hx, _⟩ := exists_ok_of_spec h; ⟨x, hx⟩

end ldb_core
