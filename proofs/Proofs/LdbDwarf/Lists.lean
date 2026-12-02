/-
Proofs about the Aeneas translation of `core/ldb-dwarf/src/lists.rs`
(namespace `ldb_core.ldb_dwarf.lists`).

L1: every function is total (no precondition on any `@[step]` triple). On success:

* every raw entry decoder (`rnglist_entry_at`, `range_v4_entry_at`, `loclist_entry_at`,
  `loc_v4_entry_at`, and the dispatchers `range_entry_at`, `location_entry_at`) returns a
  next offset strictly past `off` and inside the section, and a location entry's expression
  lies in the section;
* `next_range` and `next_location` return a cursor strictly past the input cursor and inside
  the section, so a caller's loop over a list terminates; a location's expression lies in
  the section. Their own loops terminate: each turn checks `next > off` (`off` bounded by
  the section length).
-/
import Proofs.LdbDwarf.Tables

set_option linter.unusedTactic false
set_option linter.unreachableTactic false

open Aeneas Aeneas.Std Result ControlFlow

namespace ldb_core.ldb_dwarf.lists

/-- The expression a location list entry carries, if any, lies in the first `n` bytes. -/
def LocListEntry.ExprIn (n : Nat) : LocListEntry → Prop
  | .StartxEndx _ _ x l => x.val + l.val ≤ n
  | .StartxLength _ _ x l => x.val + l.val ≤ n
  | .OffsetPair _ _ x l => x.val + l.val ≤ n
  | .DefaultLocation x l => x.val + l.val ≤ n
  | .StartEnd _ _ x l => x.val + l.val ≤ n
  | .StartLength _ _ x l => x.val + l.val ≤ n
  | _ => True

/-- Strictly forward, inside the section. -/
def Adv (n off next : Nat) : Prop := off < next ∧ next ≤ n

@[step]
theorem kind_at.spec (sec : Slice Std.U8) (off : Std.Usize) :
    kind_at sec off ⦃ (r : core.result.Result (Std.U8 × Std.Usize) Error) =>
      match r with
      | .Ok (_, p) => Adv sec.length off.val p.val
      | .Err _ => True ⦄ := by
  unfold kind_at
  step_auto
  all_goals
    resolve_branches
    try simp only [Adv] at *
    first | scalar_tac | agrind

@[step]
theorem addr_at.spec (sec : Slice Std.U8) (off : Std.Usize) (size : Std.U8) :
    addr_at sec off size ⦃ (r : core.result.Result (Std.U64 × Std.Usize) Error) =>
      match r with
      | .Ok (_, p) => Adv sec.length off.val p.val
      | .Err _ => True ⦄ := by
  unfold addr_at
  step_auto
  all_goals
    resolve_branches
    try simp only [Adv] at *
    first | scalar_tac | agrind

@[step]
theorem two_uleb.spec (sec : Slice Std.U8) (off : Std.Usize) :
    two_uleb sec off ⦃ (r : core.result.Result (Std.U64 × Std.U64 × Std.Usize) Error) =>
      match r with
      | .Ok (_, _, p) => Adv sec.length off.val p.val
      | .Err _ => True ⦄ := by
  unfold two_uleb
  step_auto
  all_goals
    resolve_branches
    try simp only [Adv] at *
    first | scalar_tac | agrind

@[step]
theorem two_addr.spec (sec : Slice Std.U8) (off : Std.Usize) (size : Std.U8) :
    two_addr sec off size ⦃ (r : core.result.Result (Std.U64 × Std.U64 × Std.Usize) Error) =>
      match r with
      | .Ok (_, _, p) => Adv sec.length off.val p.val
      | .Err _ => True ⦄ := by
  unfold two_addr
  step_auto
  all_goals
    resolve_branches
    try simp only [Adv] at *
    first | scalar_tac | agrind

/-- **`rnglist_entry_at`**: the next entry is strictly past `off`, inside `sec`. -/
@[step]
theorem rnglist_entry_at.spec (sec : Slice Std.U8) (off : Std.Usize) (address_size : Std.U8) :
    rnglist_entry_at sec off address_size
      ⦃ (r : core.result.Result (RangeListEntry × Std.Usize) Error) =>
      match r with
      | .Ok (_, next) => Adv sec.length off.val next.val
      | .Err _ => True ⦄ := by
  unfold rnglist_entry_at
  step_auto
  all_goals
    resolve_branches
    try simp only [Adv] at *
    first | scalar_tac | agrind

/-- **`range_v4_entry_at`**: the next entry is strictly past `off`, inside `sec`. -/
@[step]
theorem range_v4_entry_at.spec (sec : Slice Std.U8) (off : Std.Usize) (address_size : Std.U8) :
    range_v4_entry_at sec off address_size
      ⦃ (r : core.result.Result (RangeListEntry × Std.Usize) Error) =>
      match r with
      | .Ok (_, next) => Adv sec.length off.val next.val
      | .Err _ => True ⦄ := by
  unfold range_v4_entry_at
  step_auto
  all_goals
    resolve_branches
    try simp only [Adv] at *
    first | scalar_tac | agrind

@[step]
theorem expr_at.spec (sec : Slice Std.U8) (off : Std.Usize) (short : Bool) :
    expr_at sec off short ⦃ (r : core.result.Result (Std.Usize × Std.Usize × Std.Usize) Error) =>
      match r with
      | .Ok (p, len, e) => off.val < p.val ∧ e.val = p.val + len.val ∧ e.val ≤ sec.length
      | .Err _ => True ⦄ := by
  unfold expr_at
  step_auto
  all_goals
    resolve_branches
    first | scalar_tac | agrind

/-- What a successful decode of a location list entry at `off` guarantees. -/
def LocEntryPost (sec : Slice Std.U8) (off : Std.Usize) (e : LocListEntry) (next : Std.Usize) :
    Prop :=
  Adv sec.length off.val next.val ∧ e.ExprIn sec.length

/-- **`loclist_entry_at`**: the next entry is strictly past `off`, inside `sec`; the
expression lies in `sec`. -/
@[step]
theorem loclist_entry_at.spec (sec : Slice Std.U8) (off : Std.Usize) (address_size : Std.U8)
    (gnu_dwo : Bool) :
    loclist_entry_at sec off address_size gnu_dwo
      ⦃ (r : core.result.Result (LocListEntry × Std.Usize) Error) =>
      match r with
      | .Ok (e, next) => LocEntryPost sec off e next
      | .Err _ => True ⦄ := by
  unfold loclist_entry_at
  step_auto
  all_goals
    resolve_branches
    try simp only [LocEntryPost, Adv, LocListEntry.ExprIn] at *
    first | scalar_tac | agrind

/-- **`loc_v4_entry_at`**: as `loclist_entry_at`. -/
@[step]
theorem loc_v4_entry_at.spec (sec : Slice Std.U8) (off : Std.Usize) (address_size : Std.U8) :
    loc_v4_entry_at sec off address_size
      ⦃ (r : core.result.Result (LocListEntry × Std.Usize) Error) =>
      match r with
      | .Ok (e, next) => LocEntryPost sec off e next
      | .Err _ => True ⦄ := by
  unfold loc_v4_entry_at
  step_auto
  all_goals
    resolve_branches
    try simp only [LocEntryPost, Adv, LocListEntry.ExprIn] at *
    first | scalar_tac | agrind

@[step]
theorem range_entry_at.spec (sec : Slice Std.U8) (off : Std.Usize) (ctx : ListContext) :
    range_entry_at sec off ctx ⦃ (r : core.result.Result (RangeListEntry × Std.Usize) Error) =>
      match r with
      | .Ok (_, next) => Adv sec.length off.val next.val
      | .Err _ => True ⦄ := by
  unfold range_entry_at
  split <;> step*

@[step]
theorem location_entry_at.spec (sec : Slice Std.U8) (off : Std.Usize) (ctx : ListContext) :
    location_entry_at sec off ctx ⦃ (r : core.result.Result (LocListEntry × Std.Usize) Error) =>
      match r with
      | .Ok (e, next) => LocEntryPost sec off e next
      | .Err _ => True ⦄ := by
  unfold location_entry_at
  split <;> step*

@[step]
theorem indexed.spec (ctx : ListContext) (index : Std.U64) :
    indexed ctx index ⦃ (_ : core.result.Result Std.U64 Error) => True ⦄ := by
  unfold indexed; step*

@[step]
theorem range_step.spec (e : RangeListEntry) (base : Std.U64) (ctx : ListContext) :
    range_step e base ctx ⦃ (_ : core.result.Result Step Error) => True ⦄ := by
  unfold range_step
  split <;> step*

/-- What a successful `next_range`/`next_location` returns: a cursor strictly past the input,
inside the section. -/
theorem next_range_loop.body.spec (sec : Slice Std.U8) (lf : ListFormat) (i : Std.U8)
    (s : Slice Std.U8) (i1 : Std.U64) (start off : Std.Usize) (base : Std.U64)
    (h : start.val ≤ off.val) :
    next_range_loop.body sec lf i s i1 off base ⦃ r =>
      match r with
      | .done (.Ok (some (_, c'))) => Adv sec.length start.val c'.off.val
      | .done _ => True
      | .cont (off', _) => start.val ≤ off'.val ∧ sec.length - off'.val < sec.length - off.val ⦄ := by
  unfold next_range_loop.body
  step_auto
  all_goals
    resolve_branches
    try simp only [Adv] at *
    first | scalar_tac | agrind

/-- **`next_range`**: on success with a range, the cursor after it is strictly past `c.off`
and inside `sec`. -/
@[step]
theorem next_range.spec (sec : Slice Std.U8) (ctx : ListContext) (c : ListCursor) :
    next_range sec ctx c ⦃ (r : core.result.Result (Option (Range × ListCursor)) Error) =>
      match r with
      | .Ok (some (_, c')) => Adv sec.length c.off.val c'.off.val
      | _ => True ⦄ := by
  unfold next_range next_range_loop
  apply loop.spec_decr_nat (fun (x : Std.Usize × Std.U64) => sec.length - x.1.val)
    (fun x => c.off.val ≤ x.1.val)
  · rintro ⟨off, base⟩ h
    apply WP.spec_mono (next_range_loop.body.spec sec ctx.format ctx.address_size ctx.addr
      ctx.addr_base c.off off base h)
    rintro (⟨_, _⟩ | ⟨⟨_ | ⟨_, _⟩⟩ | _⟩) <;> simp_all
  · simp

@[step]
theorem loc.spec (begin «end» : Std.U64) (expr_off expr_len : Std.Usize) :
    loc begin «end» expr_off expr_len ⦃ (s : LocStep) =>
      s = .Got { begin, «end», expr_off, expr_len, is_default := false } ⦄ := by
  unfold loc; step*

/-- **`loc_step`**: a location takes its expression from the entry. -/
@[step]
theorem loc_step.spec (e : LocListEntry) (base : Std.U64) (ctx : ListContext) :
    loc_step e base ctx ⦃ (r : core.result.Result LocStep Error) =>
      match r with
      | .Ok (.Got l) => ∀ n, e.ExprIn n → l.expr_off.val + l.expr_len.val ≤ n
      | _ => True ⦄ := by
  unfold loc_step
  split
  all_goals step_auto
  all_goals
    resolve_branches
    try simp only [LocListEntry.ExprIn] at *
    first | simp_all | agrind

theorem next_location_loop.body.spec (sec : Slice Std.U8) (lf : ListFormat) (i : Std.U8)
    (s : Slice Std.U8) (i1 : Std.U64) (start off : Std.Usize) (base : Std.U64)
    (h : start.val ≤ off.val) :
    next_location_loop.body sec lf i s i1 off base ⦃ r =>
      match r with
      | .done (.Ok (some (l, c'))) => Adv sec.length start.val c'.off.val ∧
          l.expr_off.val + l.expr_len.val ≤ sec.length
      | .done _ => True
      | .cont (off', _) => start.val ≤ off'.val ∧ sec.length - off'.val < sec.length - off.val ⦄ := by
  unfold next_location_loop.body
  step_auto
  all_goals
    resolve_branches
    try simp only [Adv, LocEntryPost] at *
    first | scalar_tac | agrind

/-- **`next_location`**: on success with a location, the cursor after it is strictly past
`c.off` and inside `sec`, and the location's expression lies in `sec`. -/
@[step]
theorem next_location.spec (sec : Slice Std.U8) (ctx : ListContext) (c : ListCursor) :
    next_location sec ctx c ⦃ (r : core.result.Result (Option (Location × ListCursor)) Error) =>
      match r with
      | .Ok (some (l, c')) => Adv sec.length c.off.val c'.off.val ∧
          l.expr_off.val + l.expr_len.val ≤ sec.length
      | _ => True ⦄ := by
  unfold next_location next_location_loop
  apply loop.spec_decr_nat (fun (x : Std.Usize × Std.U64) => sec.length - x.1.val)
    (fun x => c.off.val ≤ x.1.val)
  · rintro ⟨off, base⟩ h
    apply WP.spec_mono (next_location_loop.body.spec sec ctx.format ctx.address_size ctx.addr
      ctx.addr_base c.off off base h)
    rintro (⟨_, _⟩ | ⟨⟨_ | ⟨_, _⟩⟩ | _⟩) <;> simp_all
  · simp

end ldb_core.ldb_dwarf.lists
