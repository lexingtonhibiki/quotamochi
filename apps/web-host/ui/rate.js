/* QuotaMochi · 速率与分档（总稿 §7.1）
 * 纯函数 + 一个可持有状态的 Tracker。与原生端 rate.rs 用同一组夹具。
 * 能量守恒：没有新样本就没有冲击；缓存样本与重置跳变都不算消耗。
 */
(function (root, factory) {
  'use strict';
  var api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  if (root) {
    var QM = (root.QM = root.QM || {});
    QM.rate = api;
  }
})(typeof window !== 'undefined' ? window : null, function () {
  'use strict';

  var F = {
    windowWeight: { '5h': 1.0, '1w': 0.4, '1m': 0.25, other: 0.7 },
    tiers: [
      { id: 'rest', at: 0.0 },
      { id: 'light', at: 0.05 },
      { id: 'fast', at: 0.33 },
      { id: 'extreme', at: 1.0 }
    ],
    downSamples: 2,
    downFactor: 0.8,
    impactFloor: 0.2,
    resetRise: 5,
    alpha: 0.5
  };

  var TIER_IDS = ['rest', 'light', 'fast', 'extreme'];

  function weightOf(key) {
    return Object.prototype.hasOwnProperty.call(F.windowWeight, key) ? F.windowWeight[key] : F.windowWeight.other;
  }

  /** 灵敏度 s 作用为阈值 ÷ s。 */
  function thresholds(sensitivity) {
    var s = sensitivity > 0 ? sensitivity : 1;
    return F.tiers.map(function (tier) { return tier.at / s; });
  }

  /** 立即分档（不含迟滞），用于单次判定与测试。 */
  function tierOf(weighted, sensitivity) {
    var th = thresholds(sensitivity);
    var id = 'rest';
    for (var i = 0; i < th.length; i++) if (weighted >= th[i]) id = F.tiers[i].id;
    return id;
  }

  function tierIndex(id) { return TIER_IDS.indexOf(id); }

  /** 升档立即生效；降档需要连续 2 个样本都低于阈值的 80%。 */
  function nextTier(current, weighted, sensitivity, below) {
    var th = thresholds(sensitivity);
    var want = tierOf(weighted, sensitivity);
    var curIdx = tierIndex(current);
    var wantIdx = tierIndex(want);
    if (wantIdx >= curIdx) return { tier: want, below: 0 };
    var count = below + 1;
    var gate = th[curIdx] * F.downFactor;
    if (weighted < gate && count >= F.downSamples) return { tier: want, below: 0 };
    return { tier: current, below: weighted < gate ? count : 0 };
  }

  function Tracker() {
    this.keys = Object.create(null);
  }

  Tracker.prototype.reset = function () { this.keys = Object.create(null); };

  Tracker.prototype.get = function (key) {
    return this.keys[key] || null;
  };

  /**
   * 喂入一个样本。
   * sample = { pct, atMs, resetAtMs, cached, windowKey, sensitivity, precision }
   * 返回 { valid, reset, recovery, delta, rate, weighted, tier, impact, atMs, intervals }
   *
   * key 用来对「账号 + 窗口」稳定去重；权重必须取窗口键（5h / 1w / 1m），
   * 不能拿含账号的 key 当窗口类型。
   */
  Tracker.prototype.sample = function (key, sample) {
    var entry = this.keys[key];
    if (!entry) {
      this.keys[key] = {
        pct: sample.pct, atMs: sample.atMs, resetAtMs: sample.resetAtMs == null ? null : sample.resetAtMs,
        ema: null, tier: 'rest', below: 0, intervals: [], lastDelta: 0
      };
      return { valid: false, first: true, reset: false, recovery: false, delta: 0, rate: null, weighted: null, tier: 'rest', impact: false };
    }
    var windowKey = sample.windowKey || key;

    /* 不写样本时只读回当前估计：缓存、缺数、重放都走这里。 */
    function held(extra) {
      var out = {
        valid: false, reset: false, recovery: false, delta: 0,
        rate: entry.ema, weighted: weightedOf(entry.ema, windowKey), tier: entry.tier, impact: false
      };
      if (extra) for (var name in extra) out[name] = extra[name];
      return out;
    }

    /* 缓存样本不是新样本：不更新速率，也不触发冲击。 */
    if (sample.cached) return held({ cached: true });
    if (sample.pct == null || !isFinite(sample.pct)) return held();

    var prevPct = entry.pct;
    var prevAt = entry.atMs == null ? null : entry.atMs;
    var prevReset = entry.resetAtMs;
    var resetAt = sample.resetAtMs == null ? null : sample.resetAtMs;
    var atMs = sample.atMs == null ? null : sample.atMs;

    /* 时间先验：重复或乱序的观测不是新样本。它不写有效样本，也不覆盖上一个好样本，
     * 所以后面真正的新样本仍然对着上一个有效值算消耗。 */
    if (prevAt != null && atMs != null && atMs <= prevAt) return held({ replay: true });
    /* 时间未知时无法排序：没有新信息就不动已有样本。 */
    if (atMs == null) return held({ unknownTime: true });

    if (prevAt == null) {
      /* 第一次拿到时间戳：只建立基线，不凭空造一次消耗。 */
      entry.pct = sample.pct;
      entry.atMs = atMs;
      entry.resetAtMs = resetAt;
      return held({ baseline: true });
    }

    var rise = sample.pct - prevPct;
    var resetFlip = prevReset !== resetAt && prevReset != null && resetAt != null;
    var isReset = rise > F.resetRise || (resetFlip && rise >= 0);

    entry.pct = sample.pct;
    entry.atMs = atMs;
    entry.resetAtMs = resetAt;

    if (isReset) {
      /* 重置跳变：清空 EMA，触发恢复效果，不算消耗。 */
      entry.ema = null;
      entry.tier = 'rest';
      entry.below = 0;
      entry.intervals = [];
      entry.lastDelta = 0;
      return { valid: true, reset: true, recovery: true, delta: 0, rate: null, weighted: null, tier: 'rest', impact: false, from: prevPct, to: sample.pct };
    }

    var dtMin = (atMs - prevAt) / 60000;
    var delta = prevPct - sample.pct; /* 正数 = 消耗 */
    var instant = delta / dtMin;      /* 正数 = %/min 消耗速率 */
    entry.ema = entry.ema == null ? instant : F.alpha * instant + (1 - F.alpha) * entry.ema;
    entry.intervals.push(dtMin * 60000);
    if (entry.intervals.length > 3) entry.intervals.shift();
    entry.lastDelta = delta;

    var weighted = weightedOf(entry.ema, windowKey);
    var stepped = nextTier(entry.tier, weighted, sample.sensitivity || 1, entry.below);
    entry.tier = stepped.tier;
    entry.below = stepped.below;

    var floor = Math.max(F.impactFloor, sample.precision || 0);
    var impact = delta >= floor;
    return {
      valid: true, reset: false, recovery: rise > 0.01, delta: delta,
      rate: entry.ema, weighted: weighted, tier: entry.tier, impact: impact,
      from: prevPct, to: sample.pct, atMs: atMs
    };
  };

  function weightedOf(rate, key) {
    if (rate == null || !isFinite(rate)) return null;
    return rate * weightOf(key);
  }

  /** 有效周期 = 最近 3 次实际间隔的中位数，夹到 [设定值, 2 × 设定值]。 */
  function effectivePeriod(intervals, settingMs) {
    var base = settingMs > 0 ? settingMs : 60000;
    if (!intervals || !intervals.length) return base;
    var sorted = intervals.slice().sort(function (a, b) { return a - b; });
    var median = sorted[Math.floor(sorted.length / 2)];
    return Math.min(Math.max(median, base), base * 2);
  }

  /** 余效存在条件：档位 ≥ 疾耗、最后样本新鲜、且未超过有效周期 × 1.25。 */
  function afterglowAlive(entry, nowMs, settingMs) {
    if (!entry) return false;
    if (tierIndex(entry.tier) < tierIndex('fast')) return false;
    var period = effectivePeriod(entry.intervals, settingMs);
    return nowMs < entry.atMs + period * 1.25;
  }

  return {
    F: F, TIER_IDS: TIER_IDS,
    weightOf: weightOf, thresholds: thresholds, tierOf: tierOf, tierIndex: tierIndex,
    nextTier: nextTier, Tracker: Tracker, effectivePeriod: effectivePeriod,
    afterglowAlive: afterglowAlive
  };
});
