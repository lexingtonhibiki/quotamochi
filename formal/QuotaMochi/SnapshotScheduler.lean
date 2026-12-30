import QuotaMochi.QueryLattice

namespace QuotaMochi.SnapshotScheduler

open QuotaMochi.QueryLattice (SnapStatus)

/-!
# Subsystem 3 — Snapshot State Machine & Event-Driven Scheduler

Formal specification and machine-checked proofs for:
- `crates/quota-core/src/state_machine.rs`
- `crates/quota-adapters/src/scheduler.rs`
- Locked decision **Q4** (`DisplayEntry.short_alias` orthogonal to `Account.alias`, RC-6 zero probes)

Key theorems:
- `applyOutcome_preserves_valid`
- `future_skew_forces_stale_regardless_of_ttl`
- `ttl_expiry_forces_stale_even_at_max_revision`
- `applyStaleness_idempotent`
- `applyStaleness_non_healthy_none`
- `auth_expired_non_external_pauses`
- `auth_expired_external_backoff_bounded`
- `extBackoffSecs_bounds_and_cap`
- `extBackoffSecs_monotone`
- `reset_credential_unpauses`
- `event_driven_tight_stale_boundary`
- `idle_scheduler_zero_wakeups`
- `metadata_edit_zero_probes`
- `metadata_edit_commutes_with_poll_step`
- `short_alias_orthogonal_to_account_alias`
-/

def MAX_REVISION : Nat := 9007199254740991
def MAX_CLOCK_SKEW_SECS : Int := 300

structure AccountMeta where
  id : String
  provider : String
  deriving DecidableEq, Repr

structure Snap where
  revision : Nat
  accountId : String
  provider : String
  status : SnapStatus
  observedAt : Option Int
  attemptedAt : Option Int
  retryAt : Option Int
  problem : Option String
  metersCount : Nat
  modelUsageCount : Nat
  deriving DecidableEq, Repr

/-- Core snapshot validity invariant enforced across storage & IPC boundaries. -/
def ValidSnap (s : Snap) : Prop :=
  1 ≤ s.revision ∧
  s.revision ≤ MAX_REVISION ∧
  (s.status = .healthy ↔
    (s.observedAt.isSome = true ∧
     s.attemptedAt.isSome = true ∧
     s.retryAt = none ∧
     s.problem = none)) ∧
  (s.status = .staleCache → s.observedAt.isSome = true) ∧
  (s.status = .rateLimited → s.retryAt.isSome = true) ∧
  (s.status ≠ .healthy → s.problem.isSome = true) ∧
  (s.observedAt = none → s.metersCount = 0 ∧ s.modelUsageCount = 0)

inductive FetchOutcome where
  | success (snap : Snap)
  | transientError (code : String) (attemptedAt : Int)
  | rateLimited (code : String) (attemptedAt : Int) (retryAt : Int)
  | authExpired (code : String) (attemptedAt : Int)
  | adapterError (code : String) (attemptedAt : Int) (preserveHistory : Bool)
  deriving DecidableEq, Repr

def sanitizeProblem (code : String) : String :=
  if code.isEmpty then "adapter_error" else code

def prevMatchOf (prev : Option Snap) (acc : AccountMeta) : Option Snap :=
  match prev with
  | some s => if s.accountId == acc.id then some s else none
  | none   => none

def nextRevOf (prev : Option Snap) (acc : AccountMeta) : Nat :=
  match prevMatchOf prev acc with
  | some s => s.revision + 1
  | none   => 1

def histOf (prev : Option Snap) (acc : AccountMeta) : Option Snap :=
  match prevMatchOf prev acc with
  | some s => if s.provider == acc.provider && s.observedAt.isSome then some s else none
  | none   => none

/-- Pure model of `crates/quota-core/src/state_machine.rs::apply_outcome`. -/
def applyOutcome (prev : Option Snap) (acc : AccountMeta) (out : FetchOutcome) :
    Except String Snap :=
  let nextRev := nextRevOf prev acc
  if nextRev > MAX_REVISION then
    .error "max_revision_exceeded"
  else
    match out with
    | .success s =>
      if s.status = .healthy ∧
         s.accountId = acc.id ∧
         s.provider = acc.provider ∧
         s.observedAt.isSome = true ∧
         s.attemptedAt.isSome = true ∧
         s.retryAt = none ∧
         s.problem = none then
        .ok { s with revision := nextRev }
      else
        .error "invalid_success_snapshot"
    | .transientError code attemptedAt =>
      match histOf prev acc with
      | some h =>
        .ok
          { revision := nextRev
            accountId := acc.id
            provider := acc.provider
            status := .staleCache
            observedAt := h.observedAt
            attemptedAt := some attemptedAt
            retryAt := none
            problem := some (sanitizeProblem code)
            metersCount := h.metersCount
            modelUsageCount := h.modelUsageCount }
      | none =>
        .ok
          { revision := nextRev
            accountId := acc.id
            provider := acc.provider
            status := .adapterError
            observedAt := none
            attemptedAt := some attemptedAt
            retryAt := none
            problem := some (sanitizeProblem code)
            metersCount := 0
            modelUsageCount := 0 }
    | .rateLimited code attemptedAt retryAt =>
      let hist := histOf prev acc
      .ok
        { revision := nextRev
          accountId := acc.id
          provider := acc.provider
          status := .rateLimited
          observedAt := hist.bind (fun h => h.observedAt)
          attemptedAt := some attemptedAt
          retryAt := some retryAt
          problem := some (sanitizeProblem code)
          metersCount := hist.map (fun h => h.metersCount) |>.getD 0
          modelUsageCount := hist.map (fun h => h.modelUsageCount) |>.getD 0 }
    | .authExpired code attemptedAt =>
      let hist := histOf prev acc
      .ok
        { revision := nextRev
          accountId := acc.id
          provider := acc.provider
          status := .authExpired
          observedAt := hist.bind (fun h => h.observedAt)
          attemptedAt := some attemptedAt
          retryAt := none
          problem := some (sanitizeProblem code)
          metersCount := hist.map (fun h => h.metersCount) |>.getD 0
          modelUsageCount := hist.map (fun h => h.modelUsageCount) |>.getD 0 }
    | .adapterError code attemptedAt preserve =>
      let hist := if preserve then histOf prev acc else none
      .ok
        { revision := nextRev
          accountId := acc.id
          provider := acc.provider
          status := .adapterError
          observedAt := hist.bind (fun h => h.observedAt)
          attemptedAt := some attemptedAt
          retryAt := none
          problem := some (sanitizeProblem code)
          metersCount := hist.map (fun h => h.metersCount) |>.getD 0
          modelUsageCount := hist.map (fun h => h.modelUsageCount) |>.getD 0 }

private theorem nextRevOf_ge_one (prev : Option Snap) (acc : AccountMeta) :
    1 ≤ nextRevOf prev acc := by
  unfold nextRevOf
  cases prevMatchOf prev acc with
  | none   => decide
  | some s => exact Nat.succ_le_succ (Nat.zero_le s.revision)

private theorem nextRevOf_mono (prev : Option Snap) (acc : AccountMeta) (s : Snap)
    (hs : prev = some s) (hid : s.accountId = acc.id) :
    nextRevOf prev acc ≥ s.revision := by
  unfold nextRevOf prevMatchOf
  simp [hs, hid]

private theorem histOf_observedAt_isSome {prev : Option Snap} {acc : AccountMeta} {h : Snap}
    (hh : histOf prev acc = some h) :
    h.observedAt.isSome = true := by
  unfold histOf at hh
  cases hpm : prevMatchOf prev acc with
  | none => simp [hpm] at hh
  | some p =>
    simp only [hpm] at hh
    split at hh
    · rename_i hc
      simp only [Option.some.injEq] at hh
      subst hh
      exact (Bool.and_eq_true _ _ |>.mp hc).2
    · cases hh

private theorem hist_bind_none_zero (hist : Option Snap)
    (hSome : ∀ h, hist = some h → h.observedAt.isSome = true)
    (hNone : hist.bind (fun h => h.observedAt) = none) :
    (hist.map (fun h => h.metersCount)).getD 0 = 0 ∧
    (hist.map (fun h => h.modelUsageCount)).getD 0 = 0 := by
  cases hist with
  | none => exact ⟨rfl, rfl⟩
  | some h =>
    have hobs := hSome h rfl
    change h.observedAt = none at hNone
    rw [hNone] at hobs
    cases hobs

/-- **Snapshot Invariant Preservation**: `applyOutcome` preserves `ValidSnap` across all
    5 fetch outcome variants and monotonically advances `revision` for matching accounts. -/
theorem applyOutcome_preserves_valid (prev : Option Snap) (acc : AccountMeta)
    (out : FetchOutcome) (next : Snap)
    (_hPrev : ∀ s, prev = some s → ValidSnap s)
    (hOk : applyOutcome prev acc out = .ok next) :
    ValidSnap next ∧
    (∀ s, prev = some s → s.accountId = acc.id → next.revision ≥ s.revision) := by
  unfold applyOutcome at hOk
  dsimp only at hOk
  have hRevGe1 : 1 ≤ nextRevOf prev acc := nextRevOf_ge_one prev acc
  have hRevMono : ∀ s, prev = some s → s.accountId = acc.id → nextRevOf prev acc ≥ s.revision :=
    fun s hs hid => nextRevOf_mono prev acc s hs hid
  by_cases hgt : nextRevOf prev acc > MAX_REVISION
  · simp only [hgt, ↓reduceIte] at hOk
    cases hOk
  · simp only [hgt, ↓reduceIte] at hOk
    have hRevLe : nextRevOf prev acc ≤ MAX_REVISION := by omega
    cases out with
    | success s =>
      dsimp only at hOk
      split at hOk
      · rename_i hcond
        simp only [Except.ok.injEq] at hOk
        subst hOk
        rcases hcond with ⟨hst, _, _, hobs, hatt, hret, hprob⟩
        refine ⟨⟨hRevGe1, hRevLe, ?_, ?_, ?_, ?_, ?_⟩, hRevMono⟩
        · exact ⟨fun _ => ⟨hobs, hatt, hret, hprob⟩, fun _ => hst⟩
        · intro hsc; rw [hst] at hsc; cases hsc
        · intro hrl; rw [hst] at hrl; cases hrl
        · intro hne; exact absurd hst hne
        · intro hnone; rw [hnone] at hobs; cases hobs
      · cases hOk
    | transientError code attemptedAt =>
      dsimp only at hOk
      cases hh : histOf prev acc with
      | some h =>
        simp only [hh, Except.ok.injEq] at hOk
        subst hOk
        have hobs := histOf_observedAt_isSome hh
        refine ⟨⟨hRevGe1, hRevLe, ?_, ?_, ?_, ?_, ?_⟩, hRevMono⟩
        · exact ⟨(fun hc => by cases hc), (fun ⟨_, _, _, hp⟩ => by cases hp)⟩
        · intro _; exact hobs
        · intro hc; cases hc
        · intro _; rfl
        · intro hnone; rw [hnone] at hobs; cases hobs
      | none =>
        simp only [hh, Except.ok.injEq] at hOk
        subst hOk
        refine ⟨⟨hRevGe1, hRevLe, ?_, ?_, ?_, ?_, ?_⟩, hRevMono⟩
        · exact ⟨(fun hc => by cases hc), (fun ⟨_, _, _, hp⟩ => by cases hp)⟩
        · intro hc; cases hc
        · intro hc; cases hc
        · intro _; rfl
        · intro _; exact ⟨rfl, rfl⟩
    | rateLimited code attemptedAt retryAt =>
      dsimp only at hOk
      simp only [Except.ok.injEq] at hOk
      subst hOk
      refine ⟨⟨hRevGe1, hRevLe, ?_, ?_, ?_, ?_, ?_⟩, hRevMono⟩
      · exact ⟨(fun hc => by cases hc), (fun ⟨_, _, _, hp⟩ => by cases hp)⟩
      · intro hc; cases hc
      · intro _; rfl
      · intro _; rfl
      · intro hnone
        exact hist_bind_none_zero (histOf prev acc) (fun _ hh => histOf_observedAt_isSome hh) hnone
    | authExpired code attemptedAt =>
      dsimp only at hOk
      simp only [Except.ok.injEq] at hOk
      subst hOk
      refine ⟨⟨hRevGe1, hRevLe, ?_, ?_, ?_, ?_, ?_⟩, hRevMono⟩
      · exact ⟨(fun hc => by cases hc), (fun ⟨_, _, _, hp⟩ => by cases hp)⟩
      · intro hc; cases hc
      · intro hc; cases hc
      · intro _; rfl
      · intro hnone
        exact hist_bind_none_zero (histOf prev acc) (fun _ hh => histOf_observedAt_isSome hh) hnone
    | adapterError code attemptedAt preserve =>
      dsimp only at hOk
      simp only [Except.ok.injEq] at hOk
      subst hOk
      refine ⟨⟨hRevGe1, hRevLe, ?_, ?_, ?_, ?_, ?_⟩, hRevMono⟩
      · exact ⟨(fun hc => by cases hc), (fun ⟨_, _, _, hp⟩ => by cases hp)⟩
      · intro hc; cases hc
      · intro hc; cases hc
      · intro _; rfl
      · intro hnone
        refine hist_bind_none_zero (if preserve then histOf prev acc else none) ?_ hnone
        intro h hh
        cases preserve with
        | false => simp at hh
        | true => simp only [↓reduceIte] at hh; exact histOf_observedAt_isSome hh

/-! ### TTL & Future Clock-Skew Staleness Termination + Idempotence -/

/-- Pure model of `crates/quota-core/src/state_machine.rs::apply_staleness`. -/
def applyStaleness (s : Snap) (ttlSecs : Nat) (now : Int) : Option Snap :=
  if s.status ≠ .healthy then
    none
  else
    match s.observedAt with
    | none => none
    | some obs =>
      if obs - now ≤ MAX_CLOCK_SKEW_SECS ∧ now - obs ≤ (ttlSecs : Int) then
        none
      else
        some
          { s with
            revision := min (s.revision + 1) MAX_REVISION
            status := .staleCache
            problem := some "cache_stale" }

private theorem stale_snap_valid (s : Snap) (obs : Int)
    (hValid : ValidSnap s) (_hH : s.status = .healthy) (hObs : s.observedAt = some obs) :
    ValidSnap
      { s with
        revision := min (s.revision + 1) MAX_REVISION
        status := .staleCache
        problem := some "cache_stale" } := by
  rcases hValid with ⟨hrev1, hrevMax, _, _, _, _, _⟩
  refine ⟨?_, ?_, ?_, ?_, ?_, ?_, ?_⟩
  · dsimp only; unfold MAX_REVISION; omega
  · exact Nat.min_le_right _ _
  · constructor
    · intro hc; cases hc
    · rintro ⟨_, _, _, hp⟩; cases hp
  · intro _; simp [hObs]
  · intro hc; cases hc
  · intro _; rfl
  · intro hnone; rw [hObs] at hnone; cases hnone

/-- **Future Clock-Skew Termination**: Any `Healthy` snapshot with `observed - now > 300`
    unconditionally transitions to `StaleCache` regardless of `ttlSecs` and even at
    `revision = MAX_REVISION`, while preserving `ValidSnap`. -/
theorem future_skew_forces_stale_regardless_of_ttl
    (s : Snap) (obs : Int) (ttlSecs : Nat) (now : Int)
    (hValid : ValidSnap s) (hH : s.status = .healthy) (hObs : s.observedAt = some obs)
    (hSkew : obs - now > MAX_CLOCK_SKEW_SECS) :
    ∃ s',
      applyStaleness s ttlSecs now = some s' ∧
      s'.status = .staleCache ∧
      s'.problem = some "cache_stale" ∧
      ValidSnap s' := by
  unfold applyStaleness
  have hnot : ¬(obs - now ≤ MAX_CLOCK_SKEW_SECS ∧ now - obs ≤ (ttlSecs : Int)) := by omega
  refine ⟨_, ?_, rfl, rfl, stale_snap_valid s obs hValid hH hObs⟩
  simp [hH, hObs, hnot]

/-- **TTL Expiry Termination (Even at `MAX_REVISION`)**: When `now - obs > ttlSecs`,
    `applyStaleness` still forces `StaleCache` and preserves `ValidSnap`, including when
    `s.revision = MAX_REVISION` (revision saturates at `MAX_REVISION`). -/
theorem ttl_expiry_forces_stale_even_at_max_revision
    (s : Snap) (obs : Int) (ttlSecs : Nat) (now : Int)
    (hValid : ValidSnap s) (hH : s.status = .healthy) (hObs : s.observedAt = some obs)
    (hMax : s.revision = MAX_REVISION)
    (hExp : now - obs > (ttlSecs : Int)) :
    ∃ s',
      applyStaleness s ttlSecs now = some s' ∧
      s'.status = .staleCache ∧
      s'.revision = MAX_REVISION ∧
      ValidSnap s' := by
  unfold applyStaleness
  have hnot : ¬(obs - now ≤ MAX_CLOCK_SKEW_SECS ∧ now - obs ≤ (ttlSecs : Int)) := by omega
  refine ⟨_, ?_, rfl, ?_, stale_snap_valid s obs hValid hH hObs⟩
  · simp [hH, hObs, hnot]
  · dsimp only; rw [hMax]; omega

/-- Non-healthy snapshots never transition under `applyStaleness`. -/
theorem applyStaleness_non_healthy_none (s : Snap) (ttlSecs : Nat) (now : Int)
    (hNe : s.status ≠ .healthy) :
    applyStaleness s ttlSecs now = none := by
  simp [applyStaleness, hNe]

/-- **Idempotence of `applyStaleness`**: Once a snapshot transitions to `StaleCache`,
    any subsequent call to `applyStaleness` returns `none`. -/
theorem applyStaleness_idempotent (s s' : Snap) (ttl1 ttl2 : Nat) (now1 now2 : Int)
    (hTrans : applyStaleness s ttl1 now1 = some s') :
    applyStaleness s' ttl2 now2 = none := by
  unfold applyStaleness at hTrans
  split at hTrans
  · cases hTrans
  · cases hobs : s.observedAt with
    | none => simp [hobs] at hTrans
    | some obs =>
      simp only [hobs] at hTrans
      split at hTrans
      · cases hTrans
      · simp only [Option.some.injEq] at hTrans
        subst hTrans
        exact applyStaleness_non_healthy_none _ ttl2 now2 (by intro h; cases h)

/-! ### Event-Driven Tight Stale Boundary & Zero Idle Wakeups -/

def nextStaleAt (s : Snap) (ttlSecs : Nat) : Option Int :=
  if s.status = .healthy then
    s.observedAt.map (fun obs => obs + (ttlSecs : Int) + 1)
  else
    none

/-- **Event-Driven Tight Stale Boundary**: At `obs + ttl`, the snapshot is still healthy
    (`applyStaleness = none`); at `nextStaleAt = obs + ttl + 1`, it transitions immediately. -/
theorem event_driven_tight_stale_boundary (s : Snap) (obs : Int) (ttlSecs : Nat)
    (hH : s.status = .healthy) (hObs : s.observedAt = some obs) :
    nextStaleAt s ttlSecs = some (obs + (ttlSecs : Int) + 1) ∧
    applyStaleness s ttlSecs (obs + (ttlSecs : Int)) = none ∧
    (applyStaleness s ttlSecs (obs + (ttlSecs : Int) + 1)).isSome = true := by
  refine ⟨by simp [nextStaleAt, hH, hObs], ?_, ?_⟩
  · unfold applyStaleness MAX_CLOCK_SKEW_SECS
    have hcond : obs - (obs + (ttlSecs : Int)) ≤ 300 ∧ (obs + (ttlSecs : Int)) - obs ≤ (ttlSecs : Int) := by
      omega
    simp [hH, hObs, hcond]
  · unfold applyStaleness MAX_CLOCK_SKEW_SECS
    have hnot : ¬(obs - (obs + (ttlSecs : Int) + 1) ≤ 300 ∧
                  (obs + (ttlSecs : Int) + 1) - obs ≤ (ttlSecs : Int)) := by
      omega
    simp [hH, hObs, hnot]

/-! ### `AuthExpired` Backoff Schedule & Event-Driven Sleep Computation -/

/-- Exact exponential backoff for external CLI login accounts (e.g., Antigravity):
    `60s → 120s → 240s → 480s → 900s` (capped at 15 min). -/
def extBackoffSecs (failures : Nat) : Nat :=
  min 900 (60 * (2 ^ (min (failures - 1) 4)))

theorem extBackoffSecs_bounds_and_cap (f : Nat) :
    60 ≤ extBackoffSecs f ∧
    extBackoffSecs f ≤ 900 ∧
    (f ≥ 5 → extBackoffSecs f = 900) := by
  unfold extBackoffSecs
  refine ⟨?_, Nat.min_le_left _ _, ?_⟩
  · have hpow : 1 ≤ 2 ^ (min (f - 1) 4) := Nat.one_le_two_pow
    omega
  · intro hf
    have hmin : min (f - 1) 4 = 4 := by omega
    rw [hmin]
    decide

theorem extBackoffSecs_monotone (f1 f2 : Nat) (hle : f1 ≤ f2) :
    extBackoffSecs f1 ≤ extBackoffSecs f2 := by
  unfold extBackoffSecs
  have h1 : min (f1 - 1) 4 ≤ min (f2 - 1) 4 := by omega
  have hpow : 2 ^ (min (f1 - 1) 4) ≤ 2 ^ (min (f2 - 1) 4) :=
    Nat.pow_le_pow_right (by omega) h1
  omega

structure PollState where
  enabled : Bool
  credentialVersion : Nat
  authPaused : Bool
  externalLogin : Bool
  failures : Nat
  nextDue : Int
  lastSuccessfulStart : Option Int
  retryAt : Option Int
  deriving DecidableEq, Repr

def dueAt (st : PollState) (sharedInterval : Nat) : Int :=
  match sharedInterval, st.lastSuccessfulStart with
  | 0, _ | _, none => st.nextDue
  | secs, some started => started + (secs : Int)

def nextPollAt (st : PollState) (sharedInterval : Nat) : Option Int :=
  if !st.enabled || st.authPaused then
    none
  else
    let due := dueAt st sharedInterval
    match st.retryAt with
    | some r => some (max due r)
    | none   => some due

def applyPollResult (st : PollState) (status : SnapStatus) (now : Int) (pollDelay : Nat) :
    PollState :=
  match status with
  | .healthy =>
    { st with
      authPaused := false
      failures := 0
      retryAt := none
      nextDue := now + (pollDelay : Int)
      lastSuccessfulStart := some now }
  | .authExpired =>
    if st.externalLogin then
      let f' := st.failures + 1
      { st with
        authPaused := false
        failures := f'
        retryAt := none
        nextDue := now + (extBackoffSecs f' : Int)
        lastSuccessfulStart := none }
    else
      { st with
        authPaused := true
        failures := 0
        retryAt := none
        nextDue := now + (pollDelay : Int)
        lastSuccessfulStart := none }
  | .staleCache | .rateLimited | .adapterError =>
    let f' := st.failures + 1
    let delay := min 3600 (30 * (2 ^ (min (f' - 1) 7)))
    let r := now + (delay : Int)
    { st with
      authPaused := false
      failures := f'
      retryAt := some r
      nextDue := r
      lastSuccessfulStart := none }

def resetCredential (st : PollState) (now : Int) : PollState :=
  { st with
    credentialVersion := st.credentialVersion + 1
    authPaused := false
    failures := 0
    retryAt := none
    nextDue := now
    lastSuccessfulStart := none }

/-- **AuthExpired (Standard Accounts)**: When `externalLogin = false`, `AuthExpired` sets
    `authPaused = true` and yields `nextPollAt = none` (zero background polling). -/
theorem auth_expired_non_external_pauses (st : PollState) (now : Int)
    (pollDelay sharedInterval : Nat) (hExt : st.externalLogin = false) :
    let st' := applyPollResult st .authExpired now pollDelay
    st'.authPaused = true ∧ nextPollAt st' sharedInterval = none := by
  simp [applyPollResult, hExt, nextPollAt]

/-- **AuthExpired (External CLI Login Accounts)**: When `externalLogin = true`, `AuthExpired`
    NEVER pauses (`authPaused = false`), clears `retryAt` and `lastSuccessfulStart`, and
    schedules bounded exponential backoff in `[60, 900]` seconds. -/
theorem auth_expired_external_backoff_bounded (st : PollState) (now : Int) (pollDelay : Nat)
    (hExt : st.externalLogin = true) :
    let st' := applyPollResult st .authExpired now pollDelay
    st'.authPaused = false ∧
    st'.retryAt = none ∧
    st'.lastSuccessfulStart = none ∧
    60 ≤ st'.nextDue - now ∧
    st'.nextDue - now ≤ 900 := by
  have hb := extBackoffSecs_bounds_and_cap (st.failures + 1)
  simp only [applyPollResult, hExt, ↓reduceIte]
  refine ⟨trivial, trivial, trivial, ?_, ?_⟩ <;> omega

/-- **Credential Recovery Liveness**: Updating credentials unpauses the account, resets
    failure count to `0`, and strictly increments `credentialVersion`. -/
theorem reset_credential_unpauses (st : PollState) (now : Int) :
    let st' := resetCredential st now
    st'.authPaused = false ∧
    st'.failures = 0 ∧
    st'.credentialVersion = st.credentialVersion + 1 ∧
    (st.enabled = true → nextPollAt st' 0 = some now) := by
  refine ⟨rfl, rfl, rfl, ?_⟩
  intro hen
  simp [resetCredential, nextPollAt, dueAt, hen]

def computeSleepDeadline (deadlines : List (Option Int)) (retrySoon : Bool) (lockRetryAt : Int) :
    Option Int :=
  let earliest := deadlines.foldl
    (fun acc cand =>
      match acc, cand with
      | none,   c      => c
      | some a, none   => some a
      | some a, some b => some (min a b))
    none
  match earliest with
  | some t => if retrySoon then some (min t lockRetryAt) else some t
  | none   => if retrySoon then some lockRetryAt else none

/-- **Idle Zero-Wakeup Theorem**: When all accounts have `none` deadlines and no lock
    contention exists, the scheduler computes `sleepDeadline = none` (0 idle wakeups). -/
theorem idle_scheduler_zero_wakeups (deadlines : List (Option Int)) (lockRetryAt : Int)
    (hAllNone : ∀ d ∈ deadlines, d = none) :
    computeSleepDeadline deadlines false lockRetryAt = none := by
  unfold computeSleepDeadline
  have hfold : deadlines.foldl
      (fun acc cand =>
        match acc, cand with
        | none,   c      => c
        | some a, none   => some a
        | some a, some b => some (min a b))
      none = none := by
    induction deadlines with
    | nil => rfl
    | cons d ds ih =>
      have hd : d = none := hAllNone d (List.Mem.head ds)
      have hds : ∀ x ∈ ds, x = none := fun x hx => hAllNone x (List.Mem.tail d hx)
      simp [hd, ih hds]
  simp [hfold]

/-! ### Q4 Metadata Edit Purity (`short_alias` vs `alias` & RC-6 Zero-Probe Commutation) -/

structure AccountSystemState where
  accountAlias : String
  shortAlias : Option String
  colorRgb : Nat
  poll : PollState
  probeCount : Nat
  deriving DecidableEq, Repr

inductive MetaEdit where
  | setAccountAlias (alias : String)
  | setShortAlias (short : Option String)
  | setColor (rgb : Nat)
  deriving DecidableEq, Repr

def applyMetaEdit (op : MetaEdit) (sys : AccountSystemState) : AccountSystemState :=
  match op with
  | .setAccountAlias a => { sys with accountAlias := a }
  | .setShortAlias s   => { sys with shortAlias := s }
  | .setColor c        => { sys with colorRgb := c }

def stepPollSystem (sys : AccountSystemState) (status : SnapStatus) (now : Int) (delay : Nat) :
    AccountSystemState :=
  { sys with
    poll := applyPollResult sys.poll status now delay
    probeCount := sys.probeCount + 1 }

/-- **Metadata Edit Purity (RC-6)**: Pure metadata edits (`accountAlias`, `shortAlias`, `color`)
    preserve `poll` and trigger strictly `0` external CLI/API probes. -/
theorem metadata_edit_zero_probes (op : MetaEdit) (sys : AccountSystemState) :
    (applyMetaEdit op sys).poll = sys.poll ∧
    (applyMetaEdit op sys).probeCount = sys.probeCount := by
  cases op <;> exact ⟨rfl, rfl⟩

/-- **Metadata-Poll Commutation**: Pure metadata edits commute strictly with `stepPollSystem`. -/
theorem metadata_edit_commutes_with_poll_step (op : MetaEdit) (sys : AccountSystemState)
    (status : SnapStatus) (now : Int) (delay : Nat) :
    applyMetaEdit op (stepPollSystem sys status now delay) =
      stepPollSystem (applyMetaEdit op sys) status now delay := by
  cases op <;> rfl

/-- **Q4 Orthogonality (`DisplayEntry.short_alias` vs `Account.alias`)**: Editing `short_alias`
    never mutates `accountAlias`, and editing `accountAlias` never mutates `shortAlias`. -/
theorem short_alias_orthogonal_to_account_alias (sys : AccountSystemState)
    (newAlias : String) (newShort : Option String) :
    (applyMetaEdit (.setShortAlias newShort) sys).accountAlias = sys.accountAlias ∧
    (applyMetaEdit (.setAccountAlias newAlias) sys).shortAlias = sys.shortAlias := by
  exact ⟨rfl, rfl⟩

end QuotaMochi.SnapshotScheduler
