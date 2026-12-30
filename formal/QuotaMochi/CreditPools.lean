namespace QuotaMochi.CreditPools

/-!
# Subsystem 2 — Credit Pools, Lot Conservation & Custom/Harness Domain Safety

Formal specification and machine-checked proofs for `crates/quota-core/src/credits.rs`,
`docs/credit-pools.md`, and locked product decision **Q2 (Option B + Custom/Harness Pools)**:
freeze `(pool, lots[], total?, remaining?, expiry, source?, scope?)` conservation & expiry
in v2.0, while supporting custom user-registered credit pools and harness-polled credit pools.

Key theorems:
- `parseMinor_formatPlain_roundtrip`
- `half_open_boundary`
- `checkin_d1_to_d30_ramp`
- `checkin_d31_minus_1s_half_open`
- `checkin_d31_steady`
- `checkin_31_lot_staggered_overlap`
- `checkin_d31_to_d61_decay`
- `checkin_d61_zero`
- `no_total_no_pct`
- `official_remaining_preserved_and_mismatch_flagged`
- `past_expiry_forces_stale_and_unavailable`
- `cross_unit_switch_isolates_draft`
- `custom_pool_domain_safety`
- `custom_and_harness_pools_preserve_zero_fabrication`
-/

def SEC_PER_DAY : Int := 86400
def LOT_VALIDITY_SECS : Int := 30 * 86400
def CREDIT_STALE_AGE_SECS : Int := 1800
def MAX_CLOCK_SKEW_SECS : Int := 300

inductive UnitKind where
  | usd
  | cny
  | token
  | request
  | credit
  deriving DecidableEq, Repr, BEq

/-! ### Exact Integer Minor-Unit Codec (`parseMinor` / `formatPlain`) -/

def digitChar (d : Nat) : Char :=
  Char.ofNat (48 + d)

def charDigit? (c : Char) : Option Nat :=
  if 48 ≤ c.toNat ∧ c.toNat ≤ 57 then some (c.toNat - 48) else none

def natToFixedDigits : Nat → Nat → List Char
  | 0, _ => []
  | w + 1, n => natToFixedDigits w (n / 10) ++ [digitChar (n % 10)]

def natToWholeDigitsAux : Nat → Nat → List Char
  | 0, n => [digitChar (n % 10)]
  | fuel + 1, n =>
    if n < 10 then [digitChar n]
    else natToWholeDigitsAux fuel (n / 10) ++ [digitChar (n % 10)]

def natToWholeDigits (n : Nat) : List Char :=
  natToWholeDigitsAux n n

def parseDigitsAcc (acc : Nat) : List Char → Option Nat
  | [] => some acc
  | c :: cs =>
    match charDigit? c with
    | none => none
    | some d => parseDigitsAcc (acc * 10 + d) cs

def parseDigits : List Char → Option Nat
  | [] => none
  | c :: cs =>
    match charDigit? c with
    | none => none
    | some d => parseDigitsAcc d cs

def splitDotAux (acc : List Char) : List Char → Option (List Char × Option (List Char))
  | [] => some (acc.reverse, none)
  | c :: cs =>
    if c == '.' then
      if cs.contains '.' then none
      else some (acc.reverse, some cs)
    else
      splitDotAux (c :: acc) cs

def formatPlain (minor : Nat) (scale : Nat) : String :=
  if scale == 0 then
    String.mk (natToWholeDigits minor)
  else
    let d := 10 ^ scale
    let whole := minor / d
    let frac := minor % d
    String.mk (natToWholeDigits whole ++ ['.'] ++ natToFixedDigits scale frac)

def parseMinor (raw : String) (scale : Nat) : Except String Nat :=
  if scale > 9 then
    .error "INVALID_SCALE"
  else
    let chars := raw.data.filter (fun c => c != ',')
    if chars.isEmpty then
      .error "INVALID_AMOUNT"
    else
      match splitDotAux [] chars with
      | none => .error "INVALID_AMOUNT"
      | some (wholeCs, fracOpt) =>
        match parseDigits wholeCs with
        | none => .error "INVALID_AMOUNT"
        | some whole =>
          match fracOpt with
          | none => .ok (whole * 10 ^ scale)
          | some fracCs =>
            if fracCs.length > scale then
              .error "INVALID_AMOUNT_PRECISION"
            else
              match parseDigits fracCs with
              | none => .error "INVALID_AMOUNT"
              | some frac =>
                .ok (whole * 10 ^ scale + frac * 10 ^ (scale - fracCs.length))

/-! ### Codec Lemmas & Round-Trip Theorem -/

private theorem charDigit_digitChar (d : Nat) (hd : d < 10) :
    charDigit? (digitChar d) = some d := by
  match d, hd with
  | 0, _ => decide
  | 1, _ => decide
  | 2, _ => decide
  | 3, _ => decide
  | 4, _ => decide
  | 5, _ => decide
  | 6, _ => decide
  | 7, _ => decide
  | 8, _ => decide
  | 9, _ => decide
  | n + 10, h => omega

private theorem digitChar_ne_dot (d : Nat) (hd : d < 10) : digitChar d ≠ '.' := by
  intro h
  have hc := charDigit_digitChar d hd
  rw [h] at hc
  simp [charDigit?] at hc

private theorem digitChar_ne_comma (d : Nat) (hd : d < 10) : digitChar d ≠ ',' := by
  intro h
  have hc := charDigit_digitChar d hd
  rw [h] at hc
  simp [charDigit?] at hc

private theorem parseDigits_eq_acc0 (cs : List Char) (hne : cs ≠ []) :
    parseDigits cs = parseDigitsAcc 0 cs := by
  cases cs with
  | nil => exact absurd rfl hne
  | cons c cs' =>
    simp [parseDigits, parseDigitsAcc]

private theorem parseDigitsAcc_append (acc : Nat) (xs ys : List Char) (v1 v2 : Nat)
    (h1 : parseDigitsAcc acc xs = some v1)
    (h2 : parseDigitsAcc v1 ys = some v2) :
    parseDigitsAcc acc (xs ++ ys) = some v2 := by
  induction xs generalizing acc with
  | nil =>
    simp [parseDigitsAcc] at h1
    subst h1
    exact h2
  | cons c cs ih =>
    simp only [List.cons_append, parseDigitsAcc] at h1 ⊢
    cases hc : charDigit? c with
    | none => simp [hc] at h1
    | some d =>
      simp only [hc] at h1
      exact ih (acc * 10 + d) h1

private theorem natToFixedDigits_length (w n : Nat) :
    (natToFixedDigits w n).length = w := by
  induction w generalizing n with
  | zero => rfl
  | succ w ih =>
    simp [natToFixedDigits, ih]

private theorem natToFixedDigits_no_dot_comma (w n : Nat) :
    ∀ c ∈ natToFixedDigits w n, c ≠ '.' ∧ c ≠ ',' := by
  induction w generalizing n with
  | zero =>
    intro c hc
    cases hc
  | succ w ih =>
    intro c hc
    simp only [natToFixedDigits, List.mem_append, List.mem_singleton] at hc
    rcases hc with hmem | rfl
    · exact ih (n / 10) c hmem
    · exact ⟨digitChar_ne_dot (n % 10) (Nat.mod_lt n (by omega)),
             digitChar_ne_comma (n % 10) (Nat.mod_lt n (by omega))⟩

private theorem natToFixedDigits_parse (w n acc : Nat) (hlt : n < 10 ^ w) :
    parseDigitsAcc acc (natToFixedDigits w n) = some (acc * 10 ^ w + n) := by
  induction w generalizing n acc with
  | zero =>
    have hn : n = 0 := by simp at hlt; omega
    subst hn
    simp [natToFixedDigits, parseDigitsAcc]
  | succ w ih =>
    have hdiv : n / 10 < 10 ^ w := by
      have hp : 10 ^ (w + 1) = 10 ^ w * 10 := Nat.pow_succ 10 w
      rw [hp] at hlt
      exact Nat.div_lt_of_lt_mul (by omega)
    have h1 := ih (n / 10) acc hdiv
    have h2 : parseDigitsAcc (acc * 10 ^ w + n / 10) [digitChar (n % 10)] =
        some ((acc * 10 ^ w + n / 10) * 10 + n % 10) := by
      simp [parseDigitsAcc, charDigit_digitChar (n % 10) (Nat.mod_lt n (by omega))]
    have happ := parseDigitsAcc_append acc (natToFixedDigits w (n / 10)) [digitChar (n % 10)]
      (acc * 10 ^ w + n / 10) ((acc * 10 ^ w + n / 10) * 10 + n % 10) h1 h2
    have harith : (acc * 10 ^ w + n / 10) * 10 + n % 10 = acc * 10 ^ (w + 1) + n := by
      have hp : 10 ^ (w + 1) = 10 ^ w * 10 := Nat.pow_succ 10 w
      have hdm : 10 * (n / 10) + n % 10 = n := Nat.div_add_mod n 10
      rw [hp, Nat.add_mul, Nat.mul_assoc]
      omega
    rw [harith] at happ
    exact happ

private theorem natToWholeDigitsAux_nonempty (fuel n : Nat) :
    natToWholeDigitsAux fuel n ≠ [] := by
  cases fuel with
  | zero => simp [natToWholeDigitsAux]
  | succ f =>
    unfold natToWholeDigitsAux
    split
    · simp
    · simp

private theorem natToWholeDigitsAux_no_dot_comma (fuel n : Nat) :
    ∀ c ∈ natToWholeDigitsAux fuel n, c ≠ '.' ∧ c ≠ ',' := by
  induction fuel generalizing n with
  | zero =>
    intro c hc
    simp only [natToWholeDigitsAux, List.mem_singleton] at hc
    subst hc
    exact ⟨digitChar_ne_dot (n % 10) (Nat.mod_lt n (by omega)),
           digitChar_ne_comma (n % 10) (Nat.mod_lt n (by omega))⟩
  | succ f ih =>
    intro c hc
    unfold natToWholeDigitsAux at hc
    split at hc
    · rename_i hlt
      simp only [List.mem_singleton] at hc
      subst hc
      exact ⟨digitChar_ne_dot n hlt, digitChar_ne_comma n hlt⟩
    · simp only [List.mem_append, List.mem_singleton] at hc
      rcases hc with hmem | rfl
      · exact ih (n / 10) c hmem
      · exact ⟨digitChar_ne_dot (n % 10) (Nat.mod_lt n (by omega)),
               digitChar_ne_comma (n % 10) (Nat.mod_lt n (by omega))⟩

private theorem natToWholeDigitsAux_parse (fuel n : Nat) (hle : n ≤ fuel) :
    parseDigitsAcc 0 (natToWholeDigitsAux fuel n) = some n := by
  induction fuel generalizing n with
  | zero =>
    have hn : n = 0 := by omega
    subst hn
    simp [natToWholeDigitsAux, parseDigitsAcc, charDigit_digitChar 0 (by omega)]
  | succ f ih =>
    unfold natToWholeDigitsAux
    split
    · rename_i hlt
      simp [parseDigitsAcc, charDigit_digitChar n hlt]
    · rename_i hge
      have hdiv : n / 10 ≤ f := by omega
      have h1 := ih (n / 10) hdiv
      have h2 : parseDigitsAcc (n / 10) [digitChar (n % 10)] =
          some ((n / 10) * 10 + n % 10) := by
        simp [parseDigitsAcc, charDigit_digitChar (n % 10) (Nat.mod_lt n (by omega))]
      have happ := parseDigitsAcc_append 0 (natToWholeDigitsAux f (n / 10)) [digitChar (n % 10)]
        (n / 10) ((n / 10) * 10 + n % 10) h1 h2
      have hdm : (n / 10) * 10 + n % 10 = n := by
        have := Nat.div_add_mod n 10
        omega
      rw [hdm] at happ
      exact happ

private theorem filter_ne_comma_id (xs : List Char) (h : ∀ c ∈ xs, c ≠ ',') :
    xs.filter (fun c => c != ',') = xs := by
  induction xs with
  | nil => rfl
  | cons c cs ih =>
    have hc : c ≠ ',' := h c (List.Mem.head cs)
    have hcs : ∀ x ∈ cs, x ≠ ',' := fun x hx => h x (List.Mem.tail c hx)
    have hne : (c != ',') = true := by
      simp [hc]
    simp [List.filter, hne, ih hcs]

private theorem splitDotAux_no_dot (acc xs : List Char) (h : ∀ c ∈ xs, c ≠ '.') :
    splitDotAux acc xs = some (acc.reverse ++ xs, none) := by
  induction xs generalizing acc with
  | nil => simp [splitDotAux]
  | cons c cs ih =>
    have hc : c ≠ '.' := h c (List.Mem.head cs)
    have hcs : ∀ x ∈ cs, x ≠ '.' := fun x hx => h x (List.Mem.tail c hx)
    have hbeq : (c == '.') = false := by simp [hc]
    simp only [splitDotAux, hbeq, Bool.false_eq_true, ↓reduceIte]
    rw [ih (c :: acc) hcs]
    simp [List.reverse_cons, List.append_assoc]

private theorem elem_dot_false (xs : List Char) (h : ∀ c ∈ xs, c ≠ '.') :
    List.elem '.' xs = false := by
  induction xs with
  | nil => rfl
  | cons c cs ih =>
    have hc : c ≠ '.' := h c (List.Mem.head cs)
    have hcs : ∀ x ∈ cs, x ≠ '.' := fun x hx => h x (List.Mem.tail c hx)
    have hne : ('.' == c) = false := by
      cases h1 : ('.' == c) with
      | false => rfl
      | true => exact absurd (beq_iff_eq.mp h1).symm hc
    simp only [List.elem, hne]
    exact ih hcs

private theorem contains_dot_false (xs : List Char) (h : ∀ c ∈ xs, c ≠ '.') :
    xs.contains '.' = false :=
  elem_dot_false xs h

private theorem splitDotAux_one_dot (acc ws fs : List Char)
    (hw : ∀ c ∈ ws, c ≠ '.') (hf : ∀ c ∈ fs, c ≠ '.') :
    splitDotAux acc (ws ++ '.' :: fs) = some (acc.reverse ++ ws, some fs) := by
  induction ws generalizing acc with
  | nil =>
    simp only [List.nil_append, List.append_nil, splitDotAux, beq_self_eq_true, ↓reduceIte,
      contains_dot_false fs hf, Bool.false_eq_true]
  | cons c cs ih =>
    have hc : c ≠ '.' := hw c (List.Mem.head cs)
    have hcs : ∀ x ∈ cs, x ≠ '.' := fun x hx => hw x (List.Mem.tail c hx)
    have hbeq : (c == '.') = false := by simp [hc]
    simp only [List.cons_append, splitDotAux, hbeq, Bool.false_eq_true, ↓reduceIte]
    rw [ih (c :: acc) hcs]
    simp [List.reverse_cons, List.append_assoc]

/-- **Exact Minor-Unit Codec Round-Trip**: For EVERY `minor : Nat` and EVERY valid `scale ≤ 9`,
    formatting in plain decimal and parsing back yields `.ok minor` with zero float error. -/
theorem parseMinor_formatPlain_roundtrip (minor : Nat) (scale : Nat) (hs : scale ≤ 9) :
    parseMinor (formatPlain minor scale) scale = .ok minor := by
  unfold parseMinor formatPlain
  have hnotgt : ¬(scale > 9) := by omega
  simp only [hnotgt, ↓reduceIte]
  cases scale with
  | zero =>
    simp only [beq_self_eq_true, ↓reduceIte]
    have hno := natToWholeDigitsAux_no_dot_comma minor minor
    have hflt : (natToWholeDigits minor).filter (fun c => c != ',') = natToWholeDigits minor :=
      filter_ne_comma_id (natToWholeDigits minor) (fun c hc => (hno c hc).2)
    have hne : natToWholeDigits minor ≠ [] := natToWholeDigitsAux_nonempty minor minor
    have hise : (natToWholeDigits minor).isEmpty = false := by
      cases h : natToWholeDigits minor with
      | nil => exact absurd h hne
      | cons _ _ => rfl
    have hsp := splitDotAux_no_dot [] (natToWholeDigits minor) (fun c hc => (hno c hc).1)
    have hpd : parseDigits (natToWholeDigits minor) = some minor := by
      rw [parseDigits_eq_acc0 _ hne]
      exact natToWholeDigitsAux_parse minor minor (Nat.le_refl minor)
    simp only [hflt, hise, Bool.false_eq_true, ↓reduceIte, hsp, List.reverse_nil, List.nil_append,
      hpd, Nat.pow_zero, Nat.mul_one]
  | succ s =>
    have hbeq0 : (s + 1 == 0) = false := by simp
    simp only [hbeq0, Bool.false_eq_true, ↓reduceIte]
    let d := 10 ^ (s + 1)
    let whole := minor / d
    let frac := minor % d
    have hdPos : 0 < d := Nat.pow_pos (by omega)
    have hfracLt : frac < d := Nat.mod_lt minor hdPos
    have hnoW := natToWholeDigitsAux_no_dot_comma whole whole
    have hnoF := natToFixedDigits_no_dot_comma (s + 1) frac
    have hnoCommaAll : ∀ c ∈ (natToWholeDigits whole ++ ['.'] ++ natToFixedDigits (s + 1) frac),
        c ≠ ',' := by
      intro c hc
      simp only [List.mem_append, List.mem_singleton] at hc
      rcases hc with (hw | rfl) | hf
      · exact (hnoW c hw).2
      · decide
      · exact (hnoF c hf).2
    have hflt : (natToWholeDigits whole ++ ['.'] ++ natToFixedDigits (s + 1) frac).filter
        (fun c => c != ',') = natToWholeDigits whole ++ ['.'] ++ natToFixedDigits (s + 1) frac :=
      filter_ne_comma_id _ hnoCommaAll
    have hneW : natToWholeDigits whole ≠ [] := natToWholeDigitsAux_nonempty whole whole
    have hise : (natToWholeDigits whole ++ ['.'] ++ natToFixedDigits (s + 1) frac).isEmpty = false := by
      cases h : natToWholeDigits whole with
      | nil => exact absurd h hneW
      | cons _ _ => simp
    have hsp : splitDotAux [] (natToWholeDigits whole ++ ['.'] ++ natToFixedDigits (s + 1) frac) =
        some (natToWholeDigits whole, some (natToFixedDigits (s + 1) frac)) := by
      have happ : natToWholeDigits whole ++ ['.'] ++ natToFixedDigits (s + 1) frac =
          natToWholeDigits whole ++ '.' :: natToFixedDigits (s + 1) frac := by
        simp [List.append_assoc]
      rw [happ]
      have := splitDotAux_one_dot [] (natToWholeDigits whole) (natToFixedDigits (s + 1) frac)
        (fun c hc => (hnoW c hc).1) (fun c hc => (hnoF c hc).1)
      simpa using this
    have hpdW : parseDigits (natToWholeDigits whole) = some whole := by
      rw [parseDigits_eq_acc0 _ hneW]
      exact natToWholeDigitsAux_parse whole whole (Nat.le_refl whole)
    have hlenF : (natToFixedDigits (s + 1) frac).length = s + 1 :=
      natToFixedDigits_length (s + 1) frac
    have hneF : natToFixedDigits (s + 1) frac ≠ [] := by
      intro hnil
      rw [hnil] at hlenF
      simp at hlenF
    have hpdF : parseDigits (natToFixedDigits (s + 1) frac) = some frac := by
      rw [parseDigits_eq_acc0 _ hneF]
      have := natToFixedDigits_parse (s + 1) frac 0 hfracLt
      simpa using this
    have hnotgtF : ¬((natToFixedDigits (s + 1) frac).length > s + 1) := by omega
    have hsub0 : s + 1 - (natToFixedDigits (s + 1) frac).length = 0 := by omega
    have hrecon : whole * d + frac * 10 ^ 0 = minor := by
      have hdm : d * whole + frac = minor := Nat.div_add_mod minor d
      rw [Nat.pow_zero, Nat.mul_one, Nat.mul_comm]
      exact hdm
    change
      (if ((natToWholeDigits whole ++ ['.'] ++ natToFixedDigits (s + 1) frac).filter
            (fun c => c != ',')).isEmpty then
        Except.error "INVALID_AMOUNT"
      else
        match splitDotAux [] ((natToWholeDigits whole ++ ['.'] ++ natToFixedDigits (s + 1) frac).filter
            (fun c => c != ',')) with
        | none => Except.error "INVALID_AMOUNT"
        | some (wholeCs, fracOpt) =>
          match parseDigits wholeCs with
          | none => Except.error "INVALID_AMOUNT"
          | some w =>
            match fracOpt with
            | none => Except.ok (w * d)
            | some fracCs =>
              if fracCs.length > s + 1 then Except.error "INVALID_AMOUNT_PRECISION"
              else
                match parseDigits fracCs with
                | none => Except.error "INVALID_AMOUNT"
                | some f => Except.ok (w * d + f * 10 ^ (s + 1 - fracCs.length))) = Except.ok minor
    simp only [hflt, hise, Bool.false_eq_true, ↓reduceIte, hsp, hpdW, hnotgtF, hpdF, hsub0]
    exact congrArg Except.ok hrecon

/-! ### Lot Expiry, Half-Open `[effective, expiry)`, and D1..D61 Sliding Window Conservation -/

inductive LotExpiry where
  | atSec (t : Int)
  | date (day : Int) (tzOffsetMin : Option Int)
  | perpetual
  | unknown
  deriving DecidableEq, Repr, BEq

structure CreditLot where
  lotId : Option String
  source : Option String
  scope : Option String
  totalMinor : Option Nat
  remainingMinor : Nat
  effectiveAt : Option Int
  expiry : LotExpiry
  deriving DecidableEq, Repr

/-- Half-open validity interval `[effective, expiry)` for absolute-timestamp lots. -/
def lotActiveAtSec (eff : Option Int) (exp : Int) (now : Int) : Bool :=
  (match eff with | some e => decide (e ≤ now) | none => true) && decide (now < exp)

/-- **Half-Open Interval Boundary Theorem**: A lot `[eff, exp)` with `eff < exp` is active at
    `eff` and `exp - 1`, and strictly inactive at the exact expiry instant `exp`. -/
theorem half_open_boundary (eff exp : Int) (h : eff < exp) :
    lotActiveAtSec (some eff) exp eff = true ∧
    lotActiveAtSec (some eff) exp (exp - 1) = true ∧
    lotActiveAtSec (some eff) exp exp = false := by
  unfold lotActiveAtSec
  refine ⟨by simp; omega, by simp; omega, by simp⟩

def lotActiveAt (l : CreditLot) (now : Int) (localToday : Int) : Bool :=
  if l.remainingMinor == 0 then
    false
  else
    match l.effectiveAt with
    | some eff =>
      if now < eff then false
      else
        match l.expiry with
        | .atSec exp => decide (now < exp)
        | .date d _  => decide (localToday ≤ d)
        | .perpetual => true
        | .unknown   => true
    | none =>
      match l.expiry with
      | .atSec exp => decide (now < exp)
      | .date d _  => decide (localToday ≤ d)
      | .perpetual => true
      | .unknown   => true

def activeLots (lots : List CreditLot) (now : Int) (localToday : Int) : List CreditLot :=
  lots.filter (fun l => lotActiveAt l now localToday)

def activeSum (lots : List CreditLot) (now : Int) (localToday : Int) : Nat :=
  (activeLots lots now localToday).foldl (fun acc l => acc + l.remainingMinor) 0

def activeCount (lots : List CreditLot) (now : Int) (localToday : Int) : Nat :=
  (activeLots lots now localToday).length

/-- Day `n` (`n ≥ 1`) start timestamp relative to epoch `t0`: `D1 = t0`, `D_n = t0 + (n-1)*86400`. -/
def dayStart (t0 : Int) (n : Nat) : Int :=
  t0 + ((n - 1 : Nat) : Int) * SEC_PER_DAY

/-- Lot `k` (0-indexed: `k = 0` is D1, `k = 30` is D31) with exact 30-day (`720h`) half-open validity. -/
def mkDailyLot (t0 : Int) (c : Nat) (k : Nat) (offsetSecs : Int := 0) : CreditLot :=
  { lotId := some s!"checkin-d{k + 1}"
    source := some "daily_checkin"
    scope := none
    totalMinor := some c
    remainingMinor := c
    effectiveAt := some (t0 + (k : Int) * SEC_PER_DAY + offsetSecs)
    expiry := .atSec (t0 + (k : Int) * SEC_PER_DAY + offsetSecs + LOT_VALIDITY_SECS) }

/-- First `count` daily check-in lots `k = 0 .. count - 1` claimed at UTC 00:00 each day. -/
def dailyLots (t0 : Int) (c : Nat) (count : Nat) : List CreditLot :=
  (List.range count).map (fun k => mkDailyLot t0 c k 0)

/-- Staggered 31-lot scenario: D1 claimed at 22:00 (`+79200s`), D2..D31 claimed at 08:00 (`+28800s`). -/
def staggeredOverlapLots (t0 : Int) (c : Nat) : List CreditLot :=
  mkDailyLot t0 c 0 (22 * 3600) ::
    ((List.range 30).map (fun i => mkDailyLot t0 c (i + 1) (8 * 3600)))

/-! ### Helper Lemmas for Sliding-Window Conservation -/

private theorem foldl_const_add (c : Nat) (xs : List CreditLot)
    (h : ∀ l ∈ xs, l.remainingMinor = c) (init : Nat) :
    xs.foldl (fun acc l => acc + l.remainingMinor) init = init + xs.length * c := by
  induction xs generalizing init with
  | nil => simp
  | cons l ls ih =>
    have hl : l.remainingMinor = c := h l (List.Mem.head ls)
    have hls : ∀ x ∈ ls, x.remainingMinor = c := fun x hx => h x (List.Mem.tail l hx)
    simp only [List.foldl_cons, hl, List.length_cons]
    rw [ih hls (init + c)]
    rw [Nat.succ_mul]
    omega

private theorem activeSum_uniform (c : Nat) (lots : List CreditLot) (now today : Int)
    (h : ∀ l ∈ lots, l.remainingMinor = c) :
    activeSum lots now today = activeCount lots now today * c := by
  unfold activeSum activeCount
  have hsub : ∀ l ∈ activeLots lots now today, l.remainingMinor = c := by
    intro l hl
    exact h l (List.mem_filter.mp hl).1
  have := foldl_const_add c (activeLots lots now today) hsub 0
  omega

private theorem dailyLot_active_iff (t0 : Int) (c k : Nat) (hc : c > 0) (now today : Int) :
    lotActiveAt (mkDailyLot t0 c k 0) now today =
      decide (t0 + (k : Int) * SEC_PER_DAY ≤ now ∧
              now < t0 + ((k + 30 : Nat) : Int) * SEC_PER_DAY) := by
  unfold lotActiveAt mkDailyLot SEC_PER_DAY LOT_VALIDITY_SECS
  have hcne : (c == 0) = false := by
    cases h : (c == 0) with
    | false => rfl
    | true => have := beq_iff_eq.mp h; omega
  simp only [hcne, Bool.false_eq_true, ↓reduceIte, Int.add_zero]
  by_cases h1 : now < t0 + (k : Int) * 86400
  · simp only [h1, ↓reduceIte]
    symm
    exact decide_eq_false (by omega)
  · simp only [h1, ↓reduceIte]
    by_cases h2 : now < t0 + (k : Int) * 86400 + 30 * 86400
    · rw [decide_eq_true h2]
      symm
      exact decide_eq_true (by omega)
    · rw [decide_eq_false h2]
      symm
      exact decide_eq_false (by omega)

private theorem count_range_interval (m lo hi : Nat) :
    ((List.range m).filter (fun k => decide (lo ≤ k ∧ k < hi))).length =
      min m hi - min m lo := by
  induction m with
  | zero => simp
  | succ m ih =>
    rw [List.range_succ, List.filter_append, List.length_append, ih]
    simp only [List.filter_cons, List.filter_nil]
    by_cases h : lo ≤ m ∧ m < hi
    · simp [h]; omega
    · simp [h]; omega

private theorem activeCount_dailyLots (t0 : Int) (c count : Nat) (hc : c > 0)
    (now today : Int) (lo hi : Nat)
    (hiff : ∀ k, k < count →
      ((t0 + (k : Int) * SEC_PER_DAY ≤ now ∧ now < t0 + ((k + 30 : Nat) : Int) * SEC_PER_DAY) ↔
       (lo ≤ k ∧ k < hi))) :
    activeCount (dailyLots t0 c count) now today = min count hi - min count lo := by
  unfold activeCount activeLots dailyLots
  rw [List.filter_map, List.length_map]
  simp only [Function.comp_def]
  have hfeq : (List.range count).filter (fun k => lotActiveAt (mkDailyLot t0 c k 0) now today) =
      (List.range count).filter (fun k => decide (lo ≤ k ∧ k < hi)) := by
    apply List.filter_congr
    intro k hk
    have hlt : k < count := List.mem_range.mp hk
    rw [dailyLot_active_iff t0 c k hc now today]
    by_cases hp : lo ≤ k ∧ k < hi
    · rw [decide_eq_true hp, decide_eq_true ((hiff k hlt).mpr hp)]
    · rw [decide_eq_false hp, decide_eq_false (fun hq => hp ((hiff k hlt).mp hq))]
  rw [hfeq]
  exact count_range_interval count lo hi

private theorem dailyLots_uniform (t0 : Int) (c count : Nat) :
    ∀ l ∈ dailyLots t0 c count, l.remainingMinor = c := by
  intro l hl
  unfold dailyLots at hl
  rcases List.mem_map.mp hl with ⟨k, _, rfl⟩
  rfl

/-! ### Flagship D1..D61 Conservation Theorems -/

/-- **D1..D30 Ramp Conservation**: Checking in daily for `n ∈ [1..30]` days yields
    exact active balance `n * c` at `D_n` (for any epoch `t0` and daily grant `c`). -/
theorem checkin_d1_to_d30_ramp (t0 : Int) (c n : Nat) (today : Int)
    (hn : 1 ≤ n ∧ n ≤ 30) :
    activeSum (dailyLots t0 c n) (dayStart t0 n) today = n * c := by
  cases Nat.eq_zero_or_pos c with
  | inl hc0 =>
    subst hc0
    rw [activeSum_uniform 0 _ _ _ (dailyLots_uniform t0 0 n)]
    simp
  | inr hc =>
    rw [activeSum_uniform c _ _ _ (dailyLots_uniform t0 c n)]
    have hcnt := activeCount_dailyLots t0 c n hc (dayStart t0 n) today 0 n (by
      intro k hk
      unfold dayStart SEC_PER_DAY
      omega)
    rw [hcnt]
    have : min n n - min n 0 = n := by omega
    rw [this]

/-- **D31 - 1s Half-Open Boundary Conservation**: One second before `D31`, lots `0..29`
    are still active and lot `30` is not yet effective, yielding exact balance `30 * c`. -/
theorem checkin_d31_minus_1s_half_open (t0 : Int) (c : Nat) (today : Int) :
    activeSum (dailyLots t0 c 31) (dayStart t0 31 - 1) today = 30 * c := by
  cases Nat.eq_zero_or_pos c with
  | inl hc0 =>
    subst hc0
    rw [activeSum_uniform 0 _ _ _ (dailyLots_uniform t0 0 31)]
    simp
  | inr hc =>
    rw [activeSum_uniform c _ _ _ (dailyLots_uniform t0 c 31)]
    have hcnt := activeCount_dailyLots t0 c 31 hc (dayStart t0 31 - 1) today 0 30 (by
      intro k hk
      unfold dayStart SEC_PER_DAY
      omega)
    rw [hcnt]
    have hm : min 31 30 - min 31 0 = 30 := by decide
    rw [hm]

/-- **D31 Steady State Conservation**: At exact `D31`, lot `0` expires (`[D1, D31)`) while
    lot `30` activates (`[D31, D61)`), conserving exact balance `30 * c`. -/
theorem checkin_d31_steady (t0 : Int) (c : Nat) (today : Int) :
    activeSum (dailyLots t0 c 31) (dayStart t0 31) today = 30 * c := by
  cases Nat.eq_zero_or_pos c with
  | inl hc0 =>
    subst hc0
    rw [activeSum_uniform 0 _ _ _ (dailyLots_uniform t0 0 31)]
    simp
  | inr hc =>
    rw [activeSum_uniform c _ _ _ (dailyLots_uniform t0 c 31)]
    have hcnt := activeCount_dailyLots t0 c 31 hc (dayStart t0 31) today 1 31 (by
      intro k hk
      unfold dayStart SEC_PER_DAY
      omega)
    rw [hcnt]
    have hm : min 31 31 - min 31 1 = 30 := by decide
    rw [hm]

/-- **31-Lot Staggered Overlap Conservation**: Lot 0 claimed on `D1 22:00` and lots 1..30
    claimed at `08:00` on `D2..D31`, evaluated at `D31 10:00`, yield **31 active lots**
    and exact sum `31 * c`. -/
theorem checkin_31_lot_staggered_overlap (t0 : Int) (c : Nat) (hc : c > 0) (today : Int) :
    let now := dayStart t0 31 + 10 * 3600
    activeCount (staggeredOverlapLots t0 c) now today = 31 ∧
    activeSum (staggeredOverlapLots t0 c) now today = 31 * c := by
  intro now
  have hunif : ∀ l ∈ staggeredOverlapLots t0 c, l.remainingMinor = c := by
    intro l hl
    unfold staggeredOverlapLots at hl
    cases hl with
    | head => rfl
    | tail _ hmem =>
      rcases List.mem_map.mp hmem with ⟨i, _, rfl⟩
      rfl
  have hcne : (c == 0) = false := by
    cases h : (c == 0) with
    | false => rfl
    | true => have := beq_iff_eq.mp h; omega
  have hlot0 : lotActiveAt (mkDailyLot t0 c 0 (22 * 3600)) now today = true := by
    unfold lotActiveAt mkDailyLot now dayStart SEC_PER_DAY LOT_VALIDITY_SECS
    simp only [hcne, Bool.false_eq_true, ↓reduceIte]
    split
    · omega
    · exact decide_eq_true (by omega)
  have hrest : ∀ i ∈ List.range 30,
      lotActiveAt (mkDailyLot t0 c (i + 1) (8 * 3600)) now today = true := by
    intro i hi
    have hlt : i < 30 := List.mem_range.mp hi
    unfold lotActiveAt mkDailyLot now dayStart SEC_PER_DAY LOT_VALIDITY_SECS
    simp only [hcne, Bool.false_eq_true, ↓reduceIte]
    split
    · omega
    · exact decide_eq_true (by omega)
  have hcnt : activeCount (staggeredOverlapLots t0 c) now today = 31 := by
    unfold activeCount activeLots staggeredOverlapLots
    simp only [List.filter_cons, hlot0, ↓reduceIte, List.length_cons]
    rw [List.filter_map, List.length_map]
    simp only [Function.comp_def]
    have hfeq : (List.range 30).filter
        (fun i => lotActiveAt (mkDailyLot t0 c (i + 1) (8 * 3600)) now today) =
        List.range 30 := by
      rw [List.filter_eq_self]
      exact hrest
    rw [hfeq, List.length_range]
  refine ⟨hcnt, ?_⟩
  rw [activeSum_uniform c _ _ _ hunif, hcnt]

/-- **D31..D61 Post-Stop Decay Conservation**: Stopping check-ins after `D31` causes balance
    to decay linearly: at `D_{31 + j}` (`0 ≤ j ≤ 30`), active sum is `(30 - j) * c`. -/
theorem checkin_d31_to_d61_decay (t0 : Int) (c j : Nat) (today : Int) (hj : j ≤ 30) :
    activeSum (dailyLots t0 c 31) (dayStart t0 (31 + j)) today = (30 - j) * c := by
  cases Nat.eq_zero_or_pos c with
  | inl hc0 =>
    subst hc0
    rw [activeSum_uniform 0 _ _ _ (dailyLots_uniform t0 0 31)]
    simp
  | inr hc =>
    rw [activeSum_uniform c _ _ _ (dailyLots_uniform t0 c 31)]
    have hcnt := activeCount_dailyLots t0 c 31 hc (dayStart t0 (31 + j)) today (j + 1) 31 (by
      intro k hk
      unfold dayStart SEC_PER_DAY
      omega)
    rw [hcnt]
    have : min 31 31 - min 31 (j + 1) = 30 - j := by omega
    rw [this]

/-- **D61 Zero Corollary**: At `D61`, all 31 check-in lots have expired and active sum is `0`. -/
theorem checkin_d61_zero (t0 : Int) (c : Nat) (today : Int) :
    activeSum (dailyLots t0 c 31) (dayStart t0 61) today = 0 := by
  have h := checkin_d31_to_d61_decay t0 c 30 today (Nat.le_refl 30)
  simpa using h

/-! ### Pool Evaluation, Zero-Fabrication & Past-Expiry Staleness -/

inductive PoolOrigin where
  | builtinWeb
  | builtinManual
  | customManual
  | customHarness
  deriving DecidableEq, Repr, BEq

inductive PoolFreshness where
  | fresh
  | staleAge
  | staleOffline
  | stalePastExpiry
  | manual
  deriving DecidableEq, Repr, BEq

structure CreditPoolSnap where
  poolId : String
  provider : String
  origin : PoolOrigin
  unit : UnitKind
  scale : Nat
  automatic : Bool
  totalMinor : Option Nat
  remainingMinor : Option Nat
  lots : List CreditLot
  recordedAt : Int
  deriving DecidableEq, Repr

structure EvaluatedPool where
  poolId : String
  origin : PoolOrigin
  remainingMinor : Option Nat
  totalMinor : Option Nat
  pctBps : Option Nat
  activeLotCount : Nat
  expiredLotCount : Nat
  lotSumMismatch : Bool
  freshness : PoolFreshness
  stale : Bool
  available : Bool
  deriving DecidableEq, Repr

def safePctBps (rem tot : Option Nat) : Option Nat :=
  match rem, tot with
  | some r, some t =>
    if t == 0 then none else some (min 10000 (r * 10000 / t))
  | _, _ => none

def lotExpiredAt (l : CreditLot) (now localToday : Int) : Bool :=
  if l.remainingMinor == 0 then
    false
  else
    match l.effectiveAt with
    | some eff =>
      if now < eff then false
      else
        match l.expiry with
        | .atSec exp => decide (now ≥ exp)
        | .date d _  => decide (d < localToday)
        | .perpetual => false
        | .unknown   => false
    | none =>
      match l.expiry with
      | .atSec exp => decide (now ≥ exp)
      | .date d _  => decide (d < localToday)
      | .perpetual => false
      | .unknown   => false

def lotCrossedExpiry (l : CreditLot) (recordedAt now localToday : Int) : Bool :=
  if l.remainingMinor == 0 then
    false
  else
    match l.effectiveAt with
    | some eff =>
      if now < eff then false
      else
        match l.expiry with
        | .atSec exp => decide (recordedAt < exp ∧ exp ≤ now)
        | .date d _  => decide (d < localToday)
        | .perpetual => false
        | .unknown   => false
    | none =>
      match l.expiry with
      | .atSec exp => decide (recordedAt < exp ∧ exp ≤ now)
      | .date d _  => decide (d < localToday)
      | .perpetual => false
      | .unknown   => false

def evalPool (snap : CreditPoolSnap) (syncOffline : Bool) (now localToday : Int) : EvaluatedPool :=
  let actCnt := activeCount snap.lots now localToday
  let expCnt := (snap.lots.filter (fun l => lotExpiredAt l now localToday)).length
  let actSum := activeSum snap.lots now localToday
  let crossed := snap.lots.any (fun l => lotCrossedExpiry l snap.recordedAt now localToday)
  let (remMinor, mismatch) :=
    match snap.remainingMinor with
    | some official =>
      let mm := !snap.lots.isEmpty && !crossed && (actSum != official)
      (some official, mm)
    | none =>
      if !snap.lots.isEmpty then (some actSum, false) else (none, false)
  let allLotsExpired := (actCnt == 0) && (expCnt > 0)
  let officialPos := match snap.remainingMinor with | some r => decide (r > 0) | none => false
  let pastExpiry := crossed || (allLotsExpired && officialPos)
  let freshness :=
    if pastExpiry then
      PoolFreshness.stalePastExpiry
    else if !snap.automatic then
      PoolFreshness.manual
    else if syncOffline then
      PoolFreshness.staleOffline
    else if decide (now - snap.recordedAt ≥ CREDIT_STALE_AGE_SECS) ||
            decide (snap.recordedAt - now > MAX_CLOCK_SKEW_SECS) then
      PoolFreshness.staleAge
    else
      PoolFreshness.fresh
  let stale :=
    freshness == .staleAge || freshness == .staleOffline || freshness == .stalePastExpiry
  let remPos := match remMinor with | some r => decide (r > 0) | none => false
  let available := remPos && (freshness != .stalePastExpiry) && !allLotsExpired
  { poolId := snap.poolId
    origin := snap.origin
    remainingMinor := remMinor
    totalMinor := snap.totalMinor
    pctBps := safePctBps remMinor snap.totalMinor
    activeLotCount := actCnt
    expiredLotCount := expCnt
    lotSumMismatch := mismatch
    freshness := freshness
    stale := stale
    available := available }

/-- **Zero-Fabrication (Percentage)**: When `totalMinor = none`, `pctBps` is strictly `none`. -/
theorem no_total_no_pct (snap : CreditPoolSnap) (syncOffline : Bool) (now localToday : Int)
    (hNone : snap.totalMinor = none) :
    (evalPool snap syncOffline now localToday).pctBps = none := by
  unfold evalPool safePctBps
  simp [hNone]

/-- **Zero-Fabrication (Official Remaining Preservation)**: When an official `remainingMinor = some r`
    is present, `evalPool` preserves `some r` without overwriting it with `activeSum`, and
    flags `lotSumMismatch = true` if lots are present, non-expired, and disagree with `r`. -/
theorem official_remaining_preserved_and_mismatch_flagged
    (snap : CreditPoolSnap) (syncOffline : Bool) (now localToday : Int) (r : Nat)
    (hOff : snap.remainingMinor = some r) :
    (evalPool snap syncOffline now localToday).remainingMinor = some r ∧
    (snap.lots ≠ [] →
     snap.lots.any (fun l => lotCrossedExpiry l snap.recordedAt now localToday) = false →
     activeSum snap.lots now localToday ≠ r →
     (evalPool snap syncOffline now localToday).lotSumMismatch = true) := by
  unfold evalPool
  simp only [hOff]
  constructor
  · trivial
  · intro hne hnc hneq
    have hise : snap.lots.isEmpty = false := by
      cases h : snap.lots with
      | nil => exact absurd h hne
      | cons _ _ => rfl
    have hbn : (activeSum snap.lots now localToday != r) = true := by
      simp [hneq]
    simp [hise, hnc, hbn]

/-- **Past-Expiry Stale & Unavailable**: If any positive lot crossed its expiry since `recordedAt`,
    OR all lots are expired (`active = 0 ∧ expired > 0`) while official remaining is positive,
    the pool is unconditionally `stalePastExpiry`, `stale = true`, and `available = false`. -/
theorem past_expiry_forces_stale_and_unavailable
    (snap : CreditPoolSnap) (syncOffline : Bool) (now localToday : Int)
    (hPast :
      snap.lots.any (fun l => lotCrossedExpiry l snap.recordedAt now localToday) = true ∨
      (activeCount snap.lots now localToday = 0 ∧
       (snap.lots.filter (fun l => lotExpiredAt l now localToday)).length > 0 ∧
       ∃ r, snap.remainingMinor = some r ∧ r > 0)) :
    let ev := evalPool snap syncOffline now localToday
    ev.freshness = .stalePastExpiry ∧ ev.stale = true ∧ ev.available = false := by
  have hp :
      (snap.lots.any (fun l => lotCrossedExpiry l snap.recordedAt now localToday) ||
        ((activeCount snap.lots now localToday == 0) &&
          decide ((snap.lots.filter (fun l => lotExpiredAt l now localToday)).length > 0) &&
          match snap.remainingMinor with | some r => decide (r > 0) | none => false)) = true := by
    rcases hPast with hcross | ⟨hact, hexp, r, hrem, hrpos⟩
    · simp [hcross]
    · simp [hact, hexp, hrem, hrpos]
  unfold evalPool
  dsimp only
  simp only [hp, ↓reduceIte]
  refine ⟨trivial, by decide, ?_⟩
  have hne : (PoolFreshness.stalePastExpiry != PoolFreshness.stalePastExpiry) = false := by decide
  simp [hne]

/-! ### Cross-Unit Draft Isolation -/

structure PoolUnitSpec where
  unit : UnitKind
  scale : Nat
  deriving DecidableEq, Repr

structure PoolDraft where
  unitSpec : PoolUnitSpec
  amountInput : String
  lots : List CreditLot
  deriving DecidableEq, Repr

def initDraft (spec : PoolUnitSpec) : PoolDraft :=
  { unitSpec := spec, amountInput := "", lots := [] }

def switchPoolRegion (draft : PoolDraft) (nextSpec : PoolUnitSpec) : PoolDraft :=
  if draft.unitSpec = nextSpec then draft else initDraft nextSpec

/-- **Cross-Unit Draft Isolation**: Switching between pools with differing `(unit, scale)`
    (e.g., `trae-cn-credits (credit, 0)` ↔ `trae-ai-credits (usd, 2)`) strictly resets the
    draft, preventing cross-unit contamination. -/
theorem cross_unit_switch_isolates_draft (draft : PoolDraft) (nextSpec : PoolUnitSpec)
    (hDiff : draft.unitSpec ≠ nextSpec) :
    switchPoolRegion draft nextSpec = initDraft nextSpec ∧
    (switchPoolRegion draft nextSpec).unitSpec = nextSpec ∧
    (switchPoolRegion draft nextSpec).amountInput = "" ∧
    (switchPoolRegion draft nextSpec).lots = [] := by
  simp [switchPoolRegion, initDraft, hDiff]

/-! ### Q2 Custom User-Registered & Harness-Polled Credit Pool Domain Safety -/

def isSlugChar (c : Char) : Bool :=
  (97 ≤ c.toNat && c.toNat ≤ 122) ||  -- 'a'..'z'
  (48 ≤ c.toNat && c.toNat ≤ 57)  ||  -- '0'..'9'
  (c == '-') || (c == '_')

def validPoolSlug (s : String) : Bool :=
  !s.data.isEmpty && s.data.all isSlugChar

def containsPathHazard (s : String) : Bool :=
  s.data.any (fun c => c == '/' || c == '\\' || c == ':' || c == '.')

structure PoolRegistration where
  poolId : String
  provider : String
  origin : PoolOrigin
  unit : UnitKind
  scale : Nat
  harnessCmd : Option String
  browserDir : Option String
  deriving DecidableEq, Repr

def PoolRegistration.supportsWebSync (r : PoolRegistration) : Bool :=
  r.origin == .builtinWeb

def validPoolRegistration (r : PoolRegistration) : Bool :=
  validPoolSlug r.poolId &&
  validPoolSlug r.provider &&
  decide (r.scale ≤ 9) &&
  match r.origin with
  | .builtinWeb    => r.harnessCmd.isNone && r.browserDir.isSome
  | .builtinManual => r.harnessCmd.isNone && r.browserDir.isNone
  | .customManual  => r.harnessCmd.isNone && r.browserDir.isNone
  | .customHarness => r.harnessCmd.isSome && r.browserDir.isNone

private theorem slugChar_not_hazard (c : Char) (h : isSlugChar c = true) :
    (c == '/' || c == '\\' || c == ':' || c == '.') = false := by
  have h1 : c ≠ '/'  := fun he => by subst he; revert h; decide
  have h2 : c ≠ '\\' := fun he => by subst he; revert h; decide
  have h3 : c ≠ ':'  := fun he => by subst he; revert h; decide
  have h4 : c ≠ '.'  := fun he => by subst he; revert h; decide
  simp [h1, h2, h3, h4]

theorem validPoolSlug_no_path_hazard (s : String) (h : validPoolSlug s = true) :
    containsPathHazard s = false := by
  unfold validPoolSlug at h
  simp only [Bool.and_eq_true] at h
  have hall := List.all_eq_true.mp h.2
  unfold containsPathHazard
  cases hany : s.data.any (fun c => c == '/' || c == '\\' || c == ':' || c == '.') with
  | false => rfl
  | true =>
    rcases List.any_eq_true.mp hany with ⟨c, hc, hhaz⟩
    have hnf := slugChar_not_hazard c (hall c hc)
    rw [hnf] at hhaz
    cases hhaz

/-- **Custom Pool & Harness Domain Safety**: Any validated custom manual or custom harness
    credit pool registration has safe path-traversal-free identifiers, bounded scale `≤ 9`,
    never enables builtin web-sync or allocates browser directories, and respects explicit
    harness configuration (`customHarness => harnessCmd.isSome`, `customManual => harnessCmd = none`). -/
theorem custom_pool_domain_safety (r : PoolRegistration)
    (hValid : validPoolRegistration r = true)
    (hCustom : r.origin = .customManual ∨ r.origin = .customHarness) :
    containsPathHazard r.poolId = false ∧
    containsPathHazard r.provider = false ∧
    r.scale ≤ 9 ∧
    r.supportsWebSync = false ∧
    r.browserDir = none ∧
    (r.origin = .customHarness → r.harnessCmd.isSome = true) ∧
    (r.origin = .customManual → r.harnessCmd = none) := by
  unfold validPoolRegistration at hValid
  simp only [Bool.and_eq_true, decide_eq_true_eq] at hValid
  rcases hValid with ⟨⟨⟨hid, hprov⟩, hsc⟩, horg⟩
  have h1 := validPoolSlug_no_path_hazard r.poolId hid
  have h2 := validPoolSlug_no_path_hazard r.provider hprov
  rcases hCustom with hcm | hch
  · rw [hcm] at horg
    simp only [Bool.and_eq_true, Option.isNone_iff_eq_none] at horg
    refine ⟨h1, h2, hsc, ?_, horg.2, ?_, ?_⟩
    · simp only [PoolRegistration.supportsWebSync, hcm]; decide
    · intro hc; rw [hcm] at hc; cases hc
    · intro _; exact horg.1
  · rw [hch] at horg
    simp only [Bool.and_eq_true, Option.isNone_iff_eq_none] at horg
    refine ⟨h1, h2, hsc, ?_, horg.2, ?_, ?_⟩
    · simp only [PoolRegistration.supportsWebSync, hch]; decide
    · intro _; exact horg.1
    · intro hc; rw [hch] at hc; cases hc

/-- **Custom & Harness Conservation Parity**: Custom manual and harness-polled pools pass
    through the identical `evalPool` law, guaranteeing zero-fabrication (`total = none => pct = none`)
    and past-expiry unavailability identically to builtin pools. -/
theorem custom_and_harness_pools_preserve_zero_fabrication
    (snap : CreditPoolSnap) (syncOffline : Bool) (now localToday : Int)
    (_hOrigin : snap.origin = .customManual ∨ snap.origin = .customHarness)
    (hNoTotal : snap.totalMinor = none) :
    (evalPool snap syncOffline now localToday).pctBps = none :=
  no_total_no_pct snap syncOffline now localToday hNoTotal

end QuotaMochi.CreditPools
