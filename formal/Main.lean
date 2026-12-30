import QuotaMochi.QueryLattice
import QuotaMochi.CreditPools
import QuotaMochi.SnapshotScheduler
import QuotaMochi.Lifecycle
import QuotaMochi.WidgetGeometry

open QuotaMochi.QueryLattice
open QuotaMochi.CreditPools
open QuotaMochi.SnapshotScheduler
open QuotaMochi.WidgetGeometry

/-!
# `qm-oracle` — Deterministic Offline Golden Vector Emitter

Executes the machine-verified Lean 4 specifications directly and emits deterministic
JSON golden vectors into `vectors/` for offline Rust (`cargo test --locked --offline`)
and Node (`apps/web-host/tests/`) differential conformance testing.
-/

/-! ### Minimal Zero-Dependency Deterministic JSON Builder -/

inductive JVal where
  | null
  | bool (b : Bool)
  | int (n : Int)
  | nat (n : Nat)
  | str (s : String)
  | arr (xs : List JVal)
  | obj (fields : List (String × JVal))

private def jsonEscape (s : String) : String :=
  let rec go (cs : List Char) (acc : String) : String :=
    match cs with
    | [] => acc
    | '"' :: rest  => go rest (acc ++ "\\\"")
    | '\\' :: rest => go rest (acc ++ "\\\\")
    | '\n' :: rest => go rest (acc ++ "\\n")
    | '\r' :: rest => go rest (acc ++ "\\r")
    | '\t' :: rest => go rest (acc ++ "\\t")
    | c :: rest    => go rest (acc.push c)
  "\"" ++ go s.data "" ++ "\""

private def indentStr (n : Nat) : String :=
  String.mk (List.replicate (n * 2) ' ')

private partial def renderJson (indent : Nat) : JVal → String
  | .null   => "null"
  | .bool b => if b then "true" else "false"
  | .int n  => toString n
  | .nat n  => toString n
  | .str s  => jsonEscape s
  | .arr xs =>
    if xs.isEmpty then "[]"
    else
      let inner := xs.map (fun v => indentStr (indent + 1) ++ renderJson (indent + 1) v)
      "[\n" ++ String.intercalate ",\n" inner ++ "\n" ++ indentStr indent ++ "]"
  | .obj fs =>
    if fs.isEmpty then "{}"
    else
      let inner := fs.map (fun (k, v) =>
        indentStr (indent + 1) ++ jsonEscape k ++ ": " ++ renderJson (indent + 1) v)
      "{\n" ++ String.intercalate ",\n" inner ++ "\n" ++ indentStr indent ++ "}"

private def jOptInt : Option Int → JVal
  | some n => .int n
  | none   => .null

private def jOptNat : Option Nat → JVal
  | some n => .nat n
  | none   => .null

private def jOptStr : Option String → JVal
  | some s => .str s
  | none   => .null

/-! ### 1. Query Lattice Golden Vectors (`query-lattice.v1.json`) -/

private def availStateStr : AvailState → String
  | .available   => "available"
  | .exhausted   => "exhausted"
  | .stale       => "stale"
  | .rateLimited => "rate_limited"
  | .authExpired => "auth_expired"
  | .err         => "error"
  | .disabled    => "disabled"
  | .unknown     => "unknown"

private def snapStatusStr : SnapStatus → String
  | .healthy      => "healthy"
  | .staleCache   => "stale_cache"
  | .rateLimited  => "rate_limited"
  | .authExpired  => "auth_expired"
  | .adapterError => "adapter_error"

private def resetSpecJson : ResetSpec → JVal
  | .atSec t => .obj [("kind", .str "at"), ("at", .int t)]
  | .unknown => .obj [("kind", .str "unknown")]
  | .none    => .obj [("kind", .str "none")]

private def windowSlotJson : Option WindowSlot → JVal
  | none => .null
  | some w =>
    .obj
      [ ("valid", .bool w.valid)
      , ("remainingBps", .nat w.remainingBps)
      , ("reset", resetSpecJson w.reset)
      ]

private def evalSubCaseJson (name : String) (t : SubTarget) (req : List WindowKey)
    (now : Int) (strictFresh : Bool) : JVal :=
  let res := evalSub t req now strictFresh
  let resAll := evalSub t WindowKey.all now strictFresh
  .obj
    [ ("name", .str name)
    , ("now", .int now)
    , ("strictFresh", .bool strictFresh)
    , ("requestedWindows", .arr (req.map (fun k => .str k.label)))
    , ("input", .obj
        [ ("id", .str t.id)
        , ("enabled", .bool t.enabled)
        , ("status", .str (snapStatusStr t.status))
        , ("observedAt", jOptInt t.observedAt)
        , ("win5h", windowSlotJson t.win5h)
        , ("win1w", windowSlotJson t.win1w)
        , ("win1m", windowSlotJson t.win1m)
        ])
    , ("expected", .obj
        [ ("available", .bool res.availability.available)
        , ("state", .str (availStateStr res.availability.state))
        , ("stale", .bool res.availability.stale)
        , ("evaluatedWindows", .arr (res.availability.evaluatedKeys.map (fun k => .str k.label)))
        , ("blockingWindows", .arr (res.availability.blockingKeys.map (fun k => .str k.label)))
        , ("blockedBy", jOptStr (res.availability.blockedBy.map WindowKey.label))
        , ("unblockAt", jOptInt res.availability.unblockAt)
        , ("projectionInvariant", .bool (res.availability == resAll.availability))
        ])
    ]

private def buildQueryLatticeJson : JVal :=
  let tNow : Int := 1798545600 -- 2026-12-29T12:00:00Z
  let cases : List JVal :=
    [ evalSubCaseJson "healthy_all_positive"
        { id := "codex-a", enabled := true, status := .healthy, observedAt := some (tNow - 30)
          win5h := some { valid := true, remainingBps := 8200, reset := .atSec (tNow + 3600) }
          win1w := some { valid := true, remainingBps := 6500, reset := .atSec (tNow + 86400) }
          win1m := none }
        [.fiveH, .oneW] tNow false
    , evalSubCaseJson "projection_invariance_hidden_1m_exhausted"
        { id := "claude-pro", enabled := true, status := .healthy, observedAt := some (tNow - 15)
          win5h := some { valid := true, remainingBps := 9000, reset := .atSec (tNow + 7200) }
          win1w := some { valid := true, remainingBps := 7500, reset := .atSec (tNow + 172800) }
          win1m := some { valid := true, remainingBps := 0, reset := .atSec (tNow + 864000) } }
        [.fiveH, .oneW] tNow false
    , evalSubCaseJson "blocking_supremum_multi_window"
        { id := "multi-block", enabled := true, status := .healthy, observedAt := some (tNow - 10)
          win5h := some { valid := true, remainingBps := 0, reset := .atSec (tNow + 1800) }
          win1w := some { valid := true, remainingBps := 0, reset := .atSec (tNow + 72000) }
          win1m := some { valid := true, remainingBps := 5000, reset := .atSec (tNow + 500000) } }
        [.fiveH, .oneW, .oneM] tNow false
    , evalSubCaseJson "blocking_supremum_tie_horizon_wins"
        { id := "tie-horizon", enabled := true, status := .healthy, observedAt := some (tNow - 10)
          win5h := some { valid := true, remainingBps := 0, reset := .atSec (tNow + 3600) }
          win1w := some { valid := true, remainingBps := 0, reset := .atSec (tNow + 3600) }
          win1m := none }
        [.fiveH, .oneW] tNow false
    , evalSubCaseJson "blocking_unknown_reset_zero_fabrication"
        { id := "unk-reset", enabled := true, status := .healthy, observedAt := some (tNow - 10)
          win5h := some { valid := true, remainingBps := 0, reset := .atSec (tNow + 1800) }
          win1w := some { valid := true, remainingBps := 0, reset := .unknown }
          win1m := none }
        [.fiveH, .oneW] tNow false
    , evalSubCaseJson "q5_conservative_exhausted_past_reset"
        { id := "past-reset-zero", enabled := true, status := .healthy, observedAt := some (tNow - 600)
          win5h := some { valid := true, remainingBps := 0, reset := .atSec (tNow - 60) }
          win1w := some { valid := true, remainingBps := 8000, reset := .atSec (tNow + 86400) }
          win1m := none }
        [.fiveH, .oneW] tNow false
    , evalSubCaseJson "strict_fresh_blocks_passed_reset"
        { id := "stale-passed-reset", enabled := true, status := .healthy, observedAt := some (tNow - 600)
          win5h := some { valid := true, remainingBps := 4000, reset := .atSec (tNow - 1) }
          win1w := some { valid := true, remainingBps := 7000, reset := .atSec (tNow + 86400) }
          win1m := none }
        [.fiveH, .oneW] tNow true
    , evalSubCaseJson "non_strict_allows_passed_reset_positive"
        { id := "stale-passed-reset", enabled := true, status := .healthy, observedAt := some (tNow - 600)
          win5h := some { valid := true, remainingBps := 4000, reset := .atSec (tNow - 1) }
          win1w := some { valid := true, remainingBps := 7000, reset := .atSec (tNow + 86400) }
          win1m := none }
        [.fiveH, .oneW] tNow false
    , evalSubCaseJson "disabled_account_unavailable"
        { id := "disabled-acc", enabled := false, status := .healthy, observedAt := some (tNow - 5)
          win5h := some { valid := true, remainingBps := 10000, reset := .atSec (tNow + 3600) }
          win1w := none, win1m := none }
        [.fiveH] tNow false
    , evalSubCaseJson "invalid_limit_unknown"
        { id := "nan-limit", enabled := true, status := .healthy, observedAt := some (tNow - 5)
          win5h := some { valid := false, remainingBps := 5000, reset := .atSec (tNow + 3600) }
          win1w := none, win1m := none }
        [.fiveH] tNow false
    ]
  let routables : List RoutableTarget :=
    [ { id := "unavail-early", available := false, effectiveRemainingBps := some 0
        upcomingInstant := some (tNow + 60), unblockAt := some (tNow + 60), origIndex := 0 }
    , { id := "avail-low-rem", available := true, effectiveRemainingBps := some 2500
        upcomingInstant := some (tNow + 1800), unblockAt := none, origIndex := 1 }
    , { id := "avail-high-rem", available := true, effectiveRemainingBps := some 9100
        upcomingInstant := some (tNow + 7200), unblockAt := none, origIndex := 2 }
    , { id := "unavail-late", available := false, effectiveRemainingBps := some 0
        upcomingInstant := none, unblockAt := some (tNow + 3600), origIndex := 3 }
    ]
  let sortedReset := sortTargets .reset routables
  let sortedRem := sortTargets .remaining routables
  let balEval := evalBalance
    { id := "deepseek-usd", enabled := true, status := .healthy, observedAt := some tNow
      validBalance := true, remainingMinor := 2450 } false
  let cpEval := evalCreditPoolTarget
    { poolId := "openai-credits", recordedAt := some tNow, remainingMinor := some 1500
      stale := false, pastExpiry := false } false
  .obj
    [ ("schemaVersion", .nat 1)
    , ("oracle", .str "QuotaMochi.QueryLattice")
    , ("lockedDecisions", .obj [("Q5_conservativeExhaustedPastReset", .bool true)])
    , ("subscriptionCases", .arr cases)
    , ("orthogonalityChecks", .obj
        [ ("balanceWindowsEmpty", .bool balEval.windows.isEmpty)
        , ("creditPoolWindowsEmpty", .bool cpEval.windows.isEmpty)
        , ("balanceOnlySkipsGhostSub", .bool (!shouldEmitSubscriptionRow false true))
        ])
    , ("routingSortCases", .obj
        [ ("resetOrder", .arr (sortedReset.map (fun r => .str r.id)))
        , ("resetRecommended", jOptStr (recommendedTarget sortedReset))
        , ("remainingOrder", .arr (sortedRem.map (fun r => .str r.id)))
        , ("remainingRecommended", jOptStr (recommendedTarget sortedRem))
        ])
    ]

/-! ### 2. Credit Pools Golden Vectors (`credit-pools.v1.json`) -/

private def freshnessStr : PoolFreshness → String
  | .fresh           => "fresh"
  | .staleAge        => "stale_age"
  | .staleOffline    => "stale_offline"
  | .stalePastExpiry => "stale_past_expiry"
  | .manual          => "manual"

private def unitStr : UnitKind → String
  | .usd     => "usd"
  | .cny     => "cny"
  | .token   => "token"
  | .request => "request"
  | .credit  => "credit"

private def buildCreditPoolsJson : JVal :=
  let t0 : Int := 1767225600 -- 2026-01-01T00:00:00Z
  let c : Nat := 100
  let codecPairs : List (Nat × Nat) :=
    [(0, 0), (4000, 0), (0, 2), (5, 2), (4250, 2), (298745, 2), (1000001, 6), (123456789, 9)]
  let codecCases := codecPairs.map (fun (m, s) =>
    let formatted := formatPlain m s
    let parsed := match parseMinor formatted s with | .ok v => some v | .error _ => none
    .obj
      [ ("minor", .nat m)
      , ("scale", .nat s)
      , ("formatted", .str formatted)
      , ("roundTripOk", .bool (parsed == some m))
      ])
  let lots31 := dailyLots t0 c 31
  let dCheckpoints : List (String × Int × Nat × Nat) :=
    [ ("D1",      dayStart t0 1,      activeCount (dailyLots t0 c 1) (dayStart t0 1) 0,   activeSum (dailyLots t0 c 1) (dayStart t0 1) 0)
    , ("D2",      dayStart t0 2,      activeCount (dailyLots t0 c 2) (dayStart t0 2) 0,   activeSum (dailyLots t0 c 2) (dayStart t0 2) 0)
    , ("D15",     dayStart t0 15,     activeCount (dailyLots t0 c 15) (dayStart t0 15) 0, activeSum (dailyLots t0 c 15) (dayStart t0 15) 0)
    , ("D30",     dayStart t0 30,     activeCount (dailyLots t0 c 30) (dayStart t0 30) 0, activeSum (dailyLots t0 c 30) (dayStart t0 30) 0)
    , ("D31-1s",  dayStart t0 31 - 1, activeCount lots31 (dayStart t0 31 - 1) 0,          activeSum lots31 (dayStart t0 31 - 1) 0)
    , ("D31",     dayStart t0 31,     activeCount lots31 (dayStart t0 31) 0,              activeSum lots31 (dayStart t0 31) 0)
    , ("D32",     dayStart t0 32,     activeCount lots31 (dayStart t0 32) 0,              activeSum lots31 (dayStart t0 32) 0)
    , ("D45",     dayStart t0 45,     activeCount lots31 (dayStart t0 45) 0,              activeSum lots31 (dayStart t0 45) 0)
    , ("D60",     dayStart t0 60,     activeCount lots31 (dayStart t0 60) 0,              activeSum lots31 (dayStart t0 60) 0)
    , ("D61",     dayStart t0 61,     activeCount lots31 (dayStart t0 61) 0,              activeSum lots31 (dayStart t0 61) 0)
    ]
  let overlapLots := staggeredOverlapLots t0 c
  let overlapNow := dayStart t0 31 + 10 * 3600
  let noTotalSnap : CreditPoolSnap :=
    { poolId := "custom-manual-pool", provider := "my-ai", origin := .customManual
      unit := .credit, scale := 0, automatic := false
      totalMinor := none, remainingMinor := some 1200, lots := []
      recordedAt := t0 }
  let noTotalEv := evalPool noTotalSnap false (t0 + 60) 0
  let pastExpSnap : CreditPoolSnap :=
    { poolId := "harness-promo", provider := "custom-cli", origin := .customHarness
      unit := .usd, scale := 2, automatic := true
      totalMinor := some 5000, remainingMinor := some 2500
      lots := [{ lotId := some "promo-1", source := some "harness", scope := some "claude"
                 totalMinor := some 5000, remainingMinor := 2500
                 effectiveAt := some t0, expiry := .atSec (t0 + 3600) }]
      recordedAt := t0 + 100 }
  let pastExpEv := evalPool pastExpSnap false (t0 + 3600) 0
  let draftBefore : PoolDraft :=
    { unitSpec := { unit := .credit, scale := 0 }, amountInput := "4000", lots := [] }
  let draftAfter := switchPoolRegion draftBefore { unit := .usd, scale := 2 }
  let customReg : PoolRegistration :=
    { poolId := "team-harness-credits", provider := "internal-llm", origin := .customHarness
      unit := .credit, scale := 2, harnessCmd := some "aqd-harness --credits", browserDir := none }
  let badReg : PoolRegistration :=
    { poolId := "../escape", provider := "bad", origin := .customManual
      unit := .credit, scale := 0, harnessCmd := none, browserDir := none }
  .obj
    [ ("schemaVersion", .nat 1)
    , ("oracle", .str "QuotaMochi.CreditPools")
    , ("lockedDecisions", .obj [("Q2_optionB_plusCustomAndHarness", .bool true)])
    , ("minorCodecRoundTrip", .arr codecCases)
    , ("dailyCheckinSlidingWindow", .obj
        [ ("epoch", .int t0)
        , ("dailyGrantMinor", .nat c)
        , ("checkpoints", .arr (dCheckpoints.map (fun (lbl, ts, cnt, sm) =>
            .obj [("label", .str lbl), ("timestamp", .int ts),
                  ("activeCount", .nat cnt), ("activeSum", .nat sm)])))
        , ("staggered31Overlap", .obj
            [ ("evalTimestamp", .int overlapNow)
            , ("activeCount", .nat (activeCount overlapLots overlapNow 0))
            , ("activeSum", .nat (activeSum overlapLots overlapNow 0))
            ])
        ])
    , ("zeroFabricationNoTotal", .obj
        [ ("poolId", .str noTotalEv.poolId)
        , ("remainingMinor", jOptNat noTotalEv.remainingMinor)
        , ("totalMinor", jOptNat noTotalEv.totalMinor)
        , ("pctBps", jOptNat noTotalEv.pctBps)
        , ("freshness", .str (freshnessStr noTotalEv.freshness))
        , ("available", .bool noTotalEv.available)
        ])
    , ("pastExpiryHarnessPool", .obj
        [ ("poolId", .str pastExpEv.poolId)
        , ("freshness", .str (freshnessStr pastExpEv.freshness))
        , ("stale", .bool pastExpEv.stale)
        , ("available", .bool pastExpEv.available)
        , ("expiredLotCount", .nat pastExpEv.expiredLotCount)
        ])
    , ("crossUnitDraftIsolation", .obj
        [ ("fromUnit", .str (unitStr draftBefore.unitSpec.unit))
        , ("fromScale", .nat draftBefore.unitSpec.scale)
        , ("toUnit", .str (unitStr draftAfter.unitSpec.unit))
        , ("toScale", .nat draftAfter.unitSpec.scale)
        , ("amountResetToEmpty", .bool (draftAfter.amountInput == ""))
        ])
    , ("customAndHarnessSafety", .obj
        [ ("validHarnessRegAccepted", .bool (validPoolRegistration customReg))
        , ("validHarnessNoWebSync", .bool (!customReg.supportsWebSync))
        , ("traversalPoolIdRejected", .bool (!validPoolRegistration badReg))
        , ("traversalHazardDetected", .bool (containsPathHazard badReg.poolId))
        ])
    ]

/-! ### 3. Widget Geometry & Spring Physics Golden Vectors (`widget-geometry.v1.json`) -/

private def cellFormStr : CellForm → String
  | .narrow   => "narrow"
  | .expanded => "expanded"

private def gridJson (g : WidgetGrid) : JVal :=
  .obj
    [ ("form", .str (cellFormStr g.form))
    , ("padX", .nat g.padX)
    , ("padTop", .nat g.padTop)
    , ("padBottom", .nat g.padBottom)
    , ("headerH", .nat g.headerH)
    , ("bodyTop", .nat g.bodyTop)
    , ("bodyH", .nat g.bodyH)
    , ("rowH", .nat g.rowH)
    , ("viewportH", .nat g.viewportH)
    , ("cueH", .nat g.cueH)
    ]

private def stepsToSettle (maxSteps : Nat) (s : SpringState) : Nat × SpringState :=
  let rec go (fuel steps : Nat) (cur : SpringState) : Nat × SpringState :=
    if cur.settled then (steps, cur)
    else
      match fuel with
      | 0 => (steps, cur)
      | f + 1 => go f (steps + 1) (springStep cur)
  go maxSteps 0 s

private def buildWidgetGeometryJson : JVal :=
  let gridSamples : List (Nat × Nat × Nat × Nat) :=
    [ (140, 44, 1, 1)
    , (188, 60, 1, 2)
    , (224, 88, 2, 3)
    , (252, 84, 2, 3)
    , (312, 180, 2, 3)
    , (330, 180, 2, 3)
    , (330, 88, 2, 6)
    , (424, 260, 3, 4)
    , (720, 360, 3, 10)
    ]
  let hoverCases := gridSamples.map (fun (w, h, cols, rows) =>
    let gFalse := widgetGrid w h false cols rows
    let gTrue := widgetGrid w h true cols rows
    .obj
      [ ("width", .nat w)
      , ("height", .nat h)
      , ("cols", .nat cols)
      , ("rows", .nat rows)
      , ("hoverInvariant", .bool (gFalse == gTrue))
      , ("grid", gridJson gFalse)
      ])
  let footerInputs : List (String × Nat × Nat × Nat × Nat × Nat × Nat) :=
    [ ("tall_widget_2_rows_2_pools", 330, 260, 2, 2, 2, 92)
    , ("compact_widget_3_rows_1_pool", 224, 120, 2, 3, 1, 66)
    , ("overflow_6_pools_capped_at_4", 330, 280, 2, 2, 6, 44)
    ]
  let footerCases := footerInputs.map (fun (lbl, w, th, cols, rows, pools, contentH) =>
    let fl := creditFooterLayout w th false cols rows pools contentH
    .obj
      [ ("name", .str lbl)
      , ("width", .nat w)
      , ("totalH", .nat th)
      , ("poolCount", .nat pools)
      , ("creditH", .nat fl.creditH)
      , ("bodyTop", .nat fl.grid.bodyTop)
      , ("usedH", .nat fl.usedH)
      , ("footerTop", .nat fl.footerTop)
      , ("footerBottom", .nat fl.footerBottom)
      , ("noChasm", .bool (fl.footerTop ≤ fl.grid.bodyTop + fl.usedH))
      , ("withinWindow", .bool (fl.footerBottom ≤ th))
      ])
  let ballSamples : List Nat := [0, 1, 50, 2500, 5000, 7240, 10000, 12000]
  let ballCases := ballSamples.map (fun bps =>
    let (num, den) := ballArcFraction bps
    .obj
      [ ("centerBps", .nat bps)
      , ("arcNumerator", .nat num)
      , ("arcDenominator", .nat den)
      , ("arcVisible", .bool (ballArcVisible bps))
      , ("arcSpanMillidegFullCircle", .nat (ballArcSpanMillideg 360000 bps))
      ])
  let springInit1 : SpringState :=
    { x := 0, v := 0, target := 100000, epsPos := 10, epsVel := 10, settled := false }
  let (steps1, final1) := stepsToSettle 200 springInit1
  let midFlight := springIterate 3 springInit1
  let retargeted := springRetarget midFlight 20000
  let (steps2, final2) := stepsToSettle 200 retargeted
  .obj
    [ ("schemaVersion", .nat 1)
    , ("oracle", .str "QuotaMochi.WidgetGeometry")
    , ("lockedDecisions", .obj
        [ ("Q3_optionA_creditFooterHugsRows", .bool true)
        , ("hoverInvariantWidgetGrid", .bool true)
        ])
    , ("hoverInvariantGridCases", .arr hoverCases)
    , ("creditFooterNonChasmCases", .arr footerCases)
    , ("ballVisualSemanticUnityCases", .arr ballCases)
    , ("springRestConvergenceCases", .arr
        [ .obj
            [ ("name", .str "hud_settle_0_to_100px")
            , ("initialEnergy", .nat (springEnergy springInit1))
            , ("stepsToRest", .nat steps1)
            , ("settled", .bool final1.settled)
            , ("finalX", .int final1.x)
            , ("finalV", .int final1.v)
            , ("idleWakeups", .nat (springIdleWakeups final1))
            ]
        , .obj
            [ ("name", .str "interruptible_retarget_midflight_to_20px")
            , ("handoffX", .int retargeted.x)
            , ("handoffV", .int retargeted.v)
            , ("velocityPreserved", .bool (retargeted.v == midFlight.v))
            , ("stepsToRest", .nat steps2)
            , ("settled", .bool final2.settled)
            , ("finalX", .int final2.x)
            , ("finalV", .int final2.v)
            , ("idleWakeups", .nat (springIdleWakeups final2))
            ]
        ])
    ]

/-! ### 4. Shared Spec Constants (`spec-constants.v1.json`) -/

private def buildSpecConstantsJson : JVal :=
  .obj
    [ ("schemaVersion", .nat 1)
    , ("maxRevision", .nat MAX_REVISION)
    , ("maxClockSkewSecs", .int QuotaMochi.SnapshotScheduler.MAX_CLOCK_SKEW_SECS)
    , ("creditStaleAgeSecs", .int CREDIT_STALE_AGE_SECS)
    , ("lotValiditySecs", .int LOT_VALIDITY_SECS)
    , ("maxWidgetCreditPools", .nat MAX_WIDGET_CREDIT_POOLS)
    , ("widgetCreditRowHeight", .nat WIDGET_CREDIT_ROW_HEIGHT)
    , ("widgetCreditOverflowHeight", .nat WIDGET_CREDIT_OVERFLOW_HEIGHT)
    , ("widgetMin", .arr [.nat WIDGET_MIN_W, .nat WIDGET_MIN_H])
    , ("widgetMax", .arr [.nat WIDGET_MAX_W, .nat WIDGET_MAX_H])
    , ("externalLoginBackoffSecs", .arr
        [ .nat (extBackoffSecs 1), .nat (extBackoffSecs 2), .nat (extBackoffSecs 3)
        , .nat (extBackoffSecs 4), .nat (extBackoffSecs 5), .nat (extBackoffSecs 9)
        ])
    , ("springOmega", .int SPRING_OMEGA)
    , ("springFps", .nat SPRING_FPS)
    , ("springDecayNum", .int SPRING_DECAY_NUM)
    , ("springDecayDen", .nat SPRING_DECAY_DEN)
    ]

def main (args : List String) : IO Unit := do
  let outDir : System.FilePath :=
    match args with
    | dir :: _ => dir
    | []       => "vectors"
  IO.FS.createDirAll outDir
  let files : List (String × JVal) :=
    [ ("query-lattice.v1.json", buildQueryLatticeJson)
    , ("credit-pools.v1.json", buildCreditPoolsJson)
    , ("widget-geometry.v1.json", buildWidgetGeometryJson)
    , ("spec-constants.v1.json", buildSpecConstantsJson)
    ]
  for (name, jval) in files do
    let path := outDir / name
    IO.FS.writeFile path (renderJson 0 jval ++ "\n")
    IO.println s!"wrote {path}"
