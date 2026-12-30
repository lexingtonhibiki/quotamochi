namespace QuotaMochi.Lifecycle

/-!
# Subsystem 4 — Browser Host, Updater & Uninstaller Process Lifecycle

Formal specification and machine-checked proofs for:
- `apps/web-host/src/credits.rs` (Silent vs Interactive WebView2 window safety)
- `apps/native/src/app.rs` & `apps/native/src/updates.rs` (Demo zero side-effects, generation counters, updater cancel)
- `apps/cli/src/uninstall.rs` & `installer/ai-quota-native.nsi` (Stop-before-cleanup ordering & reparse-point safety)

Key theorems:
- `silent_reader_window_safe`
- `interactive_close_is_cancelled`
- `demo_mode_zero_side_effects`
- `stale_generation_event_rejected`
- `cancel_updater_preserves_checked`
- `cancel_invalidates_inflight_events`
- `uninstall_stop_before_cleanup`
- `reparse_point_aborts_before_mutation`
- `uninstall_preserves_user_files`
-/

/-! ### Silent vs Interactive WebView2 Window Safety -/

structure ReaderReq where
  interactive : Bool
  poolId : String
  url : String
  browserDir : String
  deriving DecidableEq, Repr

structure WindowConfig where
  visible : Bool
  active : Bool
  focused : Bool
  skipTaskbar : Bool
  autoplay : Bool
  webviewInternalVisible : Bool
  deriving DecidableEq, Repr

def buildWindowConfig (req : ReaderReq) : WindowConfig :=
  { visible := req.interactive
    active := req.interactive
    focused := req.interactive
    skipTaskbar := !req.interactive
    autoplay := false
    webviewInternalVisible := true }

inductive ReaderOutcome where
  | ok
  | authRequired
  | cancelled
  | networkError
  | timeout
  | parseError
  deriving DecidableEq, Repr, BEq

def onWindowClose (_req : ReaderReq) : ReaderOutcome :=
  .cancelled

/-- **Silent WebView2 Window Safety (RC-3)**: Non-interactive silent credit-reader windows
    NEVER become visible, active, or focused, ALWAYS skip the taskbar, and disable autoplay. -/
theorem silent_reader_window_safe (req : ReaderReq) (hSilent : req.interactive = false) :
    let cfg := buildWindowConfig req
    cfg.visible = false ∧
    cfg.active = false ∧
    cfg.focused = false ∧
    cfg.skipTaskbar = true ∧
    cfg.autoplay = false := by
  simp [buildWindowConfig, hSilent]

/-- Closing an interactive WebView2 console window strictly yields `.cancelled` (never an error). -/
theorem interactive_close_is_cancelled (req : ReaderReq) (_hInt : req.interactive = true) :
    onWindowClose req = .cancelled := by
  rfl

/-! ### Demo-Mode Zero Side-Effect Theorem (RC-2) -/

inductive MutAction where
  | syncCreditPool (poolId : String)
  | saveManualCreditPool (poolId : String)
  | configureCreditPool (poolId : String)
  | disconnectCreditPool (poolId : String)
  | installUpdate
  deriving DecidableEq, Repr

structure AppLifecycle where
  isDemo : Bool
  storeRev : Nat
  fsWrites : Nat
  runningJobs : Nat
  deriving DecidableEq, Repr

def stepLifecycle (s : AppLifecycle) (act : MutAction) : AppLifecycle :=
  if s.isDemo then
    s
  else
    match act with
    | .syncCreditPool _       => { s with runningJobs := s.runningJobs + 1 }
    | .saveManualCreditPool _ => { s with storeRev := s.storeRev + 1, fsWrites := s.fsWrites + 1 }
    | .configureCreditPool _  => { s with storeRev := s.storeRev + 1, fsWrites := s.fsWrites + 1 }
    | .disconnectCreditPool _ => { s with storeRev := s.storeRev + 1, fsWrites := s.fsWrites + 1 }
    | .installUpdate          => { s with runningJobs := s.runningJobs + 1, fsWrites := s.fsWrites + 1 }

/-- **Demo-Mode Zero Side-Effects**: When `isDemo = true`, EVERY mutating credit-pool or
    updater action leaves store revision, filesystem writes, and running jobs completely invariant. -/
theorem demo_mode_zero_side_effects (s : AppLifecycle) (act : MutAction)
    (hDemo : s.isDemo = true) :
    stepLifecycle s act = s ∧
    (stepLifecycle s act).storeRev = s.storeRev ∧
    (stepLifecycle s act).fsWrites = s.fsWrites ∧
    (stepLifecycle s act).runningJobs = s.runningJobs := by
  simp [stepLifecycle, hDemo]

/-! ### Generation-Counter Stale Event Rejection & Updater Cancel Preservation -/

structure Release where
  tag : String
  url : String
  updateAvailable : Bool
  deriving DecidableEq, Repr

inductive UpdaterStatus where
  | idle
  | checking
  | checked (r : Release)
  | downloading (r : Release) (downloaded : Nat) (total : Option Nat)
  | verifying (r : Release)
  | ready (r : Release) (installer : String)
  | installing (r : Release)
  | err (r : Option Release) (message : String)
  deriving DecidableEq, Repr

def UpdaterStatus.release? : UpdaterStatus → Option Release
  | .checked r | .downloading r _ _ | .verifying r | .ready r _ | .installing r => some r
  | .err r _ => r
  | .idle | .checking => none

structure UpdaterState where
  status : UpdaterStatus
  generation : Nat
  cancelFlag : Bool
  deriving DecidableEq, Repr

inductive UpdateEventKind where
  | progress (downloaded : Nat) (total : Option Nat)
  | markVerifying
  | finishOk (installer : String)
  | finishErr (cancelled : Bool) (message : String)
  deriving DecidableEq, Repr

structure UpdateEvent where
  gen : Nat
  kind : UpdateEventKind
  deriving DecidableEq, Repr

def cancelDownload (u : UpdaterState) : UpdaterState :=
  let nextStatus :=
    match u.status with
    | .downloading r _ _ | .verifying r => UpdaterStatus.checked r
    | other => other
  { status := nextStatus
    generation := u.generation + 1
    cancelFlag := true }

def applyUpdateEvent (u : UpdaterState) (ev : UpdateEvent) : UpdaterState :=
  if ev.gen != u.generation then
    u
  else
    match ev.kind with
    | .progress dl tot =>
      match u.status with
      | .downloading r _ _ => { u with status := .downloading r dl tot }
      | _ => u
    | .markVerifying =>
      match u.status with
      | .downloading r _ _ => { u with status := .verifying r }
      | _ => u
    | .finishOk path =>
      match u.status with
      | .downloading r _ _ | .verifying r =>
        { u with status := .ready r path, cancelFlag := false }
      | _ => u
    | .finishErr cancelled msg =>
      let nextStatus :=
        if cancelled then
          match u.status.release? with
          | some r => UpdaterStatus.checked r
          | none   => UpdaterStatus.idle
        else
          UpdaterStatus.err u.status.release? msg
      { u with status := nextStatus, cancelFlag := false }

/-- **Generation-Counter Stale Event Rejection**: Any asynchronous updater event carrying
    a generation `ev.gen ≠ u.generation` is strictly ignored as a no-op. -/
theorem stale_generation_event_rejected (u : UpdaterState) (ev : UpdateEvent)
    (hStale : ev.gen ≠ u.generation) :
    applyUpdateEvent u ev = u := by
  unfold applyUpdateEvent
  have hne : (ev.gen != u.generation) = true := by simp [hStale]
  simp [hne]

/-- **Updater Cancel Preserves `Checked(r)`**: Cancelling during `Downloading(r)` or
    `Verifying(r)` restores `Checked(r)` (preserving update availability), sets `cancelFlag`,
    and strictly advances `generation` by `1`. -/
theorem cancel_updater_preserves_checked (u : UpdaterState) (r : Release)
    (hBusy : (∃ dl tot, u.status = .downloading r dl tot) ∨ u.status = .verifying r) :
    (cancelDownload u).status = .checked r ∧
    (cancelDownload u).generation = u.generation + 1 ∧
    (cancelDownload u).cancelFlag = true := by
  rcases hBusy with ⟨dl, tot, hst⟩ | hst <;> simp [cancelDownload, hst]

/-- Any in-flight event stamped with the pre-cancel generation is rejected after `cancelDownload`. -/
theorem cancel_invalidates_inflight_events (u : UpdaterState) (ev : UpdateEvent)
    (hOld : ev.gen = u.generation) :
    applyUpdateEvent (cancelDownload u) ev = cancelDownload u := by
  apply stale_generation_event_rejected
  simp [cancelDownload, hOld]

/-! ### Uninstall Stop-Before-Cleanup Ordering & Reparse-Point Safety -/

inductive UninstallStep where
  | stopRunningApp
  | preflightReparseCheck
  | deleteOwnedArtifacts
  deriving DecidableEq, Repr, BEq

inductive UninstallError where
  | appStillRunning
  | reparsePointDetected
  deriving DecidableEq, Repr, BEq

structure UninstallFs where
  appRunning : Bool
  hasReparsePoint : Bool
  ownedPresent : Bool
  userFilesIntact : Bool
  deriving DecidableEq, Repr

structure UninstallResult where
  fs : UninstallFs
  trace : List UninstallStep
  outcome : Except UninstallError Unit
  deriving Repr

/-- Faithful model of `installer/ai-quota-native.nsi` + `apps/cli/src/uninstall.rs`:
    1. Stop running app instances first (`StopRunningInInstDir` / `Command::Quit` + lock wait).
    2. Preflight-scan the full owned tree for reparse points / symlinks before ANY deletion.
    3. Delete ONLY owned artifacts; never touch non-owned user files. -/
def runUninstall (fs : UninstallFs) (stopSucceeds : Bool) : UninstallResult :=
  if fs.appRunning && !stopSucceeds then
    { fs := fs
      trace := [.stopRunningApp]
      outcome := .error .appStillRunning }
  else
    let fsStopped := { fs with appRunning := false }
    if fsStopped.hasReparsePoint then
      { fs := fsStopped
        trace := [.stopRunningApp, .preflightReparseCheck]
        outcome := .error .reparsePointDetected }
    else
      { fs := { fsStopped with ownedPresent := false }
        trace := [.stopRunningApp, .preflightReparseCheck, .deleteOwnedArtifacts]
        outcome := .ok () }

/-- Strict precedence predicate on an execution trace: step `a` occurs strictly before step `b`. -/
def precedesInTrace (a b : UninstallStep) (tr : List UninstallStep) : Prop :=
  ∃ i j : Nat,
    tr[i]? = some a ∧
    tr[j]? = some b ∧
    i < j

/-- **Uninstall Stop-Before-Cleanup Ordering**: Whenever `deleteOwnedArtifacts` occurs in
    `runUninstall`, BOTH `stopRunningApp` AND `preflightReparseCheck` strictly precede it
    in the execution trace. -/
theorem uninstall_stop_before_cleanup (fs : UninstallFs) (stopSucceeds : Bool)
    (hDel : UninstallStep.deleteOwnedArtifacts ∈ (runUninstall fs stopSucceeds).trace) :
    precedesInTrace .stopRunningApp .deleteOwnedArtifacts (runUninstall fs stopSucceeds).trace ∧
    precedesInTrace .preflightReparseCheck .deleteOwnedArtifacts (runUninstall fs stopSucceeds).trace := by
  cases hrun : fs.appRunning <;> cases stopSucceeds <;> cases hrep : fs.hasReparsePoint <;>
    simp [runUninstall, hrun, hrep] at hDel ⊢
  all_goals exact ⟨⟨0, 2, rfl, rfl, by omega⟩, ⟨1, 2, rfl, rfl, by omega⟩⟩

/-- **Reparse-Point Abort Before Mutation**: If the owned profile tree contains ANY reparse
    point or symlink, cleanup aborts before any deletion (`ownedPresent` untouched,
    `deleteOwnedArtifacts` never executed). -/
theorem reparse_point_aborts_before_mutation (fs : UninstallFs) (stopSucceeds : Bool)
    (hRep : fs.hasReparsePoint = true) :
    (runUninstall fs stopSucceeds).fs.ownedPresent = fs.ownedPresent ∧
    UninstallStep.deleteOwnedArtifacts ∉ (runUninstall fs stopSucceeds).trace ∧
    (stopSucceeds = true → (runUninstall fs stopSucceeds).outcome = .error .reparsePointDetected) := by
  unfold runUninstall
  cases hrun : fs.appRunning <;> cases stopSucceeds <;> simp [hRep, hrun]

/-- **Non-Owned User File Preservation**: Uninstall NEVER modifies or deletes non-owned user files. -/
theorem uninstall_preserves_user_files (fs : UninstallFs) (stopSucceeds : Bool) :
    (runUninstall fs stopSucceeds).fs.userFilesIntact = fs.userFilesIntact := by
  cases hrun : fs.appRunning <;> cases stopSucceeds <;> cases hrep : fs.hasReparsePoint <;>
    simp [runUninstall, hrun, hrep]

end QuotaMochi.Lifecycle
