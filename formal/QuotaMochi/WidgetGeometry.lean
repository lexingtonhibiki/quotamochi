namespace QuotaMochi.WidgetGeometry

/-!
# Subsystem 6 — Native HUD Geometry, Ball Unity & Spring Physics Convergence

Formal specification and machine-checked proofs for:
- `apps/native/src/ui/widget_view.rs` (`widget_grid`, credit footer non-chasm bound, ball ring)
- `apps/native/src/appearance.rs` (dimensions & credit strip constants)
- Locked decision **Q3 (Option A)**: credit rows hug directly beneath subscription rows (0px mid-card chasm)
- Critically-damped 60Hz HUD spring physics rest convergence with 0 idle wakeups.

Key theorems:
- `widget_grid_hover_invariant`
- `widget_grid_vertical_bounds`
- `widget_grid_whole_row_viewport`
- `credit_footer_hover_invariant`
- `credit_footer_non_chasm_bound`
- `credit_footer_exact_hug_when_tall`
- `ball_visual_semantic_unity`
- `ball_zero_percent_zero_arc`
- `ball_full_percent_full_arc`
- `ball_arc_monotone`
- `spring_energy_strict_contraction`
- `spring_terminates_finite_steps`
- `spring_settled_absorbing_zero_wakeups`
- `spring_interruptible_preserves_velocity`
-/

def WIDGET_MIN_W : Nat := 140
def WIDGET_MIN_H : Nat := 44
def WIDGET_MAX_W : Nat := 720
def WIDGET_MAX_H : Nat := 640
def MAX_WIDGET_CREDIT_POOLS : Nat := 4
def WIDGET_CREDIT_ROW_HEIGHT : Nat := 22
def WIDGET_CREDIT_OVERFLOW_HEIGHT : Nat := 14

def ROW_H_NARROW : Nat := 22
def ROW_H_EXPANDED : Nat := 46
def HEADER_H_NARROW : Nat := 18
def HEADER_H_EXPANDED : Nat := 28
def NARROW_FLOOR : Nat := 18
def CUE_H : Nat := 13

inductive CellForm where
  | narrow
  | expanded
  deriving DecidableEq, Repr, BEq

def rowHeightOf : CellForm → Nat
  | .narrow   => ROW_H_NARROW
  | .expanded => ROW_H_EXPANDED

def headerHeightOf : CellForm → Nat
  | .narrow   => HEADER_H_NARROW
  | .expanded => HEADER_H_EXPANDED

def padXOf : CellForm → Nat
  | .narrow   => 8
  | .expanded => 12

/-- Exact integer equivalence of `apps/native/src/ui/widget_view.rs::form_of`:
    `cell = (width - 24 - 72 - (c - 1) * 8) / c >= 104` iff `width >= 96 + (c - 1) * 8 + 104 * c`. -/
def formOf (width cols : Nat) : CellForm :=
  let c := max 1 cols
  if width ≥ 96 + (c - 1) * 8 + 104 * c then
    .expanded
  else
    .narrow

def padTopOf (height : Nat) : Nat :=
  if height ≥ 84 then 4 else 2

def padBottomOf (height : Nat) : Nat :=
  if height ≥ 84 then 6 else 3

def bodyHeightOf (height : Nat) (form : CellForm) : Nat :=
  height - padTopOf height - headerHeightOf form - padBottomOf height

def rowLayout (form : CellForm) (body rows : Nat) : Nat × Nat :=
  let rh := rowHeightOf form
  if rows == 0 || rows * rh ≤ body then
    (rh, 0)
  else
    let squeezed := body / rows
    if squeezed ≥ NARROW_FLOOR then
      (squeezed, 0)
    else
      (NARROW_FLOOR, CUE_H)

structure WidgetGrid where
  form : CellForm
  padX : Nat
  padTop : Nat
  padBottom : Nat
  headerH : Nat
  bodyTop : Nat
  bodyH : Nat
  rowH : Nat
  viewportH : Nat
  cueH : Nat
  deriving DecidableEq, Repr

/-- Strictly hover-invariant widget grid layout matching `apps/native/src/ui/widget_view.rs::widget_grid`. -/
def widgetGrid (width height : Nat) (_hovered : Bool) (cols rows : Nat) : WidgetGrid :=
  let padTop := padTopOf height
  let padBottom := padBottomOf height
  let initForm := formOf width cols
  let form :=
    if initForm == .expanded && rows * ROW_H_EXPANDED > bodyHeightOf height .expanded then
      .narrow
    else
      initForm
  let headerH := headerHeightOf form
  let bodyH := bodyHeightOf height form
  let (rowH, rawCueH) := rowLayout form bodyH rows
  let (viewportH, cueH) :=
    if rawCueH > 0 then
      if bodyH ≥ rawCueH then
        let visible := (bodyH - rawCueH) / rowH
        if visible ≥ 1 then
          (visible * rowH, rawCueH)
        else
          (bodyH, 0)
      else
        (bodyH, 0)
    else
      (bodyH, 0)
  { form := form
    padX := padXOf form
    padTop := padTop
    padBottom := padBottom
    headerH := headerH
    bodyTop := padTop + headerH
    bodyH := bodyH
    rowH := rowH
    viewportH := viewportH
    cueH := cueH }

/-- **Strict Hover-Invariance Theorem**: Toggling hover toolbar visibility NEVER alters
    form selection, top chrome height, row height, viewport height, or continuation cue. -/
theorem widget_grid_hover_invariant (w h cols rows : Nat) :
    widgetGrid w h false cols rows = widgetGrid w h true cols rows := by
  rfl

private theorem nat_div_le_div_right {a b c : Nat} (h : a ≤ b) : a / c ≤ b / c := by
  cases Nat.eq_zero_or_pos c with
  | inl hc => subst hc; simp
  | inr hc =>
    exact (Nat.le_div_iff_mul_le hc).mpr (Nat.le_trans (Nat.div_mul_le_self a c) h)

/-- **Vertical Containment & Disjointness Bound**: For every legal widget height `h ≥ 44`,
    all vertical bands (`bodyTop`, `viewportH`, `cueH`, `padBottom`) fit cleanly inside `[0, h]`. -/
theorem widget_grid_vertical_bounds (w h cols rows : Nat) (hovered : Bool)
    (hMin : h ≥ WIDGET_MIN_H) :
    let g := widgetGrid w h hovered cols rows
    g.bodyTop + g.viewportH + g.cueH + g.padBottom ≤ h := by
  unfold widgetGrid
  dsimp only
  generalize hFormEq :
    (if formOf w cols == .expanded && rows * ROW_H_EXPANDED > bodyHeightOf h .expanded then
      CellForm.narrow
    else
      formOf w cols) = form
  have hSumBody : padTopOf h + headerHeightOf form + bodyHeightOf h form + padBottomOf h = h := by
    unfold bodyHeightOf padTopOf padBottomOf headerHeightOf HEADER_H_NARROW HEADER_H_EXPANDED WIDGET_MIN_H at *
    cases form <;> (by_cases hh : h ≥ 84 <;> simp [hh] <;> omega)
  generalize hRowEq : rowLayout form (bodyHeightOf h form) rows = rl
  rcases rl with ⟨rowH, rawCueH⟩
  dsimp only
  split
  · split
    · split
      · have hmul : ((bodyHeightOf h form - rawCueH) / rowH) * rowH ≤ bodyHeightOf h form - rawCueH := by
          rw [Nat.mul_comm]
          exact Nat.mul_div_le (bodyHeightOf h form - rawCueH) rowH
        omega
      · omega
    · omega
  · omega

/-- **Whole-Row Viewport Soundness**: Whenever the continuation cue is shown (`cueH > 0`),
    `viewportH` is an exact positive integer multiple of `rowH` (never slices a row in half). -/
theorem widget_grid_whole_row_viewport (w h cols rows : Nat) (hovered : Bool)
    (hCue : (widgetGrid w h hovered cols rows).cueH > 0) :
    let g := widgetGrid w h hovered cols rows
    g.rowH > 0 ∧ g.viewportH % g.rowH = 0 ∧ g.viewportH ≥ g.rowH := by
  unfold widgetGrid at hCue ⊢
  dsimp only at hCue ⊢
  generalize hFormEq :
    (if formOf w cols == .expanded && rows * ROW_H_EXPANDED > bodyHeightOf h .expanded then
      CellForm.narrow
    else
      formOf w cols) = form at hCue ⊢
  have hRowPos : (rowLayout form (bodyHeightOf h form) rows).1 > 0 := by
    unfold rowLayout
    dsimp only
    split
    · cases form <;> simp [rowHeightOf, ROW_H_NARROW, ROW_H_EXPANDED]
    · split <;> (unfold NARROW_FLOOR at *; dsimp only; omega)
  generalize hRowEq : rowLayout form (bodyHeightOf h form) rows = rl at hCue hRowPos ⊢
  rcases rl with ⟨rowH, rawCueH⟩
  dsimp only at hCue hRowPos ⊢
  split at hCue
  · split at hCue
    · split at hCue
      · rename_i h1 h2 hvis
        simp only [h1, h2, hvis, ↓reduceIte]
        refine ⟨hRowPos, Nat.mul_mod_left _ _, ?_⟩
        calc rowH
            = 1 * rowH := (Nat.one_mul _).symm
          _ ≤ ((bodyHeightOf h form - rawCueH) / rowH) * rowH := Nat.mul_le_mul_right _ hvis
      · simp at hCue
    · simp at hCue
  · simp at hCue

/-! ### Q3 Option A — Credit Footer Non-Chasm Bound -/

def creditStripHeight (poolCount : Nat) : Nat :=
  if poolCount == 0 then
    0
  else
    min poolCount MAX_WIDGET_CREDIT_POOLS * WIDGET_CREDIT_ROW_HEIGHT +
      (if poolCount > MAX_WIDGET_CREDIT_POOLS then WIDGET_CREDIT_OVERFLOW_HEIGHT else 0)

structure CreditFooterLayout where
  grid : WidgetGrid
  creditH : Nat
  usedH : Nat
  bodyBottom : Nat
  footerTop : Nat
  footerBottom : Nat
  deriving DecidableEq, Repr

/-- Exact model of `apps/native/src/ui/widget_view.rs` credit footer anchoring (Q3 Option A):
    anchors the credit strip directly beneath the rendered ledger content (`usedH`),
    never leaving a blank chasm in the middle of a stretched widget. -/
def creditFooterLayout (w totalH : Nat) (hovered : Bool)
    (cols rows poolCount ledgerContentH : Nat) : CreditFooterLayout :=
  let creditH := creditStripHeight poolCount
  let ledgerTotalH := totalH - creditH
  let g := widgetGrid w ledgerTotalH hovered cols rows
  let bodyBottom := ledgerTotalH - g.padBottom
  let usedH :=
    if g.cueH > 0 then
      g.viewportH + g.cueH
    else
      min ledgerContentH g.viewportH
  let footerTop := min (g.bodyTop + usedH) bodyBottom
  { grid := g
    creditH := creditH
    usedH := usedH
    bodyBottom := bodyBottom
    footerTop := footerTop
    footerBottom := footerTop + creditH }

theorem credit_footer_hover_invariant (w totalH cols rows poolCount ledgerContentH : Nat) :
    creditFooterLayout w totalH false cols rows poolCount ledgerContentH =
      creditFooterLayout w totalH true cols rows poolCount ledgerContentH := by
  rfl

/-- **Credit Footer Non-Chasm & Containment Bound (Q3 Option A)**:
    1. `footerTop ≤ bodyTop + usedH` (hugs directly beneath rendered rows, 0px chasm);
    2. `bodyTop ≤ footerTop ∧ footerTop ≤ bodyBottom` (inside body bounds);
    3. `footerBottom ≤ totalH` (never overflows the bottom edge of the widget window). -/
theorem credit_footer_non_chasm_bound (w totalH : Nat) (hovered : Bool)
    (cols rows poolCount ledgerContentH : Nat)
    (hRoom : totalH ≥ creditStripHeight poolCount + WIDGET_MIN_H) :
    let fl := creditFooterLayout w totalH hovered cols rows poolCount ledgerContentH
    fl.footerTop ≤ fl.grid.bodyTop + fl.usedH ∧
    fl.grid.bodyTop ≤ fl.footerTop ∧
    fl.footerTop ≤ fl.bodyBottom ∧
    fl.footerBottom ≤ totalH := by
  unfold creditFooterLayout
  dsimp only
  have hLedgerMin : totalH - creditStripHeight poolCount ≥ WIDGET_MIN_H := by omega
  have hBounds := widget_grid_vertical_bounds w (totalH - creditStripHeight poolCount)
    cols rows hovered hLedgerMin
  dsimp only at hBounds
  generalize hg : widgetGrid w (totalH - creditStripHeight poolCount) hovered cols rows = g at hBounds ⊢
  have hBodyTopLeBottom : g.bodyTop ≤ totalH - creditStripHeight poolCount - g.padBottom := by omega
  refine ⟨Nat.min_le_left _ _, ?_, Nat.min_le_right _ _, ?_⟩
  · exact Nat.le_min.mpr ⟨Nat.le_add_right _ _, hBodyTopLeBottom⟩
  · have h1 : min (g.bodyTop + if g.cueH > 0 then g.viewportH + g.cueH else min ledgerContentH g.viewportH)
        (totalH - creditStripHeight poolCount - g.padBottom) ≤
        totalH - creditStripHeight poolCount - g.padBottom := Nat.min_le_right _ _
    omega

/-- When stretched taller than content (`cueH = 0`, `ledgerContentH ≤ viewportH`),
    the credit footer sits at the EXACT bottom of the last subscription row (`0px` gap). -/
theorem credit_footer_exact_hug_when_tall (w totalH : Nat) (hovered : Bool)
    (cols rows poolCount ledgerContentH : Nat)
    (hRoom : totalH ≥ creditStripHeight poolCount + WIDGET_MIN_H)
    (hNoCue : (widgetGrid w (totalH - creditStripHeight poolCount) hovered cols rows).cueH = 0)
    (hFits : ledgerContentH ≤
      (widgetGrid w (totalH - creditStripHeight poolCount) hovered cols rows).viewportH) :
    let fl := creditFooterLayout w totalH hovered cols rows poolCount ledgerContentH
    fl.footerTop = fl.grid.bodyTop + ledgerContentH := by
  unfold creditFooterLayout
  dsimp only
  have hLedgerMin : totalH - creditStripHeight poolCount ≥ WIDGET_MIN_H := by omega
  have hBounds := widget_grid_vertical_bounds w (totalH - creditStripHeight poolCount)
    cols rows hovered hLedgerMin
  dsimp only at hBounds
  generalize hg : widgetGrid w (totalH - creditStripHeight poolCount) hovered cols rows = g
    at hBounds hNoCue hFits ⊢
  have hmin1 : min ledgerContentH g.viewportH = ledgerContentH := Nat.min_eq_left hFits
  have hle : g.bodyTop + ledgerContentH ≤ totalH - creditStripHeight poolCount - g.padBottom := by omega
  simp only [hNoCue, Nat.lt_irrefl, ↓reduceIte, hmin1]
  exact Nat.min_eq_left hle

/-! ### Floating Ball Visual-Semantic Unity -/

def BPS_SCALE : Nat := 10000

/-- Exact rational arc fraction `(numerator, 10000)` synchronized with center basis-point percentage. -/
def ballArcBps (centerBps : Nat) : Nat :=
  min centerBps BPS_SCALE

def ballArcFraction (centerBps : Nat) : Nat × Nat :=
  (ballArcBps centerBps, BPS_SCALE)

def ballArcSpanMillideg (spanMillideg centerBps : Nat) : Nat :=
  spanMillideg * ballArcBps centerBps / BPS_SCALE

def ballArcVisible (centerBps : Nat) : Bool :=
  decide (ballArcBps centerBps > 0)

/-- **Ball Visual-Semantic Unity**: For any valid center reading `centerBps ≤ 10000`,
    the arc fraction equals `centerBps / 10000` identically. -/
theorem ball_visual_semantic_unity (centerBps : Nat) (hValid : centerBps ≤ BPS_SCALE) :
    ballArcFraction centerBps = (centerBps, BPS_SCALE) ∧
    ballArcBps centerBps = centerBps := by
  unfold ballArcFraction ballArcBps
  have hmin : min centerBps BPS_SCALE = centerBps := Nat.min_eq_left hValid
  simp [hmin]

/-- **Zero-Percent Zero-Arc Law**: When the center reading is `0%` (`centerBps = 0`),
    the rendered arc fraction is strictly `0 / 10000`, arc sweep is `0`, and no filled arc is drawn. -/
theorem ball_zero_percent_zero_arc (spanMillideg : Nat) :
    ballArcFraction 0 = (0, BPS_SCALE) ∧
    ballArcBps 0 = 0 ∧
    ballArcSpanMillideg spanMillideg 0 = 0 ∧
    ballArcVisible 0 = false := by
  simp [ballArcFraction, ballArcBps, ballArcSpanMillideg, ballArcVisible, BPS_SCALE]

/-- At `100%` (`centerBps = 10000`), the arc covers the full segment span exactly. -/
theorem ball_full_percent_full_arc (spanMillideg : Nat) :
    ballArcSpanMillideg spanMillideg BPS_SCALE = spanMillideg := by
  unfold ballArcSpanMillideg ballArcBps BPS_SCALE
  simp

theorem ball_arc_monotone (spanMillideg b1 b2 : Nat) (hle : b1 ≤ b2) :
    ballArcBps b1 ≤ ballArcBps b2 ∧
    ballArcSpanMillideg spanMillideg b1 ≤ ballArcSpanMillideg spanMillideg b2 := by
  unfold ballArcBps ballArcSpanMillideg
  have hm : min b1 BPS_SCALE ≤ min b2 BPS_SCALE := by omega
  refine ⟨hm, nat_div_le_div_right (Nat.mul_le_mul_left spanMillideg hm)⟩

/-! ### Critically-Damped 60Hz Spring Physics Rest Convergence -/

def SPRING_OMEGA : Int := 22
def SPRING_FPS : Nat := 60
def SPRING_DECAY_NUM : Int := 689
def SPRING_DECAY_DEN : Nat := 1000

/-- Signed integer division truncated toward zero (matches Rust/C integer division). -/
def truncDiv (a : Int) (b : Nat) : Int :=
  if a ≥ 0 then Int.ofNat (a.natAbs / b)
  else -Int.ofNat (a.natAbs / b)

private theorem truncDiv_natAbs (a : Int) (b : Nat) :
    (truncDiv a b).natAbs = a.natAbs / b := by
  unfold truncDiv
  split
  · exact Int.natAbs_ofNat (a.natAbs / b)
  · rw [Int.natAbs_neg]; exact Int.natAbs_ofNat (a.natAbs / b)

structure SpringState where
  x : Int
  v : Int
  target : Int
  epsPos : Nat
  epsVel : Nat
  settled : Bool
  deriving DecidableEq, Repr

def springAtRest (s : SpringState) : Bool :=
  decide ((s.x - s.target).natAbs ≤ s.epsPos) && decide (s.v.natAbs ≤ s.epsVel)

/-- Discrete Lyapunov energy `E(d, u) = |d| + |u|` in transformed critically-damped
    coordinates `d = x - target`, `u = v + ω * d` (0 when settled). -/
def springEnergy (s : SpringState) : Nat :=
  if s.settled then 0
  else (s.x - s.target).natAbs + (s.v + SPRING_OMEGA * (s.x - s.target)).natAbs

/-- One exact 60Hz critically-damped physics frame (`ζ = 1.0`, `ω = 22 rad/s`, `e^{-ω/60} ≈ 0.689`)
    with hard equilibrium snap gate. -/
def springStep (s : SpringState) : SpringState :=
  if s.settled then
    s
  else if springAtRest s then
    { s with x := s.target, v := 0, settled := true }
  else
    let d := s.x - s.target
    let u := s.v + SPRING_OMEGA * d
    let d' := truncDiv (SPRING_DECAY_NUM * (d + truncDiv u SPRING_FPS)) SPRING_DECAY_DEN
    let u' := truncDiv (SPRING_DECAY_NUM * u) SPRING_DECAY_DEN
    let x' := s.target + d'
    let v' := u' - SPRING_OMEGA * d'
    let next : SpringState := { s with x := x', v := v', settled := false }
    if springAtRest next then
      { next with x := s.target, v := 0, settled := true }
    else
      next

def springIterate : Nat → SpringState → SpringState
  | 0, s     => s
  | n + 1, s => springIterate n (springStep s)

def springNeedsRepaint (s : SpringState) : Bool :=
  !s.settled

def springIdleWakeups (s : SpringState) : Nat :=
  if springNeedsRepaint s then 1 else 0

/-- Interruptible target update: preserves position `x` and velocity `v` continuously mid-flight. -/
def springRetarget (s : SpringState) (newTarget : Int) : SpringState :=
  { s with target := newTarget, settled := false }

private theorem natAbs_add_le (a b : Int) : (a + b).natAbs ≤ a.natAbs + b.natAbs :=
  Int.natAbs_add_le a b

private theorem raw_step_energy_contract (d u : Int) :
    let d' := truncDiv (SPRING_DECAY_NUM * (d + truncDiv u SPRING_FPS)) SPRING_DECAY_DEN
    let u' := truncDiv (SPRING_DECAY_NUM * u) SPRING_DECAY_DEN
    d'.natAbs + u'.natAbs ≤ (701 * (d.natAbs + u.natAbs)) / 1000 := by
  dsimp only
  rw [truncDiv_natAbs, truncDiv_natAbs]
  unfold SPRING_DECAY_NUM SPRING_DECAY_DEN SPRING_FPS
  have h1 : (689 * (d + truncDiv u 60)).natAbs = 689 * (d + truncDiv u 60).natAbs := by
    rw [Int.natAbs_mul]; rfl
  have h2 : (689 * u).natAbs = 689 * u.natAbs := by
    rw [Int.natAbs_mul]; rfl
  rw [h1, h2]
  have hadd : (d + truncDiv u 60).natAbs ≤ d.natAbs + u.natAbs / 60 := by
    have h := natAbs_add_le d (truncDiv u 60)
    rw [truncDiv_natAbs] at h
    exact h
  have hmul1 : 689 * (d + truncDiv u 60).natAbs ≤ 689 * (d.natAbs + u.natAbs / 60) :=
    Nat.mul_le_mul_left 689 hadd
  have hdiv1 : 689 * (d + truncDiv u 60).natAbs / 1000 ≤
      689 * (d.natAbs + u.natAbs / 60) / 1000 :=
    nat_div_le_div_right hmul1
  omega

/-- **Strict Lyapunov Energy Contraction**: Every non-settled spring step strictly reduces
    the discrete Lyapunov energy `E(s') < E(s)` (contracting by `≤ 0.701` per 60Hz frame). -/
theorem spring_energy_strict_contraction (s : SpringState)
    (hActive : s.settled = false) (hPos : springEnergy s > 0) :
    springEnergy (springStep s) < springEnergy s := by
  unfold springStep
  simp only [hActive, Bool.false_eq_true, ↓reduceIte]
  split
  · simp [springEnergy]; exact hPos
  · split
    · simp [springEnergy]; exact hPos
    · unfold springEnergy at hPos ⊢
      simp only [hActive, Bool.false_eq_true, ↓reduceIte] at hPos ⊢
      let d := s.x - s.target
      let u := s.v + SPRING_OMEGA * d
      let d' := truncDiv (SPRING_DECAY_NUM * (d + truncDiv u SPRING_FPS)) SPRING_DECAY_DEN
      let u' := truncDiv (SPRING_DECAY_NUM * u) SPRING_DECAY_DEN
      have hdx : s.target + d' - s.target = d' := by omega
      have huv : u' - SPRING_OMEGA * d' + SPRING_OMEGA * d' = u' := by omega
      change (s.target + d' - s.target).natAbs +
          (u' - SPRING_OMEGA * d' + SPRING_OMEGA * (s.target + d' - s.target)).natAbs <
        d.natAbs + u.natAbs
      change d.natAbs + u.natAbs > 0 at hPos
      rw [hdx, huv]
      have hc := raw_step_energy_contract d u
      omega

private theorem spring_zero_energy_settles (s : SpringState) (hZero : springEnergy s = 0) :
    (springStep s).settled = true ∧
    (s.settled = false → (springStep s).x = s.target ∧ (springStep s).v = 0) := by
  cases hset : s.settled with
  | true =>
    exact ⟨by simp [springStep, hset], by intro h; cases h⟩
  | false =>
    unfold springEnergy at hZero
    simp only [hset, Bool.false_eq_true, ↓reduceIte] at hZero
    have hd0 : (s.x - s.target).natAbs = 0 := by omega
    have hu0 : (s.v + SPRING_OMEGA * (s.x - s.target)).natAbs = 0 := by omega
    have hd : s.x - s.target = 0 := Int.natAbs_eq_zero.mp hd0
    have hu : s.v + SPRING_OMEGA * (s.x - s.target) = 0 := Int.natAbs_eq_zero.mp hu0
    have hv : s.v = 0 := by rw [hd] at hu; omega
    have hrest : springAtRest s = true := by
      unfold springAtRest
      simp [hd, hv]
    simp [springStep, hset, hrest]

private theorem springIterate_settled_fixed (m : Nat) (st : SpringState)
    (hst : st.settled = true) :
    springIterate m st = st := by
  induction m with
  | zero => rfl
  | succ m ihm =>
    simp only [springIterate]
    have h1 : springStep st = st := by simp [springStep, hst]
    rw [h1]
    exact ihm

private theorem spring_converges_within (k : Nat) :
    ∀ s : SpringState, springEnergy s ≤ k →
      (springIterate (k + 1) s).settled = true ∧
      (s.settled = false →
        (springIterate (k + 1) s).x = s.target ∧
        (springIterate (k + 1) s).v = 0) := by
  induction k with
  | zero =>
    intro s hle
    have h0 : springEnergy s = 0 := by omega
    simpa [springIterate] using spring_zero_energy_settles s h0
  | succ k ih =>
    intro s hle
    cases hset : s.settled with
    | true =>
      rw [springIterate_settled_fixed (k + 2) s hset]
      exact ⟨hset, by intro h; cases h⟩
    | false =>
      cases Nat.eq_zero_or_pos (springEnergy s) with
      | inl h0 =>
        have hstep := spring_zero_energy_settles s h0
        have hnextSet : (springStep s).settled = true := hstep.1
        have hnextEq : (springStep s).x = s.target ∧ (springStep s).v = 0 := hstep.2 hset
        rw [springIterate, springIterate_settled_fixed (k + 1) (springStep s) hnextSet]
        exact ⟨hnextSet, fun _ => hnextEq⟩
      | inr hpos =>
        have hlt := spring_energy_strict_contraction s hset hpos
        have hle' : springEnergy (springStep s) ≤ k := by omega
        have htar : (springStep s).target = s.target := by
          unfold springStep
          simp only [hset, Bool.false_eq_true, ↓reduceIte]
          split
          · rfl
          · split <;> rfl
        cases hnextSet : (springStep s).settled with
        | true =>
          have hsnap : (springStep s).x = s.target ∧ (springStep s).v = 0 := by
            unfold springStep at hnextSet ⊢
            simp only [hset, Bool.false_eq_true, ↓reduceIte] at hnextSet ⊢
            split at hnextSet
            · rename_i hr; simp [hr]
            · rename_i hr
              split at hnextSet
              · rename_i hr2; simp [hr, hr2]
              · simp at hnextSet
          rw [springIterate, springIterate_settled_fixed (k + 1) (springStep s) hnextSet]
          exact ⟨hnextSet, fun _ => hsnap⟩
        | false =>
          have hrec := ih (springStep s) hle'
          rw [springIterate]
          exact ⟨hrec.1, fun _ => by rw [← htar]; exact hrec.2 hnextSet⟩

/-- **Spring Settled Absorbing & Zero-Idle-Wakeup Theorem**: Once settled, every future
    step is a strict fixed point requiring `0` repaints and `0` idle wakeups. -/
theorem spring_settled_absorbing_zero_wakeups (s : SpringState) (hSet : s.settled = true)
    (k : Nat) :
    springIterate k s = s ∧
    springNeedsRepaint (springIterate k s) = false ∧
    springIdleWakeups (springIterate k s) = 0 := by
  have hfix : springIterate k s = s := by
    induction k with
    | zero => rfl
    | succ k ih =>
      simp only [springIterate]
      have h1 : springStep s = s := by simp [springStep, hSet]
      rw [h1]
      exact ih
  rw [hfix]
  exact ⟨rfl, by simp [springNeedsRepaint, hSet], by simp [springIdleWakeups, springNeedsRepaint, hSet]⟩

/-- **Spring Physics Finite-Step Rest Convergence**: From ANY initial `(x, v, target)`, the
    discrete critically-damped 60Hz spring settles in finite steps `N ≤ springEnergy s + 1`,
    snapping cleanly to `(target, 0)` with `0` idle wakeups forever thereafter. -/
theorem spring_terminates_finite_steps (s : SpringState) (hStart : s.settled = false) :
    ∃ N : Nat,
      N ≤ springEnergy s + 1 ∧
      let sN := springIterate N s
      sN.settled = true ∧
      sN.x = s.target ∧
      sN.v = 0 ∧
      (∀ k : Nat, springIdleWakeups (springIterate k sN) = 0) := by
  refine ⟨springEnergy s + 1, Nat.le_refl _, ?_⟩
  have hconv := spring_converges_within (springEnergy s) s (Nat.le_refl _)
  have hset := hconv.1
  have hxv := hconv.2 hStart
  refine ⟨hset, hxv.1, hxv.2, ?_⟩
  intro k
  exact (spring_settled_absorbing_zero_wakeups _ hset k).2.2

/-- **Interruptible Retargeting**: Changing target mid-flight preserves continuous position `x`
    and velocity `v` (zero discontinuous jump) and still converges in finite steps. -/
theorem spring_interruptible_preserves_velocity (s : SpringState) (newTarget : Int) :
    let s' := springRetarget s newTarget
    s'.x = s.x ∧
    s'.v = s.v ∧
    s'.target = newTarget ∧
    ∃ N : Nat,
      (springIterate N s').settled = true ∧
      (springIterate N s').x = newTarget ∧
      (springIterate N s').v = 0 := by
  refine ⟨rfl, rfl, rfl, ?_⟩
  rcases spring_terminates_finite_steps (springRetarget s newTarget) rfl with
    ⟨N, _, hset, hx, hv, _⟩
  exact ⟨N, hset, hx, hv⟩

end QuotaMochi.WidgetGeometry
