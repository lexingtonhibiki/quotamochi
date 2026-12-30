/* QuotaMochi · 应用状态：宿主 State → 视图模型、速率与档位、反馈（吐司 / 回执 / 撤销）
 * 页面只读 QM.S 与 QM.view；写操作一律走 QM.api。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var F = QM.format, R = QM.rate, U = QM.util;

  /* 材质形状：宿主有 5 个 StudioPreset，另有暖陶自定义浅色预设（经 setTheme 保存，与宿主 100% 兼容）。 */
  var MATERIAL_OF = {
    paper: 'porcelain', terracotta: 'porcelain', graphite: 'telemetry', dusk: 'mochi', jade: 'porcelain', contrast: 'swiss'
  };
  var PRESET_LIGHT = { paper: true, terracotta: true, graphite: false, dusk: false, jade: false, contrast: false };
  var TERRACOTTA_THEME = { accent: '#C25E3A', background: '#F7F1EB', surface: '#FFFBF7' };

  var ACCOUNT_SORT_KEY = 'quotamochi.accounts.sort.v1';
  var ACCOUNT_SORTS = ['order', 'provider', 'remaining', 'status', 'name'];
  var SPLIT_PCT_KEY = 'quotamochi.overview.splitPct.v1';

  function loadSplitPct() {
    try {
      var raw = typeof localStorage !== 'undefined' ? localStorage.getItem(SPLIT_PCT_KEY) : null;
      var n = Number(raw);
      return isFinite(n) && n >= 32 && n <= 68 ? Math.round(n) : 54;
    } catch (_) {
      return 54;
    }
  }

  function saveSplitPct(pct) {
    var clamped = Math.round(U.clamp(Number(pct) || 54, 32, 68));
    S.splitPct = clamped;
    try {
      if (typeof localStorage !== 'undefined') localStorage.setItem(SPLIT_PCT_KEY, String(clamped));
    } catch (_) { /* ignore storage restrictions */ }
    return clamped;
  }

  function loadAccountSort() {
    try {
      var saved = typeof localStorage !== 'undefined' ? localStorage.getItem(ACCOUNT_SORT_KEY) : null;
      return ACCOUNT_SORTS.indexOf(saved) >= 0 ? saved : 'order';
    } catch (_) {
      return 'order';
    }
  }

  function saveAccountSort(mode) {
    var next = ACCOUNT_SORTS.indexOf(mode) >= 0 ? mode : 'order';
    S.accountSort = next;
    try {
      if (typeof localStorage !== 'undefined') localStorage.setItem(ACCOUNT_SORT_KEY, next);
    } catch (_) { /* ignore storage restrictions */ }
    return next;
  }

  var DEFAULTS = {
    interval: 60, overviewMonthly: false, widgetMonthly: false,
    showReset: true, showBalances: true, opacity: 100, scale: 100, ball: false,
    hatch: true, burn: true, footer: true, backgroundOpacity: null, backgroundRevision: 0,
    pin: false, snap: false, fold: false, inputMode: 'interactive', keyWake: false,
    motionPref: 'system', checkUpdates: false,
    rotation: false, rotateDays: 3, rotatePresets: [],
    lang: 'zh-CN',
    accent: null, bg: null, surface: null,
    density: 'comfortable', valueMode: 'percent', countdown: true, urgent: 10,
    watch: 30, healthyColor: null, watchColor: null, urgentColor: null,
    intensity: 100, sensitivity: 100, particles: 24, trail: 680, spread: 100, gravity: 100,
    particleStyle: 'sparks', effectColors: null,
    preset: null
  };

  var S = {
    page: 'overview',
    lang: 'zh-CN',
    mode: 'light',
    material: 'porcelain',
    motion: 'full',
    settings: Object.assign({}, DEFAULTS),
    hostData: null,
    items: [], view: [], accounts: [], providers: [], creditPools: [],
    updates: null, updateTag: null, operation: null,
    now: Date.now(),
    revision: 0, profile: 'local', synthetic: false,
    connected: false, connectionError: null, commandError: null,
    load: { state: 'loading', errors: [], count: 0 },
    expanded: null,
    expandedPools: Object.create(null),
    pinnedPools: Object.create(null),
    poolDrafts: Object.create(null),
    showPoolAdder: false,
    monthly: false,
    onlyWidget: false,
    trendWindow: '5h',
    overviewFilter: 'all',
    overviewSearch: '',
    splitPct: loadSplitPct(),
    creditMenuOpen: null,
    previewOrbIdx: 0,
    settingsActiveSection: 'set-sampling',
    pendingSettingsAnchor: null,
    dragging: false,
    pointerDown: false,
    renderPending: false,
    legendOff: {},
    accountId: null,
    poolId: null,
    accountFilter: '',
    accountSort: loadAccountSort(),
    accountQuickFilter: 'all',
    accountPoolsCollapsed: null,
    collapsedProviders: Object.create(null),
    focusId: null,
    focusStreak: 0,
    rates: Object.create(null),
    tiers: Object.create(null),
    tracker: new R.Tracker(),
    undo: null
  };

  var toastEl = null;
  var toastTimer = 0;
  var tipEl = null;
  var tipTimer = 0;

  /* ---------- 全局属性 ---------- */

  function effectiveMotion() {
    var pref = S.settings.motionPref;
    if (pref === 'always') return 'reduced';
    if (pref === 'never') return 'full';
    var mq = window.matchMedia && window.matchMedia('(prefers-reduced-motion: reduce)');
    return mq && mq.matches ? 'reduced' : 'full';
  }

  function applyGlobals() {
    var root = document.documentElement;
    var s = S.settings;
    S.mode = s.bg ? (U.isLight(s.bg) ? 'light' : 'dark')
      : (s.preset && PRESET_LIGHT[s.preset] === false ? 'dark' : 'light');
    S.material = MATERIAL_OF[s.preset] || 'porcelain';
    S.motion = effectiveMotion();

    var lang = QM.normalizeLang ? QM.normalizeLang(S.lang) : (S.lang || 'zh-CN');
    S.lang = lang;
    root.setAttribute('data-mode', S.mode);
    root.setAttribute('data-material', S.material);
    root.setAttribute('data-motion', S.motion);
    root.setAttribute('data-lang', lang);
    root.setAttribute('data-density', s.density);
    root.setAttribute('lang', lang);
    root.setAttribute('data-host', QM.api && QM.api.isHost() ? 'on' : 'off');

    if (s.accent) root.style.setProperty('--accent', s.accent);
    else root.style.removeProperty('--accent');
    if (s.bg) root.style.setProperty('--bg', s.bg);
    else root.style.removeProperty('--bg');
    if (s.surface) root.style.setProperty('--surface', s.surface);
    else root.style.removeProperty('--surface');

    if (s.healthyColor) root.style.setProperty('--quota-healthy', 'rgb(' + s.healthyColor.join(',') + ')');
    if (s.watchColor) root.style.setProperty('--quota-watch', 'rgb(' + s.watchColor.join(',') + ')');
    if (s.urgentColor) root.style.setProperty('--quota-urgent', 'rgb(' + s.urgentColor.join(',') + ')');
  }

  function render(keep) {
    applyGlobals();
    if (QM.pages && QM.pages.render) QM.pages.render(keep);
  }

  /** 后台状态到达：正在拖拽或按着鼠标时先不重绘，等松手再补，
   *  免得把拖动目标换掉，或让按下与抬起落在不同元素上而丢掉一次点击。 */
  function renderBackground() {
    var S = QM.S;
    /* 抬起事件丢在窗口外时，按下标记不能一直卡住重绘。 */
    if (S.pointerDown && S.pointerDownAt && Date.now() - S.pointerDownAt > 1500) S.pointerDown = false;
    if (S.dragging || S.pointerDown) { S.renderPending = true; return; }
    render(S.page);
  }

  function set(patch, skipRender, keep) {
    for (var key in patch) S[key] = patch[key];
    if (!skipRender) render(keep);
  }

  /* ---------- 派生：每个窗口的状态、元信息、速率与档位 ---------- */

  var WINDOW_ORDER = ['5h', '1w', '1m'];

  function weightOf(key) { return R.weightOf(key); }

  function tierOf(key, weighted, sensitivity) {
    var current = S.tiers[key] || { tier: 'rest', below: 0 };
    var next = R.nextTier(current.tier, weighted, sensitivity, current.below);
    S.tiers[key] = next;
    return next.tier;
  }

  function enrich() {
    var s = S.settings;
    var intervalMs = s.interval * 1000;
    var now = S.now;
    var sensitivity = s.sensitivity / 100;
    var out = [];

    for (var i = 0; i < S.view.length; i++) {
      var row = S.view[i];
      var windows = row.windows || [];
      /* 周额度用尽时，同一行的 5h 剩余其实用不了：它表达「受周额度限制」，而不是再画一个 0%。 */
      var weekly = windows.filter(function (x) { return x.key === '1w'; })[0] || null;
      var weeklySpent = !!weekly && weekly.pct != null && isFinite(weekly.pct) && weekly.pct <= 0;
      var enriched = [];
      for (var j = 0; j < windows.length; j++) {
        var w = windows[j];
        var key = row.id + ':' + w.key;
        var observed = row.observedAt ? Date.parse(row.observedAt) : null;
        var cached = row.status === 'stale_cache';
        var resetMs = w.resetAt ? Date.parse(w.resetAt) : null;
        var resetText = F.resetText(w.resetAt, now, S.lang);
        var resetMin = resetMs == null || !isFinite(resetMs) ? null : Math.max(0, (resetMs - now) / 60000);

        var state = F.windowState({
          window: w, item: row, now: now, intervalMs: intervalMs,
          lowAt: s.urgent, watchAt: s.watch
        });

        /* 速率：优先用宿主给的最近一次消耗（recentUsed / recentSeconds）。 */
        var hostRate = (w.slope != null && isFinite(w.slope) && w.slope > 0) ? w.slope : null;
        var weighted = hostRate == null ? null : hostRate * weightOf(w.key);
        var tier = weighted == null ? 'rest' : tierOf(key, weighted, sensitivity);
        var entry = S.tiers[key];

        var sample = S.tracker.sample(key, {
          pct: w.pct,
          atMs: observed == null || !isFinite(observed) ? null : observed,
          resetAtMs: resetMs,
          cached: cached || state === 'cached' || state === 'stale',
          windowKey: w.key,
          sensitivity: sensitivity,
          precision: 0.2
        });

        var meta = F.metaOf({
          state: state, window: w, lang: S.lang, key: w.key,
          resetText: resetText, resetAt: w.resetAt,
          agoText: observed == null ? '—' : F.ago(observed, now),
          forecastMin: w.predictMin, resetMin: resetMin,
          limiter: null,
          reason: F.accountReason(row.status, S.lang)
        });

        /* 5h 是 1w 的子窗口：周额度已用尽时，本窗口的剩余读数仍然照实显示，
         * 只把状态与元信息换成「受周额度限制」，0% 只出现在 1w 那一格。 */
        if (w.key === '5h' && weeklySpent && w.pct != null && isFinite(w.pct) && w.pct > 0 &&
          !F.isDegraded(state)) {
          state = 'limited';
          meta = { text: QM.t('state.limitedWeekly'), tone: 'critical' };
        }

        var rateInfo = {
          key: key,
          rate: hostRate,
          weighted: weighted,
          tier: tier,
          alive: weighted != null && R.afterglowAlive(
            { tier: tier, atMs: observed == null ? 0 : observed, intervals: [] },
            now, intervalMs
          ),
          impact: sample.impact === true,
          delta: sample.delta || 0,
          recovery: sample.recovery === true,
          reset: sample.reset === true
        };
        S.rates[key] = rateInfo;

        var ghostFrom = null, ghostTo = null, ghostDir = null;
        if (sample.valid && !sample.reset && sample.from != null && sample.to != null && sample.from !== sample.to) {
          ghostFrom = Math.min(sample.from, sample.to);
          ghostTo = Math.max(sample.from, sample.to);
          ghostDir = sample.to < sample.from ? 'left' : 'right';
        }

        enriched.push(Object.assign({}, w, {
          state: state,
          resetText: resetText,
          resetAbs: F.absolute(w.resetAt, S.lang),
          resetMin: resetMin,
          meta: meta,
          glyph: F.glyphOf(state),
          rate: hostRate,
          rateText: F.rateText(hostRate),
          tier: tier,
          rateKey: key,
          cached: cached,
          _ghostFrom: ghostFrom,
          _ghostTo: ghostTo,
          _ghostDir: ghostDir
        }));
      }
      enriched.sort(function (a, b) {
        return WINDOW_ORDER.indexOf(a.key) - WINDOW_ORDER.indexOf(b.key);
      });
      var binding = null;
      for (var k = 0; k < enriched.length; k++) {
        if (!binding || enriched[k].risk < binding.risk) binding = enriched[k];
      }
      out.push(Object.assign({}, row, {
        windows: enriched,
        binding: binding,
        hasMonthly: enriched.some(function (x) { return x.key === '1m'; }),
        reason: F.accountReason(row.status, S.lang)
      }));
    }
    QM.view = out;
    return out;
  }

  /* ---------- 焦点卡：带迟滞，避免来回跳 ---------- */

  function focusCandidate() {
    var list = visibleItems(true).filter(function (row) { return !!row.binding; });
    if (!list.length) return null;
    list.sort(function (a, b) { return a.risk - b.risk; });
    return list[0];
  }

  function updateFocus() {
    var next = focusCandidate();
    if (!next) { S.focusId = null; S.focusStreak = 0; return; }
    if (!S.focusId) { S.focusId = next.id; S.focusStreak = 0; return; }
    if (next.id === S.focusId) { S.focusStreak = 0; return; }
    var current = QM.view.filter(function (row) { return row.id === S.focusId; })[0];
    if (!current || !current.binding) { S.focusId = next.id; S.focusStreak = 0; return; }
    /* 候选需连续 2 个样本比当前高 20% 才换。 */
    var better = next.risk < current.risk * 0.8;
    S.focusStreak = better ? S.focusStreak + 1 : 0;
    if (S.focusStreak >= 2) { S.focusId = next.id; S.focusStreak = 0; }
  }

  /* ---------- 查询 ---------- */

  function visibleItems(widgetOnly) {
    return (QM.view || []).filter(function (row) {
      if (!row.enabled) return false;
      if (widgetOnly && !row.widget) return false;
      if (S.onlyWidget && !row.widget) return false;
      return true;
    });
  }

  function widgetItems() {
    return (QM.view || []).filter(function (row) {
      if (!row.enabled || !row.widget) return false;
      if (row.scalar && !S.settings.showBalances) return false;
      return true;
    });
  }

  function anyMonthly() {
    return widgetItems().some(function (row) { return row.hasMonthly; });
  }

  function focusItem() {
    if (!S.focusId) return null;
    return (QM.view || []).filter(function (row) { return row.id === S.focusId; })[0] || null;
  }

  function tightest() {
    var best = null;
    widgetItems().forEach(function (row) {
      row.windows.forEach(function (w) {
        if (w.pct == null) return;
        if (!best || w.pct < best.w.pct) best = { row: row, w: w };
      });
    });
    return best;
  }

  /* ---------- 宿主状态进入后的统一入口 ---------- */

  function ingest() {
    if (QM.meter) QM.meter.begin();
    enrich();
    updateFocus();
    if (QM.effects) QM.effects.onState();
  }

  /* ---------- 反馈 ---------- */

  function showError(message) {
    var box = document.getElementById('errbox');
    if (!box) return;
    box.hidden = false;
    box.textContent = String(message);
  }

  /** 吐司：同一时刻最多一条。 */
  function toast(options) {
    if (!toastEl) toastEl = document.getElementById('toast');
    if (!toastEl) return;
    clearTimeout(toastTimer);
    var o = options || {};
    var html = '<span>' + U.esc(o.text || '') + '</span>';
    if (o.action) {
      html += '<button type="button" class="btn btn-sm" data-toast-action="1">' + U.esc(o.action.label) + '</button>';
    }
    toastEl.innerHTML = html;
    toastEl.setAttribute('data-kind', o.kind || 'info');
    toastEl.hidden = false;
    toastEl.classList.remove('is-leaving');
    toastEl.onclick = function (event) {
      if (!event.target.hasAttribute('data-toast-action')) return;
      if (o.action && o.action.fn) o.action.fn();
      hideToast();
    };
    toastTimer = setTimeout(hideToast, o.ms || 4000);
  }

  function hideToast() {
    if (!toastEl || toastEl.hidden) return;
    toastEl.classList.add('is-leaving');
    setTimeout(function () { toastEl.hidden = true; toastEl.classList.remove('is-leaving'); }, 150);
  }

  /** 保存回执：行内「已保存」，1.2s 后淡出。 */
  function receipt() {
    return '<span class="receipt" role="status">' + U.esc(QM.t('receipt.saved')) + '</span>';
  }

  /** 可撤销的一次性写入：10s 内可回滚。 */
  function undoable(text, undoFn) {
    S.undo = { fn: undoFn, at: Date.now() };
    toast({
      text: text,
      ms: 10000,
      action: {
        label: QM.t('toast.undo'),
        fn: function () {
          S.undo = null;
          undoFn();
          toast({ text: QM.t('toast.undone'), ms: 2000 });
        }
      }
    });
  }

  /**
   * 破坏性操作的确认：只有点了主按钮才返回 true；Esc / 取消 / 点背景都是 false。
   * 同一时刻只有一个确认框；浏览器不支持 dialog 时返回 false（宁可不删）。
   */
  function confirmDialog(options) {
    var o = options || {};
    var dialog = document.getElementById('confirm');
    if (!dialog || !dialog.showModal) return Promise.resolve(false);
    if (dialog.open) return Promise.resolve(false);
    dialog.querySelector('h2').textContent = o.title || '';
    dialog.querySelector('p').textContent = o.text || '';
    dialog.querySelector('[value=cancel]').textContent = o.cancel || QM.t('common.cancel');
    dialog.querySelector('[value=ok]').textContent = o.confirm || QM.t('common.confirm');
    dialog.returnValue = '';
    return new Promise(function (resolve) {
      dialog.onclose = function () {
        dialog.onclose = null;
        resolve(dialog.returnValue === 'ok');
      };
      dialog.showModal();
    });
  }

  /** 悬停 400ms 的提示卡。 */
  function tip(target, text) {
    if (!tipEl) tipEl = document.getElementById('tip');
    if (!tipEl) return;
    clearTimeout(tipTimer);
    tipTimer = setTimeout(function () {
      var rect = target.getBoundingClientRect();
      tipEl.textContent = text;
      tipEl.hidden = false;
      var top = rect.bottom + 6;
      var left = Math.min(rect.left, window.innerWidth - 276);
      tipEl.style.top = top + 'px';
      tipEl.style.left = Math.max(8, left) + 'px';
      tipEl.classList.add('is-open');
    }, 400);
  }

  function hideTip() {
    clearTimeout(tipTimer);
    if (!tipEl) return;
    tipEl.classList.remove('is-open');
  }

  /* ---------- 写入助手 ---------- */

  function writeSetting(key, value, opts) {
    var previous = S.settings[key];
    S.settings[key] = value;
    return QM.api.writeSetting(key, value).then(function (ok) {
      if (!ok) {
        S.settings[key] = previous;
        toast({ text: QM.t('toast.failed') + (S.commandError ? ' · ' + S.commandError : ''), kind: 'error' });
        render();
        return false;
      }
      if (opts && opts.undo) undoable(opts.undo, function () { writeSetting(key, previous); });
      return true;
    });
  }

  function writeTheme(patch, opts) {
    return QM.api.writeTheme(patch).then(function (ok) {
      if (!ok) {
        toast({ text: QM.t('toast.failed') + (S.commandError ? ' · ' + S.commandError : ''), kind: 'error' });
        return false;
      }
      if (opts && opts.undo) undoable(opts.undo, opts.revert);
      return true;
    });
  }

  function copyText(text, toastMessage) {
    var val = String(text == null ? '' : text);
    var msg = toastMessage || QM.t('ctx.copied', { v: val });
    if (typeof navigator !== 'undefined' && navigator.clipboard && navigator.clipboard.writeText) {
      navigator.clipboard.writeText(val).then(function () {
        toast({ text: msg, ms: 2600 });
      }, function () {
        toast({ text: msg, ms: 3200 });
      });
    } else {
      toast({ text: msg, ms: 2600 });
    }
  }

  /** 在趋势图中独显或恢复全部曲线：若已是唯一可见曲线则恢复全部，否则仅保留该曲线。 */
  function soloTrend(rowId) {
    var rows = visibleItems().filter(function (r) { return !(r.scalar && !r.windows.length); });
    if (!rows.length || !rowId) return false;
    var others = rows.filter(function (r) { return r.id !== rowId; });
    var alreadySolo = !S.legendOff[rowId] && others.length > 0 && others.every(function (r) { return !!S.legendOff[r.id]; });
    if (alreadySolo) {
      S.legendOff = {};
      return false;
    }
    var next = {};
    others.forEach(function (r) { next[r.id] = true; });
    S.legendOff = next;
    return true;
  }

  function isTrendSolo(rowId) {
    var rows = visibleItems().filter(function (r) { return !(r.scalar && !r.windows.length); });
    var others = rows.filter(function (r) { return r.id !== rowId; });
    return !!rowId && !S.legendOff[rowId] && others.length > 0 && others.every(function (r) { return !!S.legendOff[r.id]; });
  }

  /* ---------- 积分池共用领域助手（宿主模式与夹具模式共用） ---------- */

  var BUILTIN_POOL_META = {
    'openai-credits': {
      poolId: 'openai-credits',
      provider: 'openai-credits',
      label: 'OpenAI API',
      shortLabel: 'OA',
      unit: 'USD',
      scale: 2,
      supportsWebSync: true,
      consoleUrl: 'https://platform.openai.com/settings/organization/billing/credit-grants',
      deductionOrderZh: null,
      deductionOrderEn: null
    },
    'workbuddy-ai': {
      poolId: 'workbuddy-ai',
      provider: 'workbuddy',
      label: 'WorkBuddy',
      shortLabel: 'WB',
      unit: 'credit',
      scale: 2,
      supportsWebSync: false,
      consoleUrl: 'https://www.workbuddy.ai/profile/plans-usage',
      deductionOrderZh: '模型专属优先 → 临期优先 → 同到期日基础优先',
      deductionOrderEn: 'Model-specific first → Earliest expiry first → Base before bonus'
    },
    'workbuddy-cn': {
      poolId: 'workbuddy-cn',
      provider: 'workbuddy',
      label: 'WorkBuddy CN',
      shortLabel: 'WB',
      unit: 'credit',
      scale: 2,
      supportsWebSync: false,
      consoleUrl: 'https://www.workbuddy.cn/profile/plans-usage',
      deductionOrderZh: '模型专属优先 → 临期优先 → 同到期日基础优先',
      deductionOrderEn: 'Model-specific first → Earliest expiry first → Base before bonus'
    },
    'trae-ai-credits': {
      poolId: 'trae-ai-credits',
      provider: 'trae-ai',
      label: 'Trae',
      shortLabel: 'TR',
      unit: 'USD',
      scale: 2,
      supportsWebSync: false,
      consoleUrl: 'https://www.trae.ai/account-setting#usage',
      deductionOrderZh: '优先扣基础美元额度 → 赠送美元额度 → 即用即付 (每 $3 结算)',
      deductionOrderEn: 'Basic Usage first → Bonus Usage → On-Demand ($3 increments)'
    },
    'trae-cn-credits': {
      poolId: 'trae-cn-credits',
      provider: 'trae-cn',
      label: 'Trae CN',
      shortLabel: 'TC',
      unit: 'credit',
      scale: 0,
      supportsWebSync: false,
      consoleUrl: 'https://www.trae.cn/dashboard',
      deductionOrderZh: '临期优先；同到期日优先扣奖励积分 > 会员积分 > 增购积分',
      deductionOrderEn: 'Earliest expiry first; same expiry: Reward > Membership > Add-on'
    }
  };

  var BUILTIN_PROVIDER_DISPLAY = {
    'openai-credits': {
      id: 'openai-credits', code: 'OA',
      zh: 'OpenAI API 赠金', en: 'OpenAI API Credits',
      shortName: 'OpenAI API'
    },
    workbuddy: {
      id: 'workbuddy', code: 'WB',
      zh: 'WorkBuddy', en: 'WorkBuddy',
      shortName: 'WorkBuddy'
    },
    trae: {
      id: 'trae', code: 'TR',
      zh: 'Trae / Trae CN', en: 'Trae / Trae CN',
      shortName: 'Trae'
    },
    'trae-ai': {
      id: 'trae-ai', code: 'TR',
      zh: 'Trae 国际版', en: 'Trae',
      shortName: 'Trae'
    },
    'trae-cn': {
      id: 'trae-cn', code: 'TC',
      zh: 'Trae CN', en: 'Trae CN',
      shortName: 'Trae CN'
    }
  };

  function pow10(scale) {
    var n = 1;
    for (var i = 0; i < scale; i++) n *= 10;
    return n;
  }

  function groupThousands(whole) {
    return String(whole).replace(/\B(?=(\d{3})+(?!\d))/g, ',');
  }

  var BUILTIN_PROVIDER_COLOR = {
    'opencode-go': '#91a9ff',
    codex: '#7ed9bc',
    'claude-code': '#D97757',
    opendesign: '#d1a4ff',
    antigravity: '#a5b2ef',
    deepseek: '#75c8f3',
    'command-code': '#f1b371',
    'openai-credits': '#10A37F',
    workbuddy: '#0CC8A5',
    'trae-ai': '#32F08C',
    'trae-cn': '#32F08C',
    trae: '#32F08C'
  };

  function hashString(str) {
    var h = 2166136261;
    var s = String(str || '');
    for (var i = 0; i < s.length; i++) {
      h ^= s.charCodeAt(i);
      h = Math.imul(h, 16777619);
    }
    return h >>> 0;
  }

  /** 鲜明账号色级联（#185）：显式 row.color -> 安全 provider.color -> 确定性 QM.PALETTE 哈希（零单调灰点）。 */
  function accountColor(entryOrAccount, rows) {
    var acct = entryOrAccount && entryOrAccount.account ? entryOrAccount.account : entryOrAccount;
    var mode = S.mode === 'dark' ? 'dark' : 'light';
    var acctId = acct && acct.id ? acct.id : '';
    var list = Array.isArray(rows) ? rows : (QM.view || []).filter(function (r) { return r.accountId === acctId; });

    for (var i = 0; i < list.length; i++) {
      if (list[i] && list[i].color && U.hexOk(list[i].color)) {
        var pair = QM.color && QM.color.derivePair ? QM.color.derivePair(list[i].color) : null;
        if (pair) return pair[mode];
      }
    }

    var provId = acct && acct.provider ? acct.provider : '';
    var prov = (S.providers || []).filter(function (p) { return p.id === provId; })[0];
    var provHex = (prov && U.hexOk(prov.color)) ? prov.color : (BUILTIN_PROVIDER_COLOR[provId] || null);
    if (provHex && U.hexOk(provHex) && (!QM.color || !QM.color.nearStatus || !QM.color.nearStatus(provHex))) {
      var pPair = QM.color && QM.color.derivePair ? QM.color.derivePair(provHex) : null;
      if (pPair) return pPair[mode];
      return provHex;
    }

    var vivid = (QM.PALETTE || []).filter(function (p) { return p && p.id !== 'stone' && p.id !== 'ink'; });
    if (!vivid.length) vivid = QM.PALETTE || [];
    if (vivid.length) {
      var pick = vivid[hashString(acctId || provId || 'acct') % vivid.length];
      return mode === 'dark' ? pick.dark : pick.light;
    }
    return 'var(--accent)';
  }

  function formatMinor(minor, scale, unit, langOrEn) {
    if (minor == null || !isFinite(minor) || minor < 0) return '—';
    var s = Math.max(0, Math.min(9, Number(scale) || 0));
    var u = String(unit || '').toLowerCase();
    var useZh = typeof langOrEn === 'boolean'
      ? !langOrEn
      : (QM.isZh ? QM.isZh(langOrEn == null ? S.lang : langOrEn) : false);
    var div = pow10(s);
    var whole = Math.floor(minor / div);
    var frac = Math.round(minor % div);
    var num = groupThousands(whole);
    var forceTwo = u === 'usd' || u === 'cny';
    if (s > 0 && (forceTwo || frac > 0)) {
      var pad = String(frac);
      while (pad.length < s) pad = '0' + pad;
      num += '.' + pad;
    } else if (s === 0 && forceTwo) {
      num += '.00';
    }
    if (u === 'usd') return '$' + num;
    if (u === 'cny') return '¥' + num;
    if (u === 'credit') return useZh ? num + ' 积分' : num + ' credits';
    if (u === 'request') return useZh ? num + ' 次' : num + ' req';
    if (u === 'token') return num + ' tokens';
    return num;
  }

  function formatMinorInput(minor, scale, unit) {
    if (minor == null || !isFinite(minor) || minor < 0) return '';
    var s = Math.max(0, Math.min(9, Number(scale) || 0));
    if (s === 0) return String(Math.round(minor));
    var u = String(unit || '').toLowerCase();
    var div = pow10(s);
    var whole = Math.floor(minor / div);
    var frac = Math.round(minor % div);
    var forceTwo = u === 'usd' || u === 'cny';
    if (!forceTwo && frac === 0) return String(whole);
    var pad = String(frac);
    while (pad.length < s) pad = '0' + pad;
    if (!forceTwo) pad = pad.replace(/0+$/, '');
    return whole + '.' + pad;
  }

  /** 精确整数小数解析（无浮点舍入误差），非法输入返回 null。 */
  function parseMinor(raw, scale) {
    if (raw == null) return null;
    var s = Math.max(0, Math.min(9, Number(scale) || 0));
    var cleaned = String(raw).trim().replace(/^[$¥]\s*/, '').replace(/,/g, '');
    if (!cleaned || !/^\d+(?:\.\d+)?$/.test(cleaned)) return null;
    var parts = cleaned.split('.');
    var whole = parseInt(parts[0], 10);
    if (!isFinite(whole)) return null;
    var fracPart = parts[1] || '';
    var trimmedFrac = fracPart.replace(/0+$/, '');
    if (trimmedFrac.length > s) return null;
    var fracVal = 0;
    if (s > 0 && trimmedFrac.length > 0) {
      var padded = trimmedFrac;
      while (padded.length < s) padded += '0';
      fracVal = parseInt(padded, 10);
    }
    var out = whole * pow10(s) + fracVal;
    return isFinite(out) && out <= Number.MAX_SAFE_INTEGER ? out : null;
  }

  function validIsoDate(str) {
    var m = /^(\d{4})-(\d{2})-(\d{2})$/.exec(String(str || '').trim());
    if (!m) return false;
    var y = Number(m[1]), mo = Number(m[2]), d = Number(m[3]);
    if (mo < 1 || mo > 12 || d < 1 || d > 31) return false;
    var dt = new Date(Date.UTC(y, mo - 1, d));
    return dt.getUTCFullYear() === y && dt.getUTCMonth() === mo - 1 && dt.getUTCDate() === d;
  }

  function toIsoDate(dt) {
    var y = dt.getFullYear();
    var m = dt.getMonth() + 1;
    var d = dt.getDate();
    return y + '-' + (m < 10 ? '0' : '') + m + '-' + (d < 10 ? '0' : '') + d;
  }

  function monthEndIso(nowMs) {
    var base = new Date(nowMs || S.now || Date.now());
    return toIsoDate(new Date(base.getFullYear(), base.getMonth() + 1, 0));
  }

  function daysAheadIso(nowMs, days) {
    var base = new Date(nowMs || S.now || Date.now());
    return toIsoDate(new Date(base.getFullYear(), base.getMonth(), base.getDate() + (days || 0)));
  }

  function poolAccent(providerOrPool) {
    if (providerOrPool === 'trae' || providerOrPool === 'trae-ai' || providerOrPool === 'trae-ai-credits' ||
      providerOrPool === 'trae-cn' || providerOrPool === 'trae-cn-credits') {
      return 'var(--cp-trae)';
    }
    if (QM.preview && QM.preview.poolAccent) return QM.preview.poolAccent(providerOrPool);
    if (providerOrPool === 'openai-credits') return 'var(--cp-openai)';
    if (providerOrPool === 'workbuddy' || providerOrPool === 'workbuddy-ai' || providerOrPool === 'workbuddy-cn') {
      return 'var(--cp-workbuddy)';
    }
    return 'var(--accent)';
  }

  function providerDisplay(id) {
    var found = (S.providers || []).filter(function (p) { return p.id === id; })[0];
    var color = (found && found.color) || BUILTIN_PROVIDER_COLOR[id] || null;
    if (id === 'harness') {
      return { id: 'harness', code: 'HM', name: QM.t('acc.customSource'), accent: 'var(--acct-stone)', color: color };
    }
    if (id === 'claude-code') {
      return {
        id: 'claude-code', code: (found && found.code) || 'CL',
        name: QM.t('provider.claudeCode.name'), accent: color || 'var(--accent)', color: color
      };
    }
    if (id === 'antigravity') {
      return {
        id: 'antigravity', code: (found && found.code) || 'AG',
        name: QM.t('provider.googleAi.name'), accent: color || 'var(--accent)', color: color
      };
    }
    if (id === 'codex') {
      return {
        id: 'codex', code: (found && found.code) || 'CX',
        name: QM.t('provider.chatgptCodex.name'), accent: color || 'var(--accent)', color: color
      };
    }
    var builtin = BUILTIN_PROVIDER_DISPLAY[id];
    if (builtin) {
      return {
        id: builtin.id,
        code: builtin.code,
        name: QM.isZh && QM.isZh(S.lang) ? builtin.zh : builtin.en,
        shortName: builtin.shortName,
        accent: poolAccent(builtin.id),
        color: color
      };
    }
    if (found) {
      return {
        id: found.id,
        code: found.code || found.id,
        name: found.id === 'harness' ? QM.t('acc.customSource') : found.name,
        accent: color || 'var(--accent)',
        color: color
      };
    }
    return { id: id, code: id, name: id, accent: 'var(--accent)', color: color };
  }

  function normalizePool(raw) {
    if (!raw) return null;
    var ev = raw.evaluated || raw;
    var meta = BUILTIN_POOL_META[ev.poolId || raw.poolId] || {};
    return Object.assign({}, meta, ev, {
      enabled: raw.enabled != null ? !!raw.enabled : !!ev.enabled,
      widget: raw.widget != null ? !!raw.widget : (ev.widget !== false),
      pending: raw.pending != null ? !!raw.pending : !!ev.pending,
      custom: !!(raw.custom || ev.custom),
      hasHarness: !!(raw.hasHarness || ev.hasHarness),
      syncStatus: raw.syncStatus || ev.syncStatus || 'idle',
      error: raw.error != null ? raw.error : (ev.error || null),
      lots: Array.isArray(ev.lots) ? ev.lots : []
    });
  }

  function fallbackPoolFromMeta(poolId) {
    var meta = BUILTIN_POOL_META[poolId];
    if (!meta) return null;
    return {
      poolId: meta.poolId,
      provider: meta.provider,
      label: meta.label,
      shortLabel: meta.shortLabel,
      organization: null,
      unit: meta.unit,
      scale: meta.scale,
      automatic: false,
      supportsWebSync: meta.supportsWebSync,
      consoleUrl: meta.consoleUrl,
      deductionOrder: meta.deductionOrderZh,
      enabled: false,
      widget: true,
      pending: false,
      syncStatus: 'idle',
      error: null,
      totalMinor: null,
      remainingMinor: null,
      remainingTextZh: null,
      remainingTextEn: null,
      totalTextZh: null,
      totalTextEn: null,
      pct: null,
      exhausted: false,
      available: false,
      activeLotCount: 0,
      expiredLotCount: 0,
      lots: [],
      nearestExpiry: null,
      urgency: 'unknown',
      freshness: meta.supportsWebSync ? 'fresh' : 'manual',
      stale: false,
      recordedAt: null,
      lotSumMismatch: false
    };
  }

  function pools() {
    var list = (S.creditPools || []).map(normalizePool).filter(Boolean);
    if (list.length) return list;
    /* 向后兼容旧字段 openaiGrant / openaiSync */
    if (!S.synthetic && S.openaiSync) {
      var g = S.openaiGrant, sync = S.openaiSync;
      var base = fallbackPoolFromMeta('openai-credits');
      base.enabled = !!sync.enabled;
      base.widget = sync.widget !== false;
      base.pending = !!sync.pending;
      base.error = sync.error || null;
      base.syncStatus = sync.error ? 'offline' : (sync.enabled ? 'synced' : 'idle');
      if (g) {
        var amt = formatMinor(g.remainingCents, 2, 'USD', false);
        var tot = formatMinor(g.totalCents, 2, 'USD', false);
        base.automatic = !!g.automatic;
        base.totalMinor = g.totalCents;
        base.remainingMinor = g.remainingCents;
        base.remainingTextZh = g.remainingCents == null ? null : amt;
        base.remainingTextEn = g.remainingCents == null ? null : amt;
        base.totalTextZh = tot;
        base.totalTextEn = tot;
        base.pct = (g.remainingCents != null && g.totalCents > 0 && g.remainingCents <= g.totalCents)
          ? Math.round((g.remainingCents / g.totalCents) * 1000) / 10 : null;
        base.exhausted = g.remainingCents === 0;
        base.available = g.remainingCents != null && g.remainingCents > 0;
        base.recordedAt = g.recordedAt || null;
        base.stale = !g.automatic || !sync.enabled || !!sync.error ||
          (g.recordedAt ? (S.now - Date.parse(g.recordedAt) > 30 * 60000) : false);
        base.freshness = !g.automatic ? 'manual' : sync.error ? 'stale_offline' : base.stale ? 'stale_age' : 'fresh';
        base.urgency = base.exhausted ? 'exhausted' : (g.expiresOn ? 'normal' : 'unknown');
        if (g.expiresOn) {
          base.nearestExpiry = {
            expiry: { kind: 'date', date: g.expiresOn },
            expiringMinor: g.expiringCents != null ? g.expiringCents : (g.remainingCents || 0),
            daysLeft: null,
            partial: g.expiringCents != null && g.remainingCents != null && g.expiringCents < g.remainingCents
          };
        }
      }
      return [base];
    }
    return [];
  }

  function poolById(poolId) {
    var found = pools().filter(function (p) { return p.poolId === poolId; })[0];
    return found || fallbackPoolFromMeta(poolId);
  }

  function familyOf(poolOrId) {
    var id = typeof poolOrId === 'string' ? poolOrId : (poolOrId && (poolOrId.provider || poolOrId.poolId));
    if (id === 'workbuddy' || id === 'workbuddy-ai' || id === 'workbuddy-cn') return 'workbuddy';
    if (id === 'trae' || id === 'trae-ai' || id === 'trae-ai-credits' || id === 'trae-cn' || id === 'trae-cn-credits') {
      return 'trae';
    }
    if (id === 'openai-credits') return 'openai-credits';
    return id || '';
  }

  function hasRecord(pool) {
    if (!pool) return false;
    return pool.remainingMinor != null || pool.totalMinor != null ||
      (pool.lots && pool.lots.length > 0) || !!pool.recordedAt;
  }

  function isActivePool(pool) {
    if (!pool) return false;
    return !!(pool.custom || pool.enabled || pool.pending || hasRecord(pool) ||
      pool.syncStatus === 'auth_required' || pool.error ||
      S.poolDrafts[pool.poolId] || S.pinnedPools[pool.poolId]);
  }

  function defaultWorkbuddyPoolId() {
    var list = pools();
    var wbActive = list.filter(function (p) { return familyOf(p) === 'workbuddy' && isActivePool(p); })[0];
    if (wbActive) return wbActive.poolId;
    var wbFirst = list.filter(function (p) { return familyOf(p) === 'workbuddy'; })[0];
    return wbFirst ? wbFirst.poolId : 'workbuddy-ai';
  }

  function defaultTraePoolId() {
    var list = pools();
    var trActive = list.filter(function (p) { return familyOf(p) === 'trae' && isActivePool(p); })[0];
    if (trActive) return trActive.poolId;
    return (QM.isZh && QM.isZh(S.lang)) ? 'trae-cn-credits' : 'trae-ai-credits';
  }

  function poolTitle(pool) {
    if (!pool) return '';
    var code = QM.currentLang ? QM.currentLang() : S.lang;
    if (pool.poolId === 'openai-credits') {
      return code === 'zh-CN' ? 'OpenAI API 赠金' : code === 'zh-TW' ? 'OpenAI API 贈金' : 'OpenAI API Credits';
    }
    if (pool.poolId === 'workbuddy-cn') {
      return code === 'zh-CN' ? 'WorkBuddy 国内版' : code === 'zh-TW' ? 'WorkBuddy 中國版' : 'WorkBuddy CN';
    }
    if (pool.poolId === 'workbuddy-ai') return 'WorkBuddy';
    if (pool.poolId === 'trae-ai-credits') {
      return code === 'zh-CN' ? 'Trae 国际版' : code === 'zh-TW' ? 'Trae 國際版' : 'Trae';
    }
    if (pool.poolId === 'trae-cn-credits') return 'Trae CN';
    return pool.label || pool.poolId;
  }

  function deductionOrderText(pool) {
    if (!pool) return '';
    var zh = QM.isZh ? QM.isZh(S.lang) : false;
    var meta = BUILTIN_POOL_META[pool.poolId];
    if (meta && (meta.deductionOrderZh || meta.deductionOrderEn)) {
      return zh ? (meta.deductionOrderZh || '') : (meta.deductionOrderEn || '');
    }
    return pool.deductionOrder || '';
  }

  function expiryDateText(expiry) {
    if (!expiry) return '';
    if (expiry.kind === 'date' && expiry.date) return expiry.date;
    if (expiry.kind === 'at' && expiry.at) {
      var ms = Date.parse(expiry.at);
      if (!isFinite(ms)) return expiry.at;
      var d = new Date(ms);
      return toIsoDate(d) + ' ' + F.clock(ms);
    }
    if (expiry.kind === 'perpetual') return QM.t('cp.expiry.perpetual');
    return QM.t('cp.pill.unknown');
  }

  function expiryTooltip(expiry) {
    if (!expiry) return '';
    var zh = QM.isZh ? QM.isZh(S.lang) : false;
    if (expiry.kind === 'date' && expiry.date) {
      var tz = '';
      if (expiry.tzOffsetMinutes != null) {
        var mins = Number(expiry.tzOffsetMinutes);
        var sign = mins >= 0 ? '+' : '-';
        var abs = Math.abs(mins);
        var h = Math.floor(abs / 60);
        var m = abs % 60;
        tz = ' (UTC' + sign + h + (m ? ':' + (m < 10 ? '0' : '') + m : '') + ')';
      }
      return (zh ? '到期日期：' : QM.t('time.duePrefix') + ': ') + expiry.date + tz;
    }
    if (expiry.kind === 'at' && expiry.at) {
      var ms = Date.parse(expiry.at);
      var local = expiry.at;
      if (isFinite(ms)) {
        try { local = new Date(ms).toLocaleString(S.lang || 'en'); }
        catch (_) { local = new Date(ms).toLocaleString('en-US'); }
      }
      return (zh ? '精确到期时刻：' : QM.t('time.duePrefix') + ': ') + local + ' · UTC ' + expiry.at;
    }
    return '';
  }

  function planPresets(poolId) {
    if (poolId === 'trae-ai-credits') {
      return [
        { label: 'Lite $8', total: '8' },
        { label: 'Pro $20', total: '20' },
        { label: 'Pro+ $60', total: '60' },
        { label: 'Ultra $200', total: '200' }
      ];
    }
    if (poolId === 'trae-cn-credits') {
      return [
        { label: 'Free 500', total: '500' },
        { label: 'Lite 2,000', total: '2000' },
        { label: 'Pro 4,000', total: '4000' },
        { label: 'Pro+ 12,000', total: '12000' },
        { label: 'Ultra 40,000', total: '40000' }
      ];
    }
    if (poolId === 'workbuddy-ai') {
      return [
        { label: 'Free 100', total: '100' },
        { label: 'Pro 2,000', total: '2000' },
        { label: 'Pro+ 5,500', total: '5500' },
        { label: 'Ultra 25,000', total: '25000' }
      ];
    }
    if (poolId === 'workbuddy-cn') {
      var code = QM.currentLang ? QM.currentLang() : S.lang;
      return [
        { label: 'Free 500', total: '500' },
        { label: code === 'zh-CN' ? '标准版 4,000' : code === 'zh-TW' ? '標準版 4,000' : 'Standard 4,000', total: '4000' },
        { label: 'Pro 9,000', total: '9000' },
        { label: 'Ultra 50,000', total: '50000' }
      ];
    }
    return [];
  }

  function sourceChoices(poolId) {
    var keys;
    if (poolId === 'openai-credits') {
      keys = ['grant', 'manual'];
    } else if (familyOf(poolId) === 'workbuddy') {
      keys = ['plan_base', 'plan_bonus', 'checkin', 'welcome_promo', 'topup', 'model_specific', 'manual'];
    } else if (poolId === 'trae-ai-credits') {
      keys = ['plan_base', 'plan_bonus', 'manual'];
    } else if (poolId === 'trae-cn-credits') {
      keys = ['membership', 'addon', 'reward', 'checkin', 'manual'];
    } else {
      keys = ['manual', 'grant', 'reward'];
    }
    return keys.map(function (k) {
      return [k, QM.t('cp.lots.source.' + k)];
    });
  }

  function sourceLabel(source) {
    if (!source) return '';
    var key = 'cp.lots.source.' + source;
    return QM.i18nHas && QM.i18nHas(key) ? QM.t(key) : source;
  }

  QM.credits = {
    BUILTIN_POOL_META: BUILTIN_POOL_META,
    formatMinor: formatMinor,
    formatMinorInput: formatMinorInput,
    parseMinor: parseMinor,
    validIsoDate: validIsoDate,
    monthEndIso: monthEndIso,
    daysAheadIso: daysAheadIso,
    poolAccent: poolAccent,
    providerDisplay: providerDisplay,
    pools: pools,
    poolById: poolById,
    familyOf: familyOf,
    hasRecord: hasRecord,
    isActivePool: isActivePool,
    defaultWorkbuddyPoolId: defaultWorkbuddyPoolId,
    defaultTraePoolId: defaultTraePoolId,
    poolTitle: poolTitle,
    deductionOrderText: deductionOrderText,
    expiryDateText: expiryDateText,
    expiryTooltip: expiryTooltip,
    planPresets: planPresets,
    sourceChoices: sourceChoices,
    sourceLabel: sourceLabel
  };

  QM.S = S;
  QM.DEFAULTS = DEFAULTS;
  QM.MATERIAL_OF = MATERIAL_OF;
  QM.TERRACOTTA_THEME = TERRACOTTA_THEME;
  QM.PALETTE = (QM.fixtures && QM.fixtures.palette) || [];
  QM.ACCOUNT_SORTS = ACCOUNT_SORTS;
  QM.saveAccountSort = saveAccountSort;
  QM.saveSplitPct = saveSplitPct;
  QM.accountColor = accountColor;
  QM.copyText = copyText;
  QM.soloTrend = soloTrend;
  QM.isTrendSolo = isTrendSolo;
  QM.view = [];
  QM.render = render;
  QM.renderBackground = renderBackground;
  QM.set = set;
  QM.applyGlobals = applyGlobals;
  QM.ingest = ingest;
  QM.visibleItems = visibleItems;
  QM.widgetItems = widgetItems;
  QM.anyMonthly = anyMonthly;
  QM.focusItem = focusItem;
  QM.tightest = tightest;
  QM.showError = showError;
  QM.toast = toast;
  QM.hideToast = hideToast;
  QM.receipt = receipt;
  QM.undoable = undoable;
  QM.confirm = confirmDialog;
  QM.tip = tip;
  QM.hideTip = hideTip;
  QM.writeSetting = writeSetting;
  QM.writeTheme = writeTheme;

  window.addEventListener('error', function (event) {
    showError(QM.tr('脚本错误：', 'Script error: ') + (event.message || 'unknown') +
      (event.filename ? ' @ ' + event.filename.split('/').pop() + ':' + event.lineno : ''));
  });
})();
