/* QuotaMochi · 应用状态：宿主 State → 视图模型、速率与档位、反馈（吐司 / 回执 / 撤销）
 * 页面只读 QM.S 与 QM.view；写操作一律走 QM.api。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var F = QM.format, R = QM.rate, U = QM.util;

  /* 材质形状：宿主只有 5 个外观预设，形状由预设确定性派生（见交付说明）。 */
  var MATERIAL_OF = {
    paper: 'porcelain', graphite: 'telemetry', dusk: 'mochi', jade: 'porcelain', contrast: 'swiss'
  };
  var PRESET_LIGHT = { paper: true, graphite: false, dusk: false, jade: false, contrast: false };

  var DEFAULTS = {
    interval: 60, overviewMonthly: false, widgetMonthly: false,
    showReset: true, showBalances: true, opacity: 100, scale: 100, ball: false,
    hatch: true, burn: true, footer: true, backgroundOpacity: null,
    pin: false, snap: false, fold: false, inputMode: 'interactive', keyWake: false,
    motionPref: 'system', checkUpdates: false,
    rotation: false, rotateDays: 3, rotatePresets: [],
    lang: 'zh',
    accent: null, bg: null, surface: null,
    density: 'comfortable', valueMode: 'percent', countdown: true, urgent: 10,
    watch: 25, healthyColor: null, watchColor: null, urgentColor: null,
    intensity: 100, sensitivity: 100, particles: 24, trail: 680, spread: 100, gravity: 100,
    particleStyle: 'sparks', effectColors: null,
    preset: null
  };

  var S = {
    page: 'overview',
    lang: 'zh',
    mode: 'light',
    material: 'porcelain',
    motion: 'full',
    settings: Object.assign({}, DEFAULTS),
    hostData: null,
    items: [], view: [], accounts: [], providers: [],
    updates: null, operation: null,
    now: Date.now(),
    revision: 0, profile: 'local', synthetic: false,
    connected: false, connectionError: null, commandError: null,
    load: { state: 'loading', errors: [], count: 0 },
    expanded: null,
    monthly: false,
    onlyWidget: false,
    trendWindow: '5h',
    dragging: false,
    pointerDown: false,
    renderPending: false,
    legendOff: {},
    accountId: null,
    accountFilter: '',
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

    root.setAttribute('data-mode', S.mode);
    root.setAttribute('data-material', S.material);
    root.setAttribute('data-motion', S.motion);
    root.setAttribute('data-lang', S.lang);
    root.setAttribute('data-density', s.density);
    root.setAttribute('lang', S.lang === 'en' ? 'en' : 'zh-CN');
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
    render();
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

  QM.S = S;
  QM.DEFAULTS = DEFAULTS;
  QM.MATERIAL_OF = MATERIAL_OF;
  QM.PALETTE = (QM.fixtures && QM.fixtures.palette) || [];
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
