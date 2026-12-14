/* QuotaMochi · 无宿主时的 State 形夹具（仅浏览器本地验证用）
 * 形状与 crates/quota-core/src/dashboard.rs 的 State 完全一致，并实现同一套 Action，
 * 因此页面代码不区分宿主与夹具；宿主模式不会加载本文件。
 * 全部为合成数据：synthetic 恒为 true，不含任何真实账号、密钥或余额。
 * 连接类动作（saveAccount / browseAccount / startConnection / connectLocal / openApproval /
 * themeFile / showWidget / checkRelease）在此模式下如实拒绝，不伪造成功。
 */
(function () {
  'use strict';

  var NOW = Date.now();
  function iso(ms) { return new Date(ms).toISOString(); }
  function minutes(n) { return n * 60000; }
  function hours(n) { return n * 3600000; }
  function days(n) { return n * 86400000; }

  /* ---------- 合成读数 ---------- */

  function trend(points, forecast, exhaustAt, recentUsed, recentSeconds) {
    return {
      points: points.map(function (p) { return [iso(p[0]), p[1]]; }),
      forecast: forecast ? forecast.map(function (p) { return [iso(p[0]), p[1]]; }) : null,
      exhaustAt: exhaustAt ? iso(exhaustAt) : null,
      recentUsed: recentUsed,
      recentSeconds: recentSeconds
    };
  }

  /* 由当前值与速率倒推一段历史：只用于让夹具有「历史」，不是预测。
     t=0 的点必须等于当前值；越早剩余越多。 */
  function history(pct, perMinute, spanMinutes, stepMinutes) {
    var out = [];
    for (var t = spanMinutes; t >= 0; t -= stepMinutes) {
      var value = pct + perMinute * t;
      out.push([NOW - minutes(t), Math.max(0, Math.min(100, Math.round(value * 10) / 10))]);
    }
    return out;
  }

  function windowOf(key, pct, resetInMs, perMinute, recentSeconds) {
    var used = recentSeconds || 60;
    var recent = Math.max(0, perMinute * (used / 60));
    var span = key === '5h' ? 240 : key === '1w' ? 1440 : 4320;
    var step = key === '5h' ? 10 : 60;
    var exhaust = perMinute > 0 && pct > 0 ? NOW + minutes(pct / perMinute) : null;
    var status = pct == null ? 'unknown' : pct <= 0 ? 'exhausted' : pct <= 10 ? 'urgent' : pct <= 30 ? 'watch' : 'good';
    return {
      key: key,
      label: key,
      pct: pct,
      resetAt: resetInMs == null ? null : iso(NOW + resetInMs),
      remainingText: pct == null ? '' : Math.round(pct) + '%',
      usedText: pct == null ? '' : Math.round(100 - pct) + '%',
      status: status,
      trend: pct == null ? null : trend(history(pct, perMinute, span, step),
        exhaust ? [[NOW, pct], [exhaust, 0]] : null, exhaust, recent, used)
    };
  }

  var accounts = [
    { id: 'codex-local', alias: '本机 Codex', name: 'Codex', provider: 'codex' },
    { id: 'opencode-go-app', alias: 'OpenCode Go', name: 'OpenCode Go', provider: 'opencode-go' },
    { id: 'opendesign-local', alias: 'OpenDesign', name: 'OpenDesign', provider: 'opendesign' },
    { id: 'antigravity-local', alias: 'Antigravity', name: 'Antigravity', provider: 'antigravity' },
    { id: 'deepseek-key', alias: 'DeepSeek', name: 'DeepSeek', provider: 'deepseek' }
  ];

  var items = [
    {
      id: 'display:codex-local:main', accountId: 'codex-local', kind: 'other',
      label: '本机 Codex · CX', short: 'CX', enabled: true, widget: true, color: '#3651D6',
      status: 'healthy', observedAt: iso(NOW - minutes(1)), retryAt: null,
      windows: [
        windowOf('5h', 64, hours(2) + minutes(17), 0.19),
        windowOf('1w', 88, days(4) + hours(22), 0.03)
      ],
      scalar: null
    },
    {
      id: 'display:opencode-go-app:main', accountId: 'opencode-go-app', kind: 'other',
      label: 'OpenCode Go · GO', short: 'GO', enabled: true, widget: true, color: '#0B7676',
      status: 'healthy', observedAt: iso(NOW - minutes(1)), retryAt: null,
      windows: [
        windowOf('5h', 8, hours(1) + minutes(5), 0.42),
        windowOf('1w', 71, days(2) + hours(3), 0.02)
      ],
      scalar: null
    },
    {
      id: 'display:opendesign-local:main', accountId: 'opendesign-local', kind: 'group',
      label: 'OpenDesign · OD', short: 'OD', enabled: true, widget: true, color: '#6A43D9',
      status: 'healthy', observedAt: iso(NOW - minutes(2)), retryAt: null,
      windows: [
        windowOf('5h', 41, hours(3) + minutes(40), 0.08),
        windowOf('1w', 22, days(1) + hours(9), 0.31),
        windowOf('1m', 93, days(18) + hours(4), 0.01)
      ],
      scalar: null
    },
    {
      id: 'display:antigravity-local:gemini', accountId: 'antigravity-local', kind: 'group',
      label: 'Antigravity · Gemini', short: 'AG', enabled: true, widget: true, color: '#2E7D32',
      status: 'stale_cache', observedAt: iso(NOW - minutes(19)), retryAt: null,
      windows: [
        windowOf('5h', 55, hours(4) + minutes(10), 0.22),
        windowOf('1w', 96, days(5) + hours(1), 0.04)
      ],
      scalar: null
    },
    {
      id: 'display:deepseek-key:balance', accountId: 'deepseek-key', kind: 'balance',
      label: 'DeepSeek · 余额', short: 'DS', enabled: true, widget: true, color: '#B8235A',
      status: 'healthy', observedAt: iso(NOW - minutes(1)), retryAt: null,
      windows: [],
      scalar: { label: '余额', value: '18.40', unit: 'CNY', text: '¥18.40' }
    }
  ];

  var providers = [
    { id: 'codex', name: 'Codex', code: 'CX', method: 'local', help: true },
    { id: 'opencode-go', name: 'OpenCode Go', code: 'GO', method: 'local', help: true },
    { id: 'opendesign', name: 'OpenDesign', code: 'OD', method: 'auth', help: true },
    { id: 'antigravity', name: 'Antigravity', code: 'AG', method: 'local', help: true },
    { id: 'deepseek', name: 'DeepSeek', code: 'DS', method: 'key', help: true },
    { id: 'command-code', name: 'Command Code', code: 'CC', method: 'key', help: true },
    { id: 'harness', name: '自定义来源', code: 'HM', method: 'custom', help: false }
  ];

  var PRESET_COLORS = {
    paper: { background: '#F6F4EF', surface: '#FFFFFF', accent: '#0F7B6C' },
    graphite: { background: '#13171F', surface: '#1D232F', accent: '#7FA8D9' },
    dusk: { background: '#191526', surface: '#241D36', accent: '#CCAEFF' },
    jade: { background: '#0B1A16', surface: '#122922', accent: '#34D89A' },
    high_contrast: { background: '#000000', surface: '#0C0C0C', accent: '#3DE0CC' }
  };

  var state = {
    apiVersion: 1,
    now: iso(NOW),
    synthetic: true,
    displayRevision: 1,
    items: items,
    accounts: accounts.map(function (account, index) {
      var item = items[index] || null;
      return {
        account: account,
        enabled: true,
        editable: true,
        status: item ? item.status : null,
        observedAt: item ? item.observedAt : null,
        retryAt: null
      };
    }),
    providers: providers,
    accountOperation: { pending: false, approvalCode: null, notice: null },
    theme: {
      version: 1,
      accent: '#0F7B6C',
      background: '#F6F4EF',
      surface: '#FFFFFF',
      density: 'comfortable',
      valueMode: 'percent',
      showCountdown: true,
      lowThreshold: 10
    },
    appearance: {
      sampleIntervalSeconds: 60,
      showMonthly: false,
      recentUsage: true,
      burnEffect: true,
      dashboardFooter: true,
      backgroundOpacity: null,
      backgroundRevision: 0,
      overviewSections: ['focus', 'accounts'],
      effects: {
        intensity: 100,
        sensitivity: 100,
        particles: 24,
        trailMillis: 680,
        spread: 100,
        gravity: 100,
        style: 'sparks',
        colors: [[245, 181, 68], [255, 122, 47], [255, 59, 48]]
      },
      quotaColors: {
        watchAt: 30,
        healthy: [18, 113, 99],
        watch: [167, 91, 8],
        urgent: [183, 49, 45]
      },
      widget: {
        scale: 100,
        opacity: 100,
        showReset: true,
        showBalances: true,
        showMonthly: false,
        compactBall: false
      }
    },
    prefs: {
      language: 'zh-CN',
      pinned: false,
      snapEnabled: true,
      edgeAutoHide: true,
      widgetInputMode: 'auto_dodge',
      widgetKeyWake: true,
      widgetGuideDismissed: true,
      themeRotation: {
        enabled: false,
        days: 3,
        nextAt: null,
        included: ['paper', 'graphite', 'dusk', 'jade'],
        active: 'paper',
        colors: {},
        reduceMotion: null
      }
    },
    updates: { version: '0.0.0-fixture', checkOnStartup: false, status: { kind: 'idle' } }
  };

  /* ---------- 夹具动作 ---------- */

  function reject(message) { return Promise.reject(new Error(message)); }

  function luminance(hex) {
    var c = String(hex).replace('#', '');
    if (c.length !== 6) return 0;
    function f(v) { return v <= 0.03928 ? v / 12.92 : Math.pow((v + 0.055) / 1.055, 2.4); }
    return 0.2126 * f(parseInt(c.substr(0, 2), 16) / 255) +
      0.7152 * f(parseInt(c.substr(2, 2), 16) / 255) +
      0.0722 * f(parseInt(c.substr(4, 2), 16) / 255);
  }

  function contrast(a, b) {
    var x = luminance(a), y = luminance(b);
    return (Math.max(x, y) + 0.05) / (Math.min(x, y) + 0.05);
  }

  /* 宿主校验：底色与面板必须同亮暗，强调色对比 ≥ 3:1。 */
  function themeValid(theme) {
    var lightBg = luminance(theme.background) >= 0.35;
    var lightSurface = luminance(theme.surface) >= 0.35;
    if (lightBg !== lightSurface) return false;
    return contrast(theme.accent, theme.background) >= 3 && contrast(theme.accent, theme.surface) >= 3;
  }

  function setPreference(key, value) {
    var ap = state.appearance, wd = ap.widget, pf = state.prefs, fx = ap.effects, qc = ap.quotaColors;
    switch (key) {
      case 'sampleIntervalSeconds': ap.sampleIntervalSeconds = Number(value); return;
      case 'showMonthly': ap.showMonthly = !!value; return;
      case 'widgetLayout':
        wd.compactBall = value === 'ball';
        if (!wd.compactBall) { wd.width = value === 'narrow' ? 252 : 344; wd.showMonthly = value === 'monthly'; }
        return;
      case 'widgetShowMonthly': wd.showMonthly = !!value; return;
      case 'widgetShowReset': wd.showReset = !!value; return;
      case 'widgetShowBalances': wd.showBalances = !!value; return;
      case 'widgetOpacity': wd.opacity = Number(value); return;
      case 'widgetScale': wd.scale = Number(value); return;
      case 'recentUsage': ap.recentUsage = !!value; return;
      case 'burnEffect': ap.burnEffect = !!value; return;
      case 'effectIntensity': fx.intensity = Number(value); return;
      case 'effectSensitivity': fx.sensitivity = Number(value); return;
      case 'effectParticles': fx.particles = Number(value); return;
      case 'effectTrailMillis': fx.trailMillis = Number(value); return;
      case 'effectSpread': fx.spread = Number(value); return;
      case 'effectGravity': fx.gravity = Number(value); return;
      case 'effectStyle': fx.style = value; return;
      case 'effectColors': fx.colors = value; return;
      case 'watchAt': qc.watchAt = Number(value); return;
      case 'healthyColor': qc.healthy = value; return;
      case 'watchColor': qc.watch = value; return;
      case 'urgentColor': qc.urgent = value; return;
      case 'language': pf.language = value === 'en' ? 'en' : 'zh-CN'; return;
      case 'pinned': pf.pinned = !!value; return;
      case 'snapEnabled': pf.snapEnabled = !!value; return;
      case 'edgeAutoHide': pf.edgeAutoHide = !!value; return;
      case 'widgetInputMode': pf.widgetInputMode = value; return;
      case 'widgetKeyWake': pf.widgetKeyWake = !!value; return;
      case 'reduceMotion': pf.themeRotation.reduceMotion = value == null ? null : !!value; return;
      case 'checkUpdatesOnStartup': state.updates.checkOnStartup = !!value; return;
      case 'rotateEnabled': pf.themeRotation.enabled = !!value; return;
      case 'rotateDays': pf.themeRotation.days = Number(value); return;
      case 'rotatePresets': pf.themeRotation.included = value; return;
      case 'dashboardFooter': ap.dashboardFooter = !!value; return;
      case 'backgroundOpacity': ap.backgroundOpacity = value == null ? null : Number(value); return;
      default: throw new Error('未知的宿主偏好：' + key);
    }
  }

  /* 手动刷新：推进一次采样，让速率与冲击管线能被真实触发。 */
  function tick() {
    var step = state.appearance.sampleIntervalSeconds * 1000;
    var now = Date.parse(state.now) + step;
    state.now = iso(now);
    state.items.forEach(function (item, index) {
      if (item.status !== 'healthy') return;
      item.observedAt = state.now;
      item.windows.forEach(function (w, j) {
        if (w.pct == null) return;
        var perMinute = (index + 1) * 0.05 + j * 0.11;
        var next = Math.max(0, Math.round((w.pct - perMinute) * 10) / 10);
        var used = Math.round((w.pct - next) * 10) / 10;
        w.pct = next;
        w.remainingText = Math.round(next) + '%';
        w.usedText = Math.round(100 - next) + '%';
        w.status = next <= 0 ? 'exhausted' : next <= 10 ? 'urgent' : next <= 30 ? 'watch' : 'good';
        if (w.trend) {
          w.trend.points.push([state.now, next]);
          w.trend.recentUsed = used;
          w.trend.recentSeconds = state.appearance.sampleIntervalSeconds;
        }
      });
    });
  }

  function handle(action) {
    if (!action || typeof action.type !== 'string') return reject('无法识别的动作');
    switch (action.type) {
      case 'state':
        return Promise.resolve(JSON.parse(JSON.stringify(state)));
      case 'refresh':
        tick();
        return Promise.resolve(null);
      case 'setPreference':
        try { setPreference(action.preference.key, action.preference.value); }
        catch (error) { return reject(error.message); }
        return Promise.resolve(null);
      case 'setTheme': {
        var patch = action.patch || {};
        var next = JSON.parse(JSON.stringify(state.theme));
        ['accent', 'background', 'surface', 'density', 'valueMode', 'showCountdown', 'lowThreshold']
          .forEach(function (key) { if (patch[key] != null) next[key] = patch[key]; });
        if (!themeValid(next)) return reject('主题校验未通过：底色与面板须同亮暗，强调色对比须 ≥ 3:1');
        state.theme = next;
        state.prefs.themeRotation.active = null;
        return Promise.resolve(null);
      }
      case 'applyTheme': {
        var colors = PRESET_COLORS[action.preset];
        if (!colors) return reject('未知的外观预设：' + action.preset);
        state.theme.background = colors.background;
        state.theme.surface = colors.surface;
        state.theme.accent = colors.accent;
        state.prefs.themeRotation.active = action.preset;
        return Promise.resolve(null);
      }
      case 'rotateTheme': {
        var included = state.prefs.themeRotation.included || [];
        if (!included.length) return reject('轮换列表为空');
        var at = included.indexOf(state.prefs.themeRotation.active);
        var pick = included[(at + 1) % included.length];
        var next2 = PRESET_COLORS[pick];
        state.theme.background = next2.background;
        state.theme.surface = next2.surface;
        state.theme.accent = next2.accent;
        state.prefs.themeRotation.active = pick;
        return Promise.resolve(null);
      }
      case 'setAccountColor': {
        var rgb = action.color;
        state.items.forEach(function (item) {
          if (item.accountId !== action.accountId) return;
          item.color = rgb
            ? '#' + rgb.map(function (v) { return (v < 16 ? '0' : '') + v.toString(16); }).join('')
            : null;
        });
        return Promise.resolve(null);
      }
      case 'setDisplay': {
        var target = state.items.filter(function (item) { return item.id === action.id; })[0];
        if (!target) return reject('未知的显示项：' + action.id);
        if (action.revision !== state.displayRevision) return reject('显示顺序已变化，请重试');
        if (action.scope === 'widget') target.widget = !!action.enabled;
        else target.enabled = !!action.enabled;
        state.displayRevision += 1;
        return Promise.resolve(null);
      }
      case 'moveDisplay': {
        var from = state.items.filter(function (item) { return item.id === action.id; })[0];
        var anchor = state.items.filter(function (item) { return item.id === action.anchor; })[0];
        if (!from || !anchor) return reject('未知的显示项');
        if (action.revision !== state.displayRevision) return reject('显示顺序已变化，请重试');
        state.items = state.items.filter(function (item) { return item !== from; });
        var index = state.items.indexOf(anchor);
        state.items.splice(action.before ? index : index + 1, 0, from);
        state.displayRevision += 1;
        return Promise.resolve(null);
      }
      case 'setAccountEnabled': {
        state.accounts.forEach(function (entry) {
          if (entry.account.id === action.accountId) entry.enabled = !!action.enabled;
        });
        return Promise.resolve(null);
      }
      case 'removeAccount': {
        state.accounts = state.accounts.filter(function (a) { return a.account.id !== action.accountId; });
        state.items = state.items.filter(function (i) { return i.accountId !== action.accountId; });
        state.displayRevision += 1;
        return Promise.resolve(null);
      }
      case 'cancelAccount':
        state.accountOperation = { pending: false, approvalCode: null, notice: null };
        return Promise.resolve(null);
      case 'background':
        return Promise.resolve(null);
      case 'clearBackground':
        state.appearance.backgroundOpacity = null;
        return Promise.resolve(null);
      case 'accountEditor':
      case 'saveAccount':
      case 'browseAccount':
      case 'startConnection':
      case 'openApproval':
      case 'connectLocal':
      case 'openProviderHelp':
      case 'setDemo':
        return reject('合成数据模式不会发起连接、打开文件或保存凭据。');
      case 'showWidget':
      case 'checkRelease':
      case 'openRelease':
      case 'openProject':
      case 'themeFile':
        return reject('合成数据模式没有宿主窗口、发布页或文件对话框。');
      default:
        return reject('合成数据模式不支持动作：' + action.type);
    }
  }

  window.QM = window.QM || {};
  window.QM.fixtureTransport = {
    startup: Object.freeze({
      apiVersion: 1,
      page: 'overview',
      language: 'zh-CN',
      width: 1180,
      height: 760,
      profile: 'fixture'
    }),
    request: function (action) { return handle(action); }
  };
})();
