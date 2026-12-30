---
name: quotamochi-ui-physics
description: >-
  Project-local frontier UI engineering, spatial layout, optical craft, and spring-physics
  motion discipline (v2: Emil Kowalski × Rauno Freiberg × Linear Spatial Telemetry × Anti-Slop
  Craft) for QuotaMochi's dual-surface stack (Rust/egui CPU software-rasterized HUD + WebView2
  HTML/CSS/JS studio). Use whenever designing, implementing, polishing, or reviewing QuotaMochi
  layouts, widgets, floating orb/rings, CSS tokens, context menus, telemetry charts, transitions,
  spring animations, depletion effects, or visual regressions.
---

# QuotaMochi UI & Physics Motion Discipline (v2)

QuotaMochi ships two tightly paired surfaces under a strict **`< 15 MB` resident memory** and
**`~0%` idle CPU** budget:

| Surface | Stack & Key Files | Rendering Constraints |
| :--- | :--- | :--- |
| **Native HUD** | Rust + `egui` + CPU `SoftwarePainter` (`apps/native/src/software.rs`, `renderer.rs`, `effects.rs`, `balance_motion.rs`, `ui/orb.rs`, `ui/spring.rs`, `ui/ring.rs`, `ui/burn.rs`, `ui/tokens.rs`) | No GPU MSAA; transparent per-pixel layered `UpdateLayeredWindow` orb (`72px` canvas / `60px` core); bounded dirty regions; repaint ONLY while a transition/effect is active. |
| **WebView2 Studio** | Vanilla HTML/CSS/JS (`apps/web-host/ui/tokens.css`, `base.css`, `components.css`, `pages.css`, `chart.js`, `effects.js`) | Dual-mode `[data-mode="light"\|"dark"]` + 4 `[data-material]` presets (`porcelain`, `telemetry`, `mochi`, `swiss`); replica geometry matches native (`252`/`344`/`428`px, `72`px orb, `14×72`px handle). |

Never trade legibility, responsiveness, or idle sleep for visual theatrics. Every pixel and frame
must justify its cost.

---

## 1. Animation Decision Gate

Run every proposed animation through three gates before writing a single line:

1. **Frequency Test**: High-frequency interactions (tab switching, row selection, theme/mode toggle,
   keyboard shortcuts, search filtering) MUST be **instant (`0ms`) or `< 100ms`** (`--d-press: 80ms`,
   tactile press `scale(.98)`). Never make a user wait on a 250ms animation they trigger 50 times/day.
2. **Causality & Purpose Only**: Animate only to clarify physical or state causality — quota drop
   ghost trail (`.meter-ghost`), real-sample depletion recoil (`effects.js`, `balance_motion.rs`),
   edge-dock morph (`DockMotion`), or spatial disclosure (`detail-wrap`, `cp-lots`). **Zero**
   gratuitous idle bounce, ambient shimmer, or looping glow.
3. **Real-Sample Trigger Law**: Depletion particles (`EffectPreset`: `particles <= 24`,
   `trail_millis` `150..=1200`), balance debit fragments (`balance_motion.rs`: integer decimal math,
   max 5 fragments, `EFFECT_DURATION = 4200ms`), and Web canvas impacts (`effects.js`: pool `96`,
   max `4` staggered impacts @ `60ms`) fire ONLY on genuinely newer, healthy, non-mock samples.
   Cached reads and quota-reset jumps NEVER spawn burn/debit FX.

---

## 2. Spring Physics Law (Rust HUD & CSS/JS Web)

Replace arbitrary linear/cubic guesses for interactive physics with a damped harmonic oscillator
(`m = 1`): `a = -k · (x - target) - c · v`, damping ratio `ζ = c / (2 · √k)`.

### Tuned Spring Presets

| Regime | Damping `ζ` | Parameters (`m = 1`) | Approx. Settle | Use For |
| :--- | :--- | :--- | :--- | :--- |
| **Snappy HUD Settle (Default)** | `1.0` (critically damped) | `k = 500`, `c = 44.72` | `0.18s–0.24s` | HUD expand/collapse, popover settle, meter needle/value settle, focus-card transitions. Zero overshoot. |
| **Calm Panel Settle** | `1.0` (critically damped) | `k = 320`, `c = 35.78` | `0.24s–0.28s` | Larger layout shifts, drawer/disclosure reveals. |
| **Organic Physical Settle** | `≈ 0.82` (subtle underdamped) | `k = 380`, `c = 32.0` | `0.24s–0.30s` | Floating ball drag-release, edge-dock snap, depletion recoil, switch thumb squish (`--ease-squish`). |

- **Hard Floor**: NEVER use `ζ < 0.72` (cartoonish rubber wobble destroys instrument-grade trust).
- **Semi-Implicit Euler + `dt` Clamp**: Step `v += a * dt; x += v * dt` with `dt = dt.min(1.0 / 30.0)`
  (or 2 substeps on hitch frames) so CPU software-rasterizer stalls can never destabilize a spring.

### Interruptibility (Continuous Velocity Preservation)

- When a target changes mid-flight (**hover enter → leave**, **drag → edge-snap**, **quota drop →
  refill**), update `target` ONLY — preserve current `(x, v)`. Never reset `x` to start or zero `v`.
- In CSS, prefer interruptible transitions (`transition:` over one-shot `@keyframes`) for hover,
  focus, switch, and disclosure states so reversing mid-motion smoothly unwinds without a visual jump.

### Zero-Idle-CPU Equilibrium Gate

Every animated state MUST enforce an explicit rest gate:

```rust
// Rust HUD (pixels or normalized units): settle cleanly, then stop waking the event loop.
const EPS_X: f32 = 0.05; // 0.001 for normalized 0..1 values
const EPS_V: f32 = 0.10; // 0.005 for normalized 0..1 values
if (x - target).abs() < EPS_X && v.abs() < EPS_V {
    x = target;
    v = 0.0;
    active = false; // Do NOT call ctx.request_repaint*() once all springs & effects settle.
}
```

- **Rust HUD**: While active, pace repaints intentionally (`DOCK_FRAME_INTERVAL = 16ms`,
  `SPILL_REPAINT = 33ms`, `BURST_REPAINT = 50ms`). Once settled, emit **0** repaint requests.
- **WebView2**: Cancel `requestAnimationFrame` immediately when `particles`, `floats`, `rings`,
  `queue`, and spring tracks are all empty/at rest (`effects.js` pattern).

### Asymmetric Timing, Compositor Rules & Reduced-Motion Parity

- **Asymmetric Timing**: Exits are faster than entrances — enter `200–220ms` (`--d-base`,
  `--ease-base` / `THEME_WIPE_DURATION = 200ms`), exit `140–150ms` (`--d-fast`, `--ease-press`,
  `.toast.is-leaving` `150ms`), press feedback `80ms` (`--d-press`).
- **Compositor-Only Web Properties**: Animate ONLY `transform`, `opacity`, and `clip-path` (or
  `grid-template-rows: 0fr -> 1fr` for accordion disclosures). Never animate `width`, `height`,
  `top`, `left`, or `box-shadow` in hot loops (scale `.meter-ghost` via `scaleX`, not `width`).
- **Native Dirty-Region Discipline**: Restrict software blends to the affected rect
  (`ThemeWipe::compose` bounds) and stay within `EffectPreset` caps (`particles <= 24`, `intensity <= 150`).
- **Never Scale From `0`**: Popovers, menus, dialogs, and tooltips enter from `scale(0.96)` +
  `opacity: 0` (or `translateY(6–8px)`) with `transform-origin` anchored to the trigger or dock edge.
- **Reduced-Motion Parity**: Honor ALL THREE gates in lockstep:
  1. `@media (prefers-reduced-motion: reduce)` (`:root:not([data-motion="full"])` in `tokens.css`)
  2. `[data-motion="reduced"]` attribute (zeroes all `--d-*`, disables `.page-enter`/`.meter-ghost` animation)
  3. Native `model.reduce_motion()` / `prefs.theme_rotation.reduce_motion`
  When reduced motion is active, disable springs, particles, and rAF loops while keeping static
  semantic cues (striped ghost band, static burn line, status tint) fully legible.

---

## 3. Optical & Visual Hierarchy Discipline

- **Figure-Ground Unity**: Circular HUD instruments (the `56px` floating ball and its segmented
  ring in `ui/ring.rs`) MUST sit directly on a clean transparent layered window
  (`SoftwarePainter::paint_transparent`) or pure circular mask — NEVER trap a circular gauge inside
  a clashing square grey box, opaque rectangular halo, or redundant outer border.
- **Visual-Semantic Unity (Single Source of Truth)**: Graphic fills, arc sweeps, status bands, and
  numeric readouts MUST derive from the exact same clamped metric and state.
  - NEVER display a `70%` green arc around a red `0%` readout or mix an account's 5h ring with a 1w number.
  - Enforce QuotaMochi's state grammar identically across native and web: `exhausted` = hatched track
    / rung texture + `--critical`; `limited`/`stale` = muted opacity + 45° diagonal hatch;
    `missing`/`pending` = dashed track, no fill; `none` = `1px` hairline rule.
  - Keep the 10 account identity hues (`--acct-indigo`..`--acct-ink`) strictly disjoint from status
    hues (`--low` amber, `--critical` vermilion, `--ok` green) and `QuotaColors` (`healthy`/`watch`/`urgent`).
- **Optical Alignment & Tabular Numerals**:
  - Every numeric readout, percentage, balance, and countdown MUST use tabular figures:
    `font-variant-numeric: tabular-nums; font-feature-settings: "tnum" 1` (Web `.num`/`.value`/`.meter-text`)
    and `ui::tokens::number` (Native) so live ticks never jitter horizontally.
  - Center glyphs optically, not just geometrically: shift play icons, chevrons, and large digits
    inside the `56px` ball by visual center of mass (cap-height midpoint, compensating `%` suffix weight).
- **Crisp Anti-Aliasing on Software Rasterizer**:
  - `SoftwarePainter` rasterizes on CPU without hardware MSAA. Curved HUD geometry (floating ball
    disc, segmented progress rings, corner masks, circular dots) MUST use analytic SDF smoothstep
    coverage (`clamp(0.5 - dist_px, 0.0, 1.0)`) or supersampled AA — never jagged low-segment
    polylines or hard 1-bit pixel masks.
  - Snap `1px` hairlines, progress edges, and tick marks to physical pixels: `(v * ppp).round() / ppp`.
- **Scannable Dense Lists & Affordances**:
  - Identify rows with a `2–3px` left accent spine (`.ledger-spine`, `.replica-spine`) + fixed-column
    alignment so eyes scan down columns without zig-zagging.
  - Dense account/pool lists MUST provide clear search/filter/sort cues, keyboard focus rings
    (`:focus-visible` `2px solid var(--accent)` + `2px` offset), and tactile drag-reorder states
    (`.is-reordering` suppresses text selection; `.is-over` draws `inset 0 2px 0 var(--accent)`).
- **Multi-Script Typography Safety (CJK / Hangul / Cyrillic / Latin)**:
  - Preserve full fallback stacks (`Segoe UI Variable` → `Microsoft YaHei UI` → `PingFang SC` →
    `Noto Sans SC` → `system-ui`) and test with CJK/Hangul/long Cyrillic strings.
  - Put `min-width: 0` on every flex/grid text child; use single-line ellipsis (`white-space: nowrap;
    overflow: hidden; text-overflow: ellipsis`) in fixed-height HUD rows (`22px`/`46px`) and
    wrapping layouts (`.topbar` `flex-wrap: wrap` + `grid-template-rows: auto minmax(0, 1fr)`) in
    toolbars so localized labels never overlap or clip ascenders/descenders.
- **Light/Dark Material Discipline**: Light mode (`[data-mode="light"]`, `--fx-glow: 0`) uses crisp
  alpha-blended ink and hairline elevation (`--shadow-card`), NEVER additive neon glow. Dark mode
  (`[data-mode="dark"]`, `--fx-glow: 1`) uses top-edge specular inset (`inset 0 1px 0 rgba(255,255,255,.04)`)
  for depth. Respect `[data-material]` variables (`--radius-scale`, `--bar-h`, `--bar-radius`, `--bar-ticks`)
  instead of hardcoding corner radii.

---

## 4. Frontier Desktop Craft Laws (v2 — Root-Cause Rules)

Five binding architectural laws distilled from real user testing (Emil Kowalski × Rauno Freiberg × Linear Spatial Telemetry × Anti-Slop Restraint):

### Law A — Spatial Anchor Consistency
- Across **every** desktop view (`Accounts`, `Settings`, `Theme`), the **fixed / sticky anchor surface ALWAYS sits on the LEFT**, and the **dynamic scrollable controls ALWAYS sit on the RIGHT**. Never flip anchor polarity between tabs (Theme's live Preview MUST dock left, matching Accounts' sidebar and Settings' anchor rail).
- Keep preset / theme card grids **optically balanced** (even row occupancy: `2×3` or `3×2` — never leave a lonely orphan 5th card in a 2-column grid).

### Law B — Native App Illusion & Custom Context Menu
- A desktop WebView2 application MUST NEVER leak raw Chromium context menus (`返回 / 刷新 / 另存为 / 打印 / 更多工具`).
- Suppress default `contextmenu` globally outside editable `<input>` / `<textarea>` / explicit selectable text regions, and provide an **origin-aware spring menu** (`scale(0.96) -> 1`, `opacity: 0 -> 1`, `150ms`, `Esc` + outside-click close) containing high-frequency row actions (Refresh, Widget toggle, Solo-focus in Trend, Copy `aqd` target ID, Edit alias/short name).
- Keep secondary metadata clean: hide folded/monthly windows (e.g. Codex `43200m` / `1m`) cleanly behind the `含月度` toggle instead of leaking phantom standalone rows.

### Law C — Kinetic Bulletin Deck (Zero Hero Waste)
- Never waste >50% of the top hero band on a single static alert card with dead white space.
- Surface multiple orthogonal high-signal states (Tightest Blocker, Best Route Recommendation, Expiring Credits, Fastest Burn, Upcoming Reset) in a compact **horizontally draggable / flickable spring-momentum card rail** (`pointerdown`/`move`/`up` inertia + gentle snap + Shift/wheel glide + soft edge-fade masks). Clicking any card cross-focuses the corresponding target in the Ledger and Trend chart immediately.

### Law D — Zero-Vertical-Blocking Cockpit & Chromatic Telemetry
- Never bury live Telemetry (`Trend`) and `Credit Pools` underneath a tall vertical ledger sausage ("上下阻塞"). Keep Ledger + Trend + Credits spatially co-visible via split cockpit, horizon band, or resizable command dock so users never fight vertical scrolling to correlate state.
- **Chromatic Telemetry**: Every account curve in the trend chart MUST carry its own vivid, status-safe identity hue (never monochrome grey spaghetti). Support **adaptive time zoom** (`1h / 5h / 24h / 7d`) so active consumption isn't compressed into the rightmost 5%, **interactive crosshair scrub** with floating tabular tooltip, spotlight-on-hover (`other curves dim to ~0.18`), and collision-free endpoint labels.

### Law E — Anti-Slop Craft & Restraint Checklist
- **Optical alignment over blind centering**: compensate digit visual mass, badge baselines, and chevron offsets.
- **Layered surface depth**: prefer crisp `1px` hairlines (`border` + subtle elevation shift) over muddy shadows or neon glow clutter.
- **Collapse secondary actions**: never dump 6–7 loud buttons onto a credit card row; surface **1 primary CTA** + compact icon actions / `···` overflow menu.
- **Complete interaction states**: every interactive control defines `default`, `hover`, `active` (`scale(.98)`), `focus-visible` (`2px` accent ring + offset), and `disabled`.
- **Zero-Idle-CPU invariant**: springs, momentum flicks, and hover spotlights settle strictly to equilibrium (`0.000%` idle CPU, zero lingering `rAF`).

---

## 5. Verification Gate (Mandatory Before Sign-Off)

Never approve UI or motion changes from source inspection alone. Produce both checks below:

### A. Before / After / Why Review Checklist

For every UI or motion edit, explicitly record:
- **Before**: Concrete defect observed (e.g., square halo behind ball, jagged arc edge, idle repaint
  burning 4% CPU, mismatched `0%` text vs filled arc, jittering countdown).
- **After**: Exact visual/physical change made and tokens/parameters used (`k`, `c`, `ζ`, `ε`, CSS vars).
- **Why**: How it improves scan speed, figure-ground clarity, interruptibility, or resource budget.

### B. Real Screenshot & Idle-Telemetry Inspection Mandate

1. **Capture & Inspect Real Screenshots**: Render and visually inspect the actual changed surfaces —
   Native HUD (narrow `252px`, expanded `344px`, floating ball `56px`, edge handle `14×72px` over
   both light and dark desktop backdrops) and/or WebView2 Studio (`light` + `dark`, narrow + wide
   widths, plus CJK/Latin labels when layout or typography changed).
2. **Audit Visual Invariants on the Pixels**:
   - No square box or fringe halo around circular gauges; crisp smooth ring edges at 100% & 150%+ DPI.
   - Numeric percentage, state badge, and bar/arc fill agree 100% across healthy, low, critical,
     exhausted, stale, and missing states.
   - Zero clipped glyphs, overlapping headers, or horizontally jumping digits.
3. **Verify Motion & Zero-Idle-CPU**:
   - Interrupt every new animation mid-flight (rapid hover/toggle/drag) — verify smooth velocity handoff.
   - Toggle `[data-motion="reduced"]` / OS reduced motion — verify zero animations/rAF and intact static cues.
   - Wait 2s after motion settles — confirm **`~0%` idle CPU** (no active `rAF`, no lingering
     `request_repaint*`), and resident memory stays within `< 15 MB` budget.
