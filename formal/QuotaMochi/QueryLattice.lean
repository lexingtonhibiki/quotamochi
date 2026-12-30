namespace QuotaMochi.QueryLattice

/-!
# Subsystem 1 — Quota Availability & Routing Lattice

Formal specification and machine-checked proofs for `crates/quota-core/src/query.rs`,
locking product decision **Q5** (conservative exhausted-past-reset semantics).

Key theorems:
- `conjunctive_availability_iff`
- `projection_invariance`
- `hidden_exhausted_window_still_blocks`
- `conservative_exhausted_past_reset`
- `blocker_supremum_sound`
- `blocker_unknown_no_fabrication`
- `strict_fresh_monotone`
- `decreasing_remaining_monotone`
- `non_subscription_targets_have_empty_windows`
- `balance_only_skips_ghost_subscription`
- `routing_available_strictly_precedes_unavailable`
- `sorted_available_prefix`
- `recommended_is_available_head`
-/

inductive WindowKey where
  | fiveH
  | oneW
  | oneM
  deriving DecidableEq, Repr, BEq

def WindowKey.horizon : WindowKey → Nat
  | .fiveH => 0
  | .oneW  => 1
  | .oneM  => 2

def WindowKey.label : WindowKey → String
  | .fiveH => "5h"
  | .oneW  => "1w"
  | .oneM  => "1m"

def WindowKey.all : List WindowKey := [.fiveH, .oneW, .oneM]

inductive SnapStatus where
  | healthy
  | staleCache
  | rateLimited
  | authExpired
  | adapterError
  deriving DecidableEq, Repr, BEq

inductive TargetKind where
  | subscription
  | balance
  | creditPool
  deriving DecidableEq, Repr, BEq

inductive AvailState where
  | available
  | exhausted
  | stale
  | rateLimited
  | authExpired
  | err
  | disabled
  | unknown
  deriving DecidableEq, Repr, BEq

inductive ResetSpec where
  | atSec (t : Int)
  | unknown
  | none
  deriving DecidableEq, Repr, BEq

def ResetSpec.atOpt : ResetSpec → Option Int
  | .atSec t => Option.some t
  | .unknown => Option.none
  | .none    => Option.none

def ResetSpec.passed (now : Int) : ResetSpec → Bool
  | .atSec t => decide (t ≤ now)
  | .unknown => false
  | .none    => false

/-- A single evaluated window reading using exact integer basis points (`0..=10000`,
    where `10000` represents `100.00%`), eliminating IEEE-754 `NaN`/`±Inf`. -/
structure WindowSlot where
  valid : Bool
  remainingBps : Nat
  reset : ResetSpec
  deriving DecidableEq, Repr

/-- Exhausted iff the limit is valid and remaining basis points equal zero.
    Per Q5, passing `reset_at <= now` NEVER clears exhaustion without a fresh sample. -/
def WindowSlot.exhausted (w : WindowSlot) : Bool :=
  w.valid && decide (w.remainingBps = 0)

structure SubTarget where
  id : String
  enabled : Bool
  status : SnapStatus
  observedAt : Option Int
  win5h : Option WindowSlot
  win1w : Option WindowSlot
  win1m : Option WindowSlot
  deriving DecidableEq, Repr

def SubTarget.getSlot (t : SubTarget) : WindowKey → Option WindowSlot
  | .fiveH => t.win5h
  | .oneW  => t.win1w
  | .oneM  => t.win1m

/-- Canonical list of all present subscription windows across `{5h, 1w, 1m}`. -/
def SubTarget.evaluatedWindows (t : SubTarget) : List (WindowKey × WindowSlot) :=
  let l5 := match t.win5h with | some w => [(.fiveH, w)] | none => []
  let lW := match t.win1w with | some w => [(.oneW, w)] | none => []
  let lM := match t.win1m with | some w => [(.oneM, w)] | none => []
  l5 ++ lW ++ lM

def SubTarget.blockingWindows (t : SubTarget) : List (WindowKey × WindowSlot) :=
  t.evaluatedWindows.filter (fun p => p.2.exhausted)

def SubTarget.hasInvalidWindow (t : SubTarget) : Bool :=
  t.evaluatedWindows.any (fun p => !p.2.valid)

def SubTarget.isStale (t : SubTarget) (now : Int) : Bool :=
  (t.status == .staleCache) || t.evaluatedWindows.any (fun p => p.2.reset.passed now)

/-- Lexicographic supremum on `(resetAt, horizon)` among windows with known reset times. -/
def pickMaxKnown (best : WindowKey × Int) : List (WindowKey × WindowSlot) → WindowKey × Int
  | [] => best
  | (k, w) :: rest =>
    match w.reset with
    | .atSec t =>
      let best' :=
        if t > best.2 || (t == best.2 && k.horizon > best.1.horizon) then
          (k, t)
        else
          best
      pickMaxKnown best' rest
    | _ => pickMaxKnown best rest

/-- Fallback blocker selection when any blocking window has unknown reset:
    largest horizon wins, and `unblockAt` is strictly `none` (zero fabrication). -/
def pickMaxHorizon (best : WindowKey) : List (WindowKey × WindowSlot) → WindowKey
  | [] => best
  | (k, _) :: rest =>
    let best' := if k.horizon > best.horizon then k else best
    pickMaxHorizon best' rest

def computeBlocking (bs : List (WindowKey × WindowSlot)) : Option WindowKey × Option Int :=
  match bs with
  | [] => (none, none)
  | (k0, w0) :: rest =>
    if bs.all (fun p => p.2.reset.atOpt.isSome) then
      match w0.reset with
      | .atSec t0 =>
        let (bk, bt) := pickMaxKnown (k0, t0) rest
        (some bk, some bt)
      | _ => (some (pickMaxHorizon k0 rest), none)
    else
      (some (pickMaxHorizon k0 rest), none)

structure AvailabilityResult where
  available : Bool
  state : AvailState
  stale : Bool
  evaluatedKeys : List WindowKey
  blockingKeys : List WindowKey
  blockedBy : Option WindowKey
  unblockAt : Option Int
  deriving DecidableEq, Repr

structure QueryEval where
  kind : TargetKind
  availability : AvailabilityResult
  windows : List (WindowKey × Option WindowSlot)
  deriving DecidableEq, Repr

/-- Evaluates subscription availability strictly over ALL windows (`WindowKey.all`),
    while projecting only `req` into the displayed `windows` payload. -/
def evalSubAvailability (t : SubTarget) (now : Int) (strictFresh : Bool) : AvailabilityResult :=
  let evals := t.evaluatedWindows
  let blocks := t.blockingWindows
  let (blockedBy, unblockAt) := computeBlocking blocks
  let stale := t.isStale now
  let (avail, st) :=
    if !t.enabled then
      (false, AvailState.disabled)
    else
      match t.status with
      | .authExpired  => (false, AvailState.authExpired)
      | .rateLimited  => (false, AvailState.rateLimited)
      | .adapterError => (false, AvailState.err)
      | .healthy | .staleCache =>
        if t.observedAt.isNone || evals.isEmpty then
          (false, AvailState.unknown)
        else if !blocks.isEmpty then
          (false, AvailState.exhausted)
        else if t.hasInvalidWindow then
          (false, AvailState.unknown)
        else if stale && strictFresh then
          (false, AvailState.stale)
        else
          (true, AvailState.available)
  { available := avail
    state := st
    stale := stale
    evaluatedKeys := evals.map Prod.fst
    blockingKeys := blocks.map Prod.fst
    blockedBy := blockedBy
    unblockAt := unblockAt }

def evalSub (t : SubTarget) (req : List WindowKey) (now : Int) (strictFresh : Bool) : QueryEval :=
  { kind := .subscription
    availability := evalSubAvailability t now strictFresh
    windows := req.map (fun k => (k, t.getSlot k)) }

/-! ### Balance & CreditPool Orthogonality -/

structure BalanceTarget where
  id : String
  enabled : Bool
  status : SnapStatus
  observedAt : Option Int
  validBalance : Bool
  remainingMinor : Nat
  deriving DecidableEq, Repr

def evalBalance (b : BalanceTarget) (strictFresh : Bool) : QueryEval :=
  let stale := b.status == .staleCache
  let (avail, st) :=
    if !b.enabled then
      (false, AvailState.disabled)
    else
      match b.status with
      | .authExpired  => (false, AvailState.authExpired)
      | .rateLimited  => (false, AvailState.rateLimited)
      | .adapterError => (false, AvailState.err)
      | .healthy | .staleCache =>
        if b.observedAt.isNone then
          (false, AvailState.unknown)
        else if !b.validBalance then
          (false, AvailState.unknown)
        else if b.remainingMinor == 0 then
          (false, AvailState.exhausted)
        else if stale && strictFresh then
          (false, AvailState.stale)
        else
          (true, AvailState.available)
  { kind := .balance
    availability :=
      { available := avail
        state := st
        stale := stale
        evaluatedKeys := []
        blockingKeys := []
        blockedBy := none
        unblockAt := none }
    windows := [] }

structure CreditPoolQueryInput where
  poolId : String
  recordedAt : Option Int
  remainingMinor : Option Nat
  stale : Bool
  pastExpiry : Bool
  deriving DecidableEq, Repr

def evalCreditPoolTarget (c : CreditPoolQueryInput) (strictFresh : Bool) : QueryEval :=
  let (avail, st) :=
    match c.recordedAt, c.remainingMinor with
    | none, _ | _, none => (false, AvailState.unknown)
    | some _, some 0 => (false, AvailState.exhausted)
    | some _, some (_ + 1) =>
      if c.pastExpiry then
        (false, AvailState.stale)
      else if c.stale && strictFresh then
        (false, AvailState.stale)
      else
        (true, AvailState.available)
  { kind := .creditPool
    availability :=
      { available := avail
        state := st
        stale := c.stale || c.pastExpiry
        evaluatedKeys := []
        blockingKeys := []
        blockedBy := none
        unblockAt := none }
    windows := [] }

/-- Ghost subscription-row guard: an account with no subscription windows and at least
    one balance meter skips emitting a phantom `main` subscription row. -/
def shouldEmitSubscriptionRow (hasSubWin hasBalance : Bool) : Bool :=
  hasSubWin || !hasBalance

/-! ### Helper Lemmas -/

private theorem pickMaxKnown_ge_init (best : WindowKey × Int) (xs : List (WindowKey × WindowSlot)) :
    best.2 ≤ (pickMaxKnown best xs).2 := by
  induction xs generalizing best with
  | nil =>
    simp [pickMaxKnown]
  | cons hd tl ih =>
    rcases hd with ⟨k, w⟩
    simp only [pickMaxKnown]
    cases hr : w.reset with
    | atSec t =>
      dsimp only
      split
      · rename_i hcond
        have hle : best.2 ≤ t := by
          simp only [Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq] at hcond
          rcases hcond with hgt | ⟨heq, _⟩
          · omega
          · omega
        exact Int.le_trans hle (ih (k, t))
      · exact ih best
    | unknown => exact ih best
    | none => exact ih best

private theorem pickMaxKnown_ge_mem (best : WindowKey × Int) (xs : List (WindowKey × WindowSlot)) :
    ∀ p ∈ xs, ∀ t, p.2.reset = .atSec t → t ≤ (pickMaxKnown best xs).2 := by
  induction xs generalizing best with
  | nil =>
    intro p hp
    cases hp
  | cons hd tl ih =>
    intro p hp t ht
    rcases hd with ⟨k, w⟩
    simp only [pickMaxKnown]
    cases hr : w.reset with
    | atSec t1 =>
      dsimp only
      cases hp with
      | head =>
        simp only [hr, ResetSpec.atSec.injEq] at ht
        subst ht
        split
        · exact pickMaxKnown_ge_init (k, t1) tl
        · rename_i hnot
          have hle : t1 ≤ best.2 := by
            simp only [Bool.or_eq_true, Bool.and_eq_true, decide_eq_true_eq, beq_iff_eq,
              not_or, not_and] at hnot
            omega
          exact Int.le_trans hle (pickMaxKnown_ge_init best tl)
      | tail _ hmem =>
        split
        · exact ih (k, t1) p hmem t ht
        · exact ih best p hmem t ht
    | unknown =>
      cases hp with
      | head => simp [hr] at ht
      | tail _ hmem => exact ih best p hmem t ht
    | none =>
      cases hp with
      | head => simp [hr] at ht
      | tail _ hmem => exact ih best p hmem t ht

private theorem pickMaxKnown_witness (best : WindowKey × Int) (xs : List (WindowKey × WindowSlot)) :
    (pickMaxKnown best xs).2 = best.2 ∨
      ∃ p ∈ xs, p.2.reset = .atSec (pickMaxKnown best xs).2 := by
  induction xs generalizing best with
  | nil =>
    left; rfl
  | cons hd tl ih =>
    rcases hd with ⟨k, w⟩
    simp only [pickMaxKnown]
    cases hr : w.reset with
    | atSec t1 =>
      dsimp only
      split
      · rcases ih (k, t1) with heq | ⟨p, hp, hres⟩
        · right
          refine ⟨(k, w), List.Mem.head tl, ?_⟩
          simp [hr, heq]
        · right
          exact ⟨p, List.Mem.tail (k, w) hp, hres⟩
      · rcases ih best with heq | ⟨p, hp, hres⟩
        · left; exact heq
        · right; exact ⟨p, List.Mem.tail (k, w) hp, hres⟩
    | unknown =>
      rcases ih best with heq | ⟨p, hp, hres⟩
      · left; exact heq
      · right; exact ⟨p, List.Mem.tail (k, w) hp, hres⟩
    | none =>
      rcases ih best with heq | ⟨p, hp, hres⟩
      · left; exact heq
      · right; exact ⟨p, List.Mem.tail (k, w) hp, hres⟩

/-! ### Flagship Theorems (Subsystem 1) -/

/-- **Projection Invariance**: Requesting a strict subset of windows (e.g. `--windows 5h,1w`)
    NEVER changes availability, state, staleness, blocking windows, or `unblockAt`. -/
theorem projection_invariance (t : SubTarget) (req : List WindowKey) (now : Int) (strictFresh : Bool) :
    (evalSub t req now strictFresh).availability =
      (evalSub t WindowKey.all now strictFresh).availability := by
  rfl

/-- **Conjunctive Availability Law**: A subscription target is available iff it is enabled,
    has status `healthy` or `staleCache`, has an observation, has at least one window,
    EVERY window across `{5h, 1w, 1m}` is valid and has positive remaining capacity,
    and `strictFresh` is not violated by staleness. -/
theorem conjunctive_availability_iff (t : SubTarget) (req : List WindowKey) (now : Int) (strictFresh : Bool) :
    (evalSub t req now strictFresh).availability.available = true ↔
      t.enabled = true ∧
      (t.status = .healthy ∨ t.status = .staleCache) ∧
      t.observedAt.isSome = true ∧
      t.evaluatedWindows ≠ [] ∧
      (∀ p ∈ t.evaluatedWindows, p.2.valid = true ∧ p.2.remainingBps > 0) ∧
      (strictFresh = true → t.isStale now = false) := by
  unfold evalSub evalSubAvailability
  dsimp only
  cases hen : t.enabled with
  | false =>
    simp
  | true =>
    cases hst : t.status with
    | authExpired => simp
    | rateLimited => simp
    | adapterError => simp
    | healthy | staleCache =>
      simp only [Bool.not_true, Bool.false_eq_true, ↓reduceIte, true_and]
      have hblock_empty :
          t.blockingWindows.isEmpty = true ↔ ∀ p ∈ t.evaluatedWindows, p.2.exhausted = false := by
        unfold SubTarget.blockingWindows
        rw [List.isEmpty_eq_true]
        constructor
        · intro hnil p hp
          cases hexh : p.2.exhausted with
          | false => rfl
          | true =>
            have hmem : p ∈ t.evaluatedWindows.filter (fun p => p.2.exhausted) :=
              List.mem_filter.mpr ⟨hp, hexh⟩
            rw [hnil] at hmem
            cases hmem
        · intro hall
          cases hflt : t.evaluatedWindows.filter (fun p => p.2.exhausted) with
          | nil => rfl
          | cons hd tl =>
            have hmem : hd ∈ t.evaluatedWindows.filter (fun p => p.2.exhausted) := by
              rw [hflt]; exact List.Mem.head tl
            rcases List.mem_filter.mp hmem with ⟨hp, hexh⟩
            have hf := hall hd hp
            rw [hf] at hexh
            cases hexh
      have hinv_false :
          t.hasInvalidWindow = false ↔ ∀ p ∈ t.evaluatedWindows, p.2.valid = true := by
        unfold SubTarget.hasInvalidWindow
        constructor
        · intro h p hp
          cases hv : p.2.valid with
          | true => rfl
          | false =>
            have hany : t.evaluatedWindows.any (fun p => !p.2.valid) = true :=
              List.any_eq_true.mpr ⟨p, hp, by simp [hv]⟩
            rw [hany] at h
            cases h
        · intro hall
          cases hany : t.evaluatedWindows.any (fun p => !p.2.valid) with
          | false => rfl
          | true =>
            rcases List.any_eq_true.mp hany with ⟨p, hp, hnv⟩
            have hv := hall p hp
            simp [hv] at hnv
      have hobs_ne : (t.observedAt.isNone || t.evaluatedWindows.isEmpty) = false ↔
          t.observedAt.isSome = true ∧ t.evaluatedWindows ≠ [] := by
        cases hobs : t.observedAt <;> cases hev : t.evaluatedWindows <;> simp
      constructor
      · intro h
        split at h
        · cases h
        · rename_i hnoobs
          split at h
          · cases h
          · rename_i hnoblock
            split at h
            · cases h
            · rename_i hnoinv
              split at h
              · cases h
              · rename_i hnostale
                have hnoobs' : (t.observedAt.isNone || t.evaluatedWindows.isEmpty) = false := by
                  cases h1 : (t.observedAt.isNone || t.evaluatedWindows.isEmpty) with
                  | false => rfl
                  | true => exact absurd h1 hnoobs
                rcases hobs_ne.mp hnoobs' with ⟨hobsSome, hevNe⟩
                have hblkTrue : t.blockingWindows.isEmpty = true := by
                  cases h1 : t.blockingWindows.isEmpty with
                  | true => rfl
                  | false => simp [h1] at hnoblock
                have hinvFalse : t.hasInvalidWindow = false := by
                  cases h1 : t.hasInvalidWindow with
                  | false => rfl
                  | true => exact absurd h1 hnoinv
                have hallValid := hinv_false.mp hinvFalse
                have hallNotExh := hblock_empty.mp hblkTrue
                refine ⟨by simp, hobsSome, hevNe, ?_, ?_⟩
                · intro p hp
                  have hv := hallValid p hp
                  have hne := hallNotExh p hp
                  unfold WindowSlot.exhausted at hne
                  simp [hv] at hne
                  exact ⟨hv, Nat.pos_of_ne_zero hne⟩
                · intro hsf
                  cases hst' : t.isStale now with
                  | false => rfl
                  | true => simp [hst', hsf] at hnostale
      · rintro ⟨_, hobsSome, hevNe, hallGood, hfresh⟩
        have hnoobs : (t.observedAt.isNone || t.evaluatedWindows.isEmpty) = false :=
          hobs_ne.mpr ⟨hobsSome, hevNe⟩
        have hblkTrue : t.blockingWindows.isEmpty = true := by
          apply hblock_empty.mpr
          intro p hp
          rcases hallGood p hp with ⟨hv, hpos⟩
          unfold WindowSlot.exhausted
          simp [hv]
          omega
        have hinvFalse : t.hasInvalidWindow = false := by
          apply hinv_false.mpr
          intro p hp
          exact (hallGood p hp).1
        have hnotStaleStrict : (t.isStale now && strictFresh) = false := by
          cases strictFresh with
          | false => simp
          | true => simp [hfresh rfl]
        simp [hnoobs, hblkTrue, hinvFalse, hnotStaleStrict]

/-- A hidden exhausted `1m` window blocks availability even when querying only `[5h, 1w]`. -/
theorem hidden_exhausted_window_still_blocks (t : SubTarget) (w : WindowSlot)
    (now : Int) (strictFresh : Bool)
    (h1m : t.win1m = some w) (_hv : w.valid = true) (hzero : w.remainingBps = 0) :
    (evalSub t [.fiveH, .oneW] now strictFresh).availability.available = false := by
  cases hav : (evalSub t [.fiveH, .oneW] now strictFresh).availability.available with
  | false => rfl
  | true =>
    have hiff := (conjunctive_availability_iff t [.fiveH, .oneW] now strictFresh).mp hav
    have hmem : (WindowKey.oneM, w) ∈ t.evaluatedWindows := by
      unfold SubTarget.evaluatedWindows
      simp [h1m]
    have hpos := (hiff.2.2.2.2.1 (WindowKey.oneM, w) hmem).2
    dsimp only at hpos
    omega

/-- **Q5 Conservative Exhausted Past Reset**: A valid window at `remainingBps = 0` whose
    `reset_at <= now` STILL renders the target unavailable (`available = false`) and
    `state = .exhausted` until a fresh upstream sample arrives. -/
theorem conservative_exhausted_past_reset (t : SubTarget) (w : WindowSlot)
    (resetAt now : Int) (req : List WindowKey) (strictFresh : Bool)
    (hen : t.enabled = true)
    (hst : t.status = .healthy ∨ t.status = .staleCache)
    (hobs : t.observedAt.isSome = true)
    (h5h : t.win5h = some w)
    (hv : w.valid = true)
    (hzero : w.remainingBps = 0)
    (_hreset : w.reset = .atSec resetAt)
    (_hpast : resetAt ≤ now) :
    (evalSub t req now strictFresh).availability.available = false ∧
    (evalSub t req now strictFresh).availability.state = .exhausted := by
  have hmem : (WindowKey.fiveH, w) ∈ t.evaluatedWindows := by
    unfold SubTarget.evaluatedWindows
    simp [h5h]
  have hevNonEmpty : t.evaluatedWindows.isEmpty = false := by
    cases h : t.evaluatedWindows with
    | nil => rw [h] at hmem; cases hmem
    | cons _ _ => rfl
  have hexh : w.exhausted = true := by
    unfold WindowSlot.exhausted
    simp [hv, hzero]
  have hblkMem : (WindowKey.fiveH, w) ∈ t.blockingWindows := by
    unfold SubTarget.blockingWindows
    exact List.mem_filter.mpr ⟨hmem, hexh⟩
  have hblkNonEmpty : t.blockingWindows.isEmpty = false := by
    cases h : t.blockingWindows with
    | nil => rw [h] at hblkMem; cases hblkMem
    | cons _ _ => rfl
  have hobsNone : t.observedAt.isNone = false := by
    cases h : t.observedAt <;> simp_all
  unfold evalSub evalSubAvailability
  dsimp only
  rcases hst with hst | hst <;> simp [hen, hst, hobsNone, hevNonEmpty, hblkNonEmpty]

/-- **Blocking Supremum Soundness**: When blocking windows exist and every blocking window
    has a known reset timestamp, `unblockAt` is `some m` where `m` is the exact supremum
    (upper bound and attained maximum) over all blocking window reset timestamps. -/
theorem blocker_supremum_sound (t : SubTarget) (req : List WindowKey) (now : Int) (strictFresh : Bool)
    (hNe : t.blockingWindows ≠ [])
    (hAll : ∀ p ∈ t.blockingWindows, p.2.reset.atOpt.isSome = true) :
    ∃ m : Int,
      (evalSub t req now strictFresh).availability.unblockAt = some m ∧
      (∀ p ∈ t.blockingWindows, ∀ rt, p.2.reset = .atSec rt → rt ≤ m) ∧
      (∃ p ∈ t.blockingWindows, p.2.reset = .atSec m) := by
  unfold evalSub evalSubAvailability
  dsimp only
  cases hbs : t.blockingWindows with
  | nil => exact absurd hbs hNe
  | cons hd tl =>
    rcases hd with ⟨k0, w0⟩
    have hAllCons : ∀ p ∈ (k0, w0) :: tl, p.2.reset.atOpt.isSome = true := by
      rw [← hbs]; exact hAll
    have hallBool : ((k0, w0) :: tl).all (fun p => p.2.reset.atOpt.isSome) = true := by
      exact List.all_eq_true.mpr hAllCons
    have hw0Some : w0.reset.atOpt.isSome = true := hAllCons (k0, w0) (List.Mem.head tl)
    cases hr0 : w0.reset with
    | unknown => simp [hr0, ResetSpec.atOpt] at hw0Some
    | none => simp [hr0, ResetSpec.atOpt] at hw0Some
    | atSec t0 =>
      refine ⟨(pickMaxKnown (k0, t0) tl).2, ?_, ?_, ?_⟩
      · simp [computeBlocking, hallBool, hr0]
      · intro p hp rt hrt
        cases hp with
        | head =>
          simp only [hr0, ResetSpec.atSec.injEq] at hrt
          subst hrt
          exact pickMaxKnown_ge_init (k0, t0) tl
        | tail _ hmem =>
          exact pickMaxKnown_ge_mem (k0, t0) tl p hmem rt hrt
      · rcases pickMaxKnown_witness (k0, t0) tl with heq | ⟨p, hp, hres⟩
        · exact ⟨(k0, w0), List.Mem.head tl, by simp [hr0, heq]⟩
        · exact ⟨p, List.Mem.tail (k0, w0) hp, hres⟩

/-- **Blocking Zero-Fabrication**: If ANY blocking window has an unknown or absent reset
    timestamp, `unblockAt` is strictly `none` (never fabricated). -/
theorem blocker_unknown_no_fabrication (t : SubTarget) (req : List WindowKey) (now : Int) (strictFresh : Bool)
    (hUnk : ∃ p ∈ t.blockingWindows, p.2.reset.atOpt = none) :
    (evalSub t req now strictFresh).availability.unblockAt = none := by
  unfold evalSub evalSubAvailability
  dsimp only
  cases hbs : t.blockingWindows with
  | nil =>
    rcases hUnk with ⟨p, hp, _⟩
    rw [hbs] at hp
    cases hp
  | cons hd tl =>
    rcases hd with ⟨k0, w0⟩
    rcases hUnk with ⟨p, hp, hnone⟩
    rw [hbs] at hp
    have hallFalse : ((k0, w0) :: tl).all (fun q => q.2.reset.atOpt.isSome) = false := by
      cases hall : ((k0, w0) :: tl).all (fun q => q.2.reset.atOpt.isSome) with
      | false => rfl
      | true =>
        have hsome := List.all_eq_true.mp hall p hp
        simp [hnone] at hsome
    simp [computeBlocking, hallFalse]

/-- **Monotonicity (Strict Freshness)**: Enabling `strictFresh` can never flip
    unavailable (`false`) to available (`true`). -/
theorem strict_fresh_monotone (t : SubTarget) (req : List WindowKey) (now : Int) :
    (evalSub t req now true).availability.available = true →
    (evalSub t req now false).availability.available = true := by
  intro h
  have hiff := (conjunctive_availability_iff t req now true).mp h
  apply (conjunctive_availability_iff t req now false).mpr
  refine ⟨hiff.1, hiff.2.1, hiff.2.2.1, hiff.2.2.2.1, hiff.2.2.2.2.1, ?_⟩
  intro hf; cases hf

/-- Pointwise remaining-capacity preorder on optional window slots (same structure/reset/validity). -/
def SlotLe : Option WindowSlot → Option WindowSlot → Prop
  | none, none => True
  | some a, some b => a.valid = b.valid ∧ a.reset = b.reset ∧ a.remainingBps ≤ b.remainingBps
  | _, _ => False

def SubTargetLe (t1 t2 : SubTarget) : Prop :=
  t1.enabled = t2.enabled ∧
  t1.status = t2.status ∧
  t1.observedAt = t2.observedAt ∧
  SlotLe t1.win5h t2.win5h ∧
  SlotLe t1.win1w t2.win1w ∧
  SlotLe t1.win1m t2.win1m

private theorem mem_evaluatedWindows_iff (t : SubTarget) (k : WindowKey) (w : WindowSlot) :
    (k, w) ∈ t.evaluatedWindows ↔ t.getSlot k = some w := by
  unfold SubTarget.evaluatedWindows SubTarget.getSlot
  cases k <;>
    cases h5 : t.win5h <;> cases hW : t.win1w <;> cases hM : t.win1m <;> simp [h5, hW, hM, eq_comm]

/-- **Monotonicity (Decreasing Remaining Capacity)**: Lowering remaining capacity on any
    subset of windows can NEVER flip `available` from `false` to `true` (equivalently,
    `t1 ≤ t2` and `t1` available implies `t2` available). -/
theorem decreasing_remaining_monotone (t1 t2 : SubTarget) (req : List WindowKey)
    (now : Int) (strictFresh : Bool)
    (hle : SubTargetLe t1 t2) :
    (evalSub t1 req now strictFresh).availability.available = true →
    (evalSub t2 req now strictFresh).availability.available = true := by
  rcases hle with ⟨hen, hst, hobs, h5, hW, hM⟩
  have hslot : ∀ k : WindowKey, SlotLe (t1.getSlot k) (t2.getSlot k) := by
    intro k; cases k <;> assumption
  intro h1
  have hiff := (conjunctive_availability_iff t1 req now strictFresh).mp h1
  rcases hiff with ⟨hen1, hst1, hobs1, hne1, hall1, hfresh1⟩
  have hStaleEq : t1.isStale now = t2.isStale now := by
    unfold SubTarget.isStale SubTarget.evaluatedWindows
    rw [hst]
    cases hw51 : t1.win5h <;> cases hw52 : t2.win5h <;>
    cases hwW1 : t1.win1w <;> cases hwW2 : t2.win1w <;>
    cases hwM1 : t1.win1m <;> cases hwM2 : t2.win1m <;>
    simp [SlotLe, hw51, hw52, hwW1, hwW2, hwM1, hwM2] at h5 hW hM ⊢ <;>
    simp_all
  apply (conjunctive_availability_iff t2 req now strictFresh).mpr
  refine ⟨by rw [← hen]; exact hen1, by rw [← hst]; exact hst1,
          by rw [← hobs]; exact hobs1, ?_, ?_, ?_⟩
  · unfold SubTarget.evaluatedWindows at hne1 ⊢
    cases hw51 : t1.win5h <;> cases hw52 : t2.win5h <;>
    cases hwW1 : t1.win1w <;> cases hwW2 : t2.win1w <;>
    cases hwM1 : t1.win1m <;> cases hwM2 : t2.win1m <;>
    simp [SlotLe, hw51, hw52, hwW1, hwW2, hwM1, hwM2] at h5 hW hM hne1 ⊢
  · intro p hp
    rcases p with ⟨k, w2⟩
    have h2 : t2.getSlot k = some w2 := (mem_evaluatedWindows_iff t2 k w2).mp hp
    have hsl := hslot k
    cases h1s : t1.getSlot k with
    | none =>
      rw [h1s, h2] at hsl
      exact False.elim hsl
    | some w1 =>
      rw [h1s, h2] at hsl
      unfold SlotLe at hsl
      have hmem1 : (k, w1) ∈ t1.evaluatedWindows := (mem_evaluatedWindows_iff t1 k w1).mpr h1s
      have hgood1 := hall1 (k, w1) hmem1
      dsimp only at hgood1 ⊢
      exact ⟨by rw [← hsl.1]; exact hgood1.1, by omega⟩
  · intro hsf
    rw [← hStaleEq]
    exact hfresh1 hsf

/-- **Orthogonality**: Both `Balance` and `CreditPool` evaluations strictly carry empty
    subscription window lists (`windows = []`). -/
theorem non_subscription_targets_have_empty_windows
    (b : BalanceTarget) (c : CreditPoolQueryInput) (strictFresh : Bool) :
    (evalBalance b strictFresh).kind = .balance ∧
    (evalBalance b strictFresh).windows = [] ∧
    (evalCreditPoolTarget c strictFresh).kind = .creditPool ∧
    (evalCreditPoolTarget c strictFresh).windows = [] := by
  exact ⟨rfl, rfl, rfl, rfl⟩

/-- Balance-only accounts skip emitting a phantom `main` subscription row. -/
theorem balance_only_skips_ghost_subscription :
    shouldEmitSubscriptionRow false true = false := by
  rfl

/-! ### Routing Preorder & Sort Soundness -/

inductive QuerySort where
  | order
  | reset
  | remaining
  deriving DecidableEq, Repr, BEq

structure RoutableTarget where
  id : String
  available : Bool
  effectiveRemainingBps : Option Nat
  upcomingInstant : Option Int
  unblockAt : Option Int
  origIndex : Nat
  deriving DecidableEq, Repr

def cmpOptIntAsc : Option Int → Option Int → Ordering
  | some a, some b => compare a b
  | some _, none   => .lt
  | none,   some _ => .gt
  | none,   none   => .eq

def cmpOptNatDesc : Option Nat → Option Nat → Ordering
  | some a, some b => compare b a
  | some _, none   => .lt
  | none,   some _ => .gt
  | none,   none   => .eq

def cmpAvailFirst (a b : Bool) : Ordering :=
  match a, b with
  | true,  false => .lt
  | false, true  => .gt
  | _,     _     => .eq

def cmpTargets (sort : QuerySort) (a b : RoutableTarget) : Ordering :=
  match sort with
  | .order => compare a.origIndex b.origIndex
  | .reset =>
    match cmpAvailFirst a.available b.available with
    | .eq =>
      if a.available then
        match cmpOptIntAsc a.upcomingInstant b.upcomingInstant with
        | .eq =>
          match cmpOptNatDesc a.effectiveRemainingBps b.effectiveRemainingBps with
          | .eq => compare a.origIndex b.origIndex
          | ord => ord
        | ord => ord
      else
        match cmpOptIntAsc a.unblockAt b.unblockAt with
        | .eq => compare a.origIndex b.origIndex
        | ord => ord
    | ord => ord
  | .remaining =>
    match cmpAvailFirst a.available b.available with
    | .eq =>
      match cmpOptNatDesc a.effectiveRemainingBps b.effectiveRemainingBps with
      | .eq =>
        match cmpOptIntAsc a.upcomingInstant b.upcomingInstant with
        | .eq => compare a.origIndex b.origIndex
        | ord => ord
      | ord => ord
    | ord => ord

def leTarget (sort : QuerySort) (a b : RoutableTarget) : Bool :=
  cmpTargets sort a b != .gt

def insertTarget (sort : QuerySort) (x : RoutableTarget) : List RoutableTarget → List RoutableTarget
  | [] => [x]
  | y :: ys => if leTarget sort x y then x :: y :: ys else y :: insertTarget sort x ys

def sortTargets (sort : QuerySort) : List RoutableTarget → List RoutableTarget
  | [] => []
  | x :: xs => insertTarget sort x (sortTargets sort xs)

def recommendedTarget (xs : List RoutableTarget) : Option String :=
  (xs.find? (fun t => t.available)).map (fun t => t.id)

/-- Under `Reset` or `Remaining` sorting, every available target strictly precedes
    every unavailable target. -/
theorem routing_available_strictly_precedes_unavailable
    (sort : QuerySort) (hSort : sort = .reset ∨ sort = .remaining)
    (a b : RoutableTarget) (ha : a.available = true) (hb : b.available = false) :
    cmpTargets sort a b = .lt := by
  rcases hSort with rfl | rfl <;> simp [cmpTargets, cmpAvailFirst, ha, hb]

/-- Predicate asserting that no unavailable target precedes any available target. -/
def AvailPrefix : List RoutableTarget → Prop
  | [] => True
  | x :: xs =>
    (x.available = false → ∀ y ∈ xs, y.available = false) ∧ AvailPrefix xs

private theorem mem_insertTarget {sort : QuerySort} {x z : RoutableTarget}
    {xs : List RoutableTarget} :
    z ∈ insertTarget sort x xs ↔ z = x ∨ z ∈ xs := by
  induction xs with
  | nil => simp [insertTarget]
  | cons y ys ih =>
    simp only [insertTarget]
    split
    · simp
    · simp [ih, or_left_comm]

private theorem mem_sortTargets {sort : QuerySort} {z : RoutableTarget}
    {xs : List RoutableTarget} :
    z ∈ sortTargets sort xs ↔ z ∈ xs := by
  induction xs with
  | nil => simp [sortTargets]
  | cons x xs ih =>
    simp [sortTargets, mem_insertTarget, ih]

private theorem leTarget_avail_unavail {sort : QuerySort}
    (hSort : sort = .reset ∨ sort = .remaining)
    {a b : RoutableTarget} (ha : a.available = true) (hb : b.available = false) :
    leTarget sort a b = true ∧ leTarget sort b a = false := by
  rcases hSort with rfl | rfl <;>
    simp only [leTarget, cmpTargets, cmpAvailFirst, ha, hb] <;> decide

private theorem insertTarget_preserves_availPrefix {sort : QuerySort}
    (hSort : sort = .reset ∨ sort = .remaining)
    (x : RoutableTarget) (xs : List RoutableTarget) (hxs : AvailPrefix xs) :
    AvailPrefix (insertTarget sort x xs) := by
  induction xs with
  | nil =>
    simp [insertTarget, AvailPrefix]
  | cons y ys ih =>
    rcases hxs with ⟨hy, hys⟩
    simp only [insertTarget]
    cases hle : leTarget sort x y with
    | true =>
      simp only [↓reduceIte, AvailPrefix]
      refine ⟨?_, hy, hys⟩
      intro hx z hz
      cases hz with
      | head =>
        cases hyv : y.available with
        | false => rfl
        | true =>
          have hfalse := (leTarget_avail_unavail hSort hyv hx).2
          rw [hfalse] at hle
          cases hle
      | tail _ hmem =>
        cases hyv : y.available with
        | false => exact hy hyv z hmem
        | true =>
          have hfalse := (leTarget_avail_unavail hSort hyv hx).2
          rw [hfalse] at hle
          cases hle
    | false =>
      simp only [Bool.false_eq_true, ↓reduceIte, AvailPrefix]
      refine ⟨?_, ih hys⟩
      intro hyv z hz
      rcases mem_insertTarget.mp hz with hzx | hmem
      · subst hzx
        cases hxv : z.available with
        | false => rfl
        | true =>
          have htrue := (leTarget_avail_unavail hSort hxv hyv).1
          rw [htrue] at hle
          cases hle
      · exact hy hyv z hmem

/-- **Sorted Available Prefix**: Under `Reset` or `Remaining` sort, all available targets
    form a strict prefix before all unavailable targets. -/
theorem sorted_available_prefix (sort : QuerySort) (hSort : sort = .reset ∨ sort = .remaining)
    (xs : List RoutableTarget) :
    AvailPrefix (sortTargets sort xs) := by
  induction xs with
  | nil => trivial
  | cons x xs ih =>
    exact insertTarget_preserves_availPrefix hSort x (sortTargets sort xs) ih

/-- **Recommendation Soundness**: Under `Reset` or `Remaining` sort, whenever at least one
    target is available, the sorted head is available and equals `recommendedTarget`. -/
theorem recommended_is_available_head (sort : QuerySort)
    (hSort : sort = .reset ∨ sort = .remaining)
    (xs : List RoutableTarget)
    (hHas : ∃ t ∈ xs, t.available = true) :
    ∃ hd tl,
      sortTargets sort xs = hd :: tl ∧
      hd.available = true ∧
      recommendedTarget (sortTargets sort xs) = some hd.id := by
  have hpre := sorted_available_prefix sort hSort xs
  rcases hHas with ⟨t, ht, htAvail⟩
  have htSorted : t ∈ sortTargets sort xs := mem_sortTargets.mpr ht
  cases hsorted : sortTargets sort xs with
  | nil =>
    rw [hsorted] at htSorted
    cases htSorted
  | cons hd tl =>
    rw [hsorted] at hpre htSorted
    have hdAvail : hd.available = true := by
      cases hda : hd.available with
      | true => rfl
      | false =>
        cases htSorted with
        | head => rw [hda] at htAvail; cases htAvail
        | tail _ hmem =>
          have htf := hpre.1 hda t hmem
          rw [htf] at htAvail
          cases htAvail
    exact ⟨hd, tl, rfl, hdAvail, by simp [recommendedTarget, hdAvail]⟩

end QuotaMochi.QueryLattice
