/* QuotaMochi · Dashboard API v1 接入层
 * 所有页面只通过这里读写；没有宿主时用 data.js 的 State 形夹具走同一条协议路径，
 * 页面代码不区分「宿主 / 夹具」，也没有第二套模拟界面。
 * 约定：写操作成功后统一刷新状态；refresh === false 时由调用方自己拉。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});

  var PREF_KEYS = {
    interval: 'sampleIntervalSeconds',
    overviewMonthly: 'showMonthly',
    widgetLayout: 'widgetLayout',
    widgetMonthly: 'widgetShowMonthly',
    showReset: 'widgetShowReset',
    showBalances: 'widgetShowBalances',
    opacity: 'widgetOpacity',
    scale: 'widgetScale',
    hatch: 'recentUsage',
    burn: 'burnEffect',
    intensity: 'effectIntensity',
    sensitivity: 'effectSensitivity',
    particles: 'effectParticles',
    trail: 'effectTrailMillis',
    spread: 'effectSpread',
    gravity: 'effectGravity',
    particleStyle: 'effectStyle',
    effectColors: 'effectColors',
    watch: 'watchAt',
    healthyColor: 'healthyColor',
    watchColor: 'watchColor',
    urgentColor: 'urgentColor',
    pin: 'pinned',
    snap: 'snapEnabled',
    fold: 'edgeAutoHide',
    inputMode: 'widgetInputMode',
    keyWake: 'widgetKeyWake',
    reduceMotion: 'reduceMotion',
    checkUpdates: 'checkUpdatesOnStartup',
    rotation: 'rotateEnabled',
    rotateDays: 'rotateDays',
    rotatePresets: 'rotatePresets',
    footer: 'dashboardFooter',
    backgroundOpacity: 'backgroundOpacity',
    language: 'language'
  };

  var INPUT_TO = { interactive: 'interactive', dodge: 'auto_dodge', hover: 'hover_reveal', through: 'pass_through' };
  var INPUT_FROM = { interactive: 'interactive', auto_dodge: 'dodge', hover_reveal: 'hover', pass_through: 'through' };
  var PRESET_TO = { paper: 'paper', graphite: 'graphite', dusk: 'dusk', jade: 'jade', contrast: 'high_contrast' };
  var PRESET_FROM = { paper: 'paper', graphite: 'graphite', dusk: 'dusk', jade: 'jade', high_contrast: 'contrast' };
  var PAGES = ['overview', 'accounts', 'settings', 'theme'];

  var client = null;
  var busy = false;
  var dirty = false;
  var timer = 0;
  var writing = 0;
  var listeners = [];

  function isHost() { return !!window.QuotaMochiHost; }

  function connect() {
    var transport = window.QuotaMochiHost || QM.fixtureTransport;
    if (!transport) {
      QM.showError(QM.tr('没有可用的 QuotaMochi 通道', 'No QuotaMochi transport available'));
      return false;
    }
    try {
      client = window.QuotaMochiApi.connect(transport);
      return true;
    } catch (error) {
      QM.showError(error.message);
      return false;
    }
  }

  function start(startup) {
    if (!startup) return;
    if (PAGES.indexOf(startup.page) >= 0) QM.S.page = startup.page;
    if (startup.language) {
      QM.S.lang = QM.normalizeLang ? QM.normalizeLang(startup.language) : String(startup.language);
    }
  }

  /* ---------- 状态 ---------- */

  function applyState(st) {
    var S = QM.S;
    var ap = st.appearance || {};
    var wd = ap.widget || {};
    var pf = st.prefs || {};
    var th = st.theme || {};
    var fx = ap.effects || {};
    var rotation = pf.themeRotation || {};
    var qc = ap.quotaColors || {};
    var s = S.settings;

    s.interval = QM.util.clamp(Math.round(Number(ap.sampleIntervalSeconds) || 60), 10, 60);
    s.overviewMonthly = !!ap.showMonthly;
    s.widgetMonthly = !!wd.showMonthly;
    s.showReset = wd.showReset !== false;
    s.showBalances = wd.showBalances !== false;
    s.opacity = QM.util.clamp(Math.round(Number(wd.opacity) || 100), 35, 100);
    var scale = Number(wd.scale);
    s.scale = (scale === 90 || scale === 100 || scale === 115) ? scale : 100;
    s.ball = !!wd.compactBall;
    s.layout = s.ball ? 'ball' : s.widgetMonthly ? 'monthly' : wd.width < 312 ? 'narrow' : 'expanded';
    s.hatch = !!ap.recentUsage;
    s.burn = !!ap.burnEffect;
    s.footer = ap.dashboardFooter !== false;
    s.backgroundOpacity = ap.backgroundOpacity == null ? null
      : QM.util.clamp(Math.round(Number(ap.backgroundOpacity)), 0, 35);
    s.backgroundRevision = Number(ap.backgroundRevision) || 0;
    s.pin = !!pf.pinned;
    s.snap = !!pf.snapEnabled;
    s.fold = !!pf.edgeAutoHide;
    s.inputMode = INPUT_FROM[pf.widgetInputMode] || 'interactive';
    s.keyWake = !!pf.widgetKeyWake;
    s.motionPref = rotation.reduceMotion === true ? 'always' : rotation.reduceMotion === false ? 'never' : 'system';
    s.checkUpdates = !!(st.updates && st.updates.checkOnStartup);
    s.rotation = !!rotation.enabled;
    s.rotateDays = rotation.days || 3;
    s.rotatePresets = (rotation.included || []).map(function (p) { return PRESET_FROM[p]; }).filter(Boolean);
    s.lang = QM.normalizeLang ? QM.normalizeLang(pf.language) : (pf.language || 'zh-CN');

    s.accent = QM.util.hexOk(th.accent) ? th.accent : null;
    s.bg = QM.util.hexOk(th.background) ? th.background : null;
    s.surface = QM.util.hexOk(th.surface) ? th.surface : null;
    s.density = th.density === 'compact' ? 'compact' : 'comfortable';
    s.valueMode = th.valueMode === 'absolute' ? 'absolute' : 'percent';
    s.countdown = th.showCountdown !== false;
    s.urgent = QM.util.clamp(Math.round(Number(th.lowThreshold) || 10), 5, 50);

    s.watch = QM.util.clamp(Math.round(Number(qc.watchAt) || 30), 5, 99);
    s.healthyColor = qc.healthy || null;
    s.watchColor = qc.watch || null;
    s.urgentColor = qc.urgent || null;

    s.intensity = QM.util.clamp(Math.round(Number(fx.intensity == null ? 100 : fx.intensity)), 0, 150);
    s.sensitivity = QM.util.clamp(Math.round(Number(fx.sensitivity) || 100), 25, 300);
    s.particles = QM.util.clamp(Math.round(Number(fx.particles == null ? 24 : fx.particles)), 0, 24);
    s.trail = QM.util.clamp(Math.round(Number(fx.trailMillis) || 680), 150, 1200);
    s.spread = QM.util.clamp(Math.round(Number(fx.spread) || 100), 30, 160);
    s.gravity = QM.util.clamp(Math.round(Number(fx.gravity) || 100), 0, 180);
    s.particleStyle = fx.style || 'sparks';
    s.effectColors = fx.colors || null;

    s.preset = PRESET_FROM[rotation.active] || null;

    S.lang = s.lang;
    S.monthly = s.overviewMonthly;
    S.revision = Number(st.displayRevision) || 0;
    S.profile = st.profile || 'local';
    S.synthetic = !!st.synthetic;
    S.hostData = st;
    S.now = Date.parse(st.now);
    S.items = st.items;
    S.view = window.QuotaMochiApi.rows(st.items, S.now);
    S.creditPools = Array.isArray(st.creditPools) ? st.creditPools : [];
    S.openaiGrant = st.openaiGrant || null;
    S.openaiSync = st.openaiSync || null;
    S.accounts = st.accounts || [];
    S.providers = st.providers || [];
    S.updates = st.updates || null;
    var uStatus = S.updates && S.updates.status;
    if (uStatus) {
      if (uStatus.kind === 'available' || uStatus.kind === 'verifying' ||
        uStatus.kind === 'ready' || uStatus.kind === 'installing') {
        if (uStatus.value) S.updateTag = String(uStatus.value);
      } else if (uStatus.kind === 'downloading') {
        if (uStatus.value && uStatus.value.tag) S.updateTag = String(uStatus.value.tag);
      } else if (uStatus.kind === 'idle' || uStatus.kind === 'current' || uStatus.kind === 'checking') {
        S.updateTag = null;
      }
    }
    S.operation = st.accountOperation || null;
    S.connected = true;
    S.connectionError = null;
    S.load = { state: 'ok', errors: [], count: S.view.length };
    if (QM.accountEditor) QM.accountEditor.onState(st.accountOperation);
    if (QM.pages && QM.pages.renderTopbar) QM.pages.renderTopbar();
    QM.ingest();
    for (var i = 0; i < listeners.length; i++) listeners[i](st);
  }

  function fetchState() {
    if (!client) return Promise.resolve(null);
    if (busy) { dirty = true; return Promise.resolve(null); }
    busy = true;
    dirty = false;
    return client.request({ type: 'state' }).then(function (st) {
      applyState(st);
      return st;
    }).catch(function (error) {
      QM.S.connectionError = error.message;
      QM.S.connected = false;
      return null;
    }).finally(function () {
      busy = false;
      if (dirty) fetchState();
      else schedule();
      /* 后台轮询用 renderBackground：拖拽 / 按下期间不重绘。 */
      if (QM.renderBackground) QM.renderBackground();
      else QM.render();
    });
  }

  function schedule() {
    clearTimeout(timer);
    var S = QM.S;
    var op = S.operation;
    var updates = S.updates;
    var uKind = updates && updates.status && updates.status.kind;
    var briskUpdate = uKind === 'downloading' || uKind === 'verifying' || uKind === 'installing';
    var poolPending = (S.creditPools || []).some(function (p) { return !!(p && p.pending); });
    var active = poolPending || (S.openaiSync && S.openaiSync.pending) ||
      (op && op.pending) || uKind === 'checking';
    var delay = briskUpdate ? 300 : active ? 1000 : 10000;
    timer = setTimeout(function () {
      if (document.visibilityState === 'visible') fetchState();
      else schedule();
    }, delay);
  }

  /* ---------- 写入 ---------- */

  function send(action, refresh) {
    if (!client) return Promise.reject(new Error('No main-window connection'));
    writing += 1;
    QM.S.commandError = null;
    return client.request(action).catch(function (error) {
      QM.S.commandError = error.message;
      throw error;
    }).finally(function () {
      writing -= 1;
      if (refresh !== false) fetchState();
    });
  }

  function command(action, refresh) {
    return send(action, refresh).catch(function () { return null; });
  }

  /** 写入类动作：成功 true，失败 false（错误文本在 QM.S.commandError）。 */
  function attempt(action) {
    return send(action).then(function () { return true; }, function () { return false; });
  }

  /** 把本地设置键写成宿主偏好；未知键不发送（不发明宿主没有的键）。 */
  function writeSetting(key, value) {
    var hostKey = PREF_KEYS[key];
    if (!hostKey) return Promise.resolve(false);
    var v = value;
    if (key === 'inputMode') v = INPUT_TO[value] || 'interactive';
    else if (key === 'language') v = QM.normalizeLang ? QM.normalizeLang(value) : String(value || 'zh-CN');
    else if (key === 'rotatePresets') v = (value || []).map(function (p) { return PRESET_TO[p]; }).filter(Boolean);
    else if (key === 'reduceMotion') v = value === 'always' ? true : value === 'never' ? false : null;
    return attempt({ type: 'setPreference', preference: { key: hostKey, value: v } });
  }

  function writeTheme(patch) {
    return attempt({ type: 'setTheme', patch: patch });
  }

  function applyPreset(id) {
    if (!PRESET_TO[id]) return Promise.resolve(false);
    return attempt({ type: 'applyTheme', preset: PRESET_TO[id] });
  }

  function rotateTheme() {
    return attempt({ type: 'rotateTheme' });
  }

  function setAccountColor(accountId, rgb) {
    return attempt({ type: 'setAccountColor', accountId: accountId, color: rgb || null });
  }

  function setDisplay(id, scope, enabled) {
    return attempt({
      type: 'setDisplay', id: String(id), scope: scope === 'widget' ? 'widget' : 'global',
      enabled: !!enabled, revision: QM.S.revision || 0
    });
  }

  function moveDisplay(id, anchor, before) {
    return attempt({
      type: 'moveDisplay', id: String(id), anchor: String(anchor),
      before: !!before, revision: QM.S.revision || 0
    });
  }

  function moveAccount(accountId, anchorAccountId, before) {
    return attempt({
      type: 'moveAccount',
      accountId: String(accountId),
      anchorAccountId: String(anchorAccountId),
      before: !!before,
      revision: QM.S.revision || 0
    });
  }

  function refresh(accountId) {
    return command({ type: 'refresh', accountId: accountId == null ? null : String(accountId) });
  }

  function showWidget(ball, dismissGuide) {
    return command({ type: 'showWidget', ball: ball == null ? null : !!ball, dismissGuide: !!dismissGuide });
  }

  function checkRelease() { return command({ type: 'checkRelease' }); }

  function downloadUpdate() { return attempt({ type: 'downloadUpdate' }); }

  function cancelUpdate() { return attempt({ type: 'cancelUpdate' }); }

  function installUpdate() { return attempt({ type: 'installUpdate' }); }

  function openRelease() { return command({ type: 'openRelease' }); }

  function openProject() { return command({ type: 'openProject' }); }

  function openDataDir() {
    return send({ type: 'openDataDir' }, false)
      .then(function () { return true; }, function () { return false; });
  }

  function themeFile(asset, exportFile) {
    return command({ type: 'themeFile', asset: asset, export: !!exportFile });
  }

  function clearBackground() { return command({ type: 'clearBackground' }); }

  function background() {
    if (!client) return Promise.resolve(null);
    return client.request({ type: 'background' }).catch(function () { return null; });
  }

  /* ---------- 积分池（Credit Pools） ---------- */

  function syncCreditPool(poolId, interactive) {
    return attempt({
      type: 'syncCreditPool',
      poolId: String(poolId),
      interactive: !!interactive
    });
  }

  function cancelCreditPoolSync(poolId) {
    return attempt({
      type: 'cancelCreditPoolSync',
      poolId: String(poolId)
    });
  }

  function configureCreditPool(poolId, enabled, widget) {
    return attempt({
      type: 'configureCreditPool',
      poolId: String(poolId),
      enabled: !!enabled,
      widget: !!widget
    });
  }

  function saveManualCreditPool(payload) {
    var p = payload || {};
    var action = {
      type: 'saveManualCreditPool',
      poolId: String(p.poolId || ''),
      clear: !!p.clear
    };
    if (p.totalMinor != null) action.totalMinor = Math.round(Number(p.totalMinor));
    if (p.remainingMinor != null) action.remainingMinor = Math.round(Number(p.remainingMinor));
    if (Array.isArray(p.lots) && p.lots.length) {
      action.lots = p.lots.map(function (lot) {
        var item = { remainingMinor: Math.round(Number(lot.remainingMinor)) };
        if (lot.lotId) item.lotId = String(lot.lotId);
        if (lot.source) item.source = String(lot.source);
        if (lot.scope) item.scope = String(lot.scope);
        if (lot.totalMinor != null) item.totalMinor = Math.round(Number(lot.totalMinor));
        if (lot.receivedOn) item.receivedOn = String(lot.receivedOn);
        if (lot.expiresOn) item.expiresOn = String(lot.expiresOn);
        if (lot.expiresAt) item.expiresAt = String(lot.expiresAt);
        if (lot.perpetual) item.perpetual = true;
        return item;
      });
    }
    return attempt(action);
  }

  function disconnectCreditPool(poolId, clearRecord) {
    return attempt({
      type: 'disconnectCreditPool',
      poolId: String(poolId),
      clearRecord: clearRecord !== false
    });
  }

  function openProviderHelp(provider) {
    return send({ type: 'openProviderHelp', provider: String(provider) }, false)
      .then(function () { return true; }, function () { return false; });
  }

  /* 兼容旧 OpenAI 赠金快捷别名 */
  function syncOpenaiGrant(interactive) {
    return syncCreditPool('openai-credits', interactive);
  }

  function configureOpenaiGrant(enabled, widget) {
    return configureCreditPool('openai-credits', enabled, widget);
  }

  function saveOpenaiGrant(totalCents, remainingCents) {
    return attempt({
      type: 'saveOpenaiGrant',
      totalCents: Math.round(Number(totalCents)),
      remainingCents: remainingCents == null ? null : Math.round(Number(remainingCents))
    });
  }

  function onState(fn) { listeners.push(fn); }

  QM.api = {
    isHost: isHost,
    connect: connect,
    start: start,
    fetchState: fetchState,
    schedule: schedule,
    send: send,
    command: command,
    attempt: attempt,
    writeSetting: writeSetting,
    writeTheme: writeTheme,
    applyPreset: applyPreset,
    rotateTheme: rotateTheme,
    setAccountColor: setAccountColor,
    setDisplay: setDisplay,
    moveDisplay: moveDisplay,
    moveAccount: moveAccount,
    refresh: refresh,
    showWidget: showWidget,
    checkRelease: checkRelease,
    downloadUpdate: downloadUpdate,
    cancelUpdate: cancelUpdate,
    installUpdate: installUpdate,
    openRelease: openRelease,
    openProject: openProject,
    openDataDir: openDataDir,
    themeFile: themeFile,
    clearBackground: clearBackground,
    background: background,
    syncCreditPool: syncCreditPool,
    cancelCreditPoolSync: cancelCreditPoolSync,
    configureCreditPool: configureCreditPool,
    saveManualCreditPool: saveManualCreditPool,
    disconnectCreditPool: disconnectCreditPool,
    openProviderHelp: openProviderHelp,
    syncOpenaiGrant: syncOpenaiGrant,
    configureOpenaiGrant: configureOpenaiGrant,
    saveOpenaiGrant: saveOpenaiGrant,
    onState: onState,
    status: function () { return { busy: busy, writing: writing, host: isHost() }; },
    PREF_KEYS: PREF_KEYS,
    PRESET_TO: PRESET_TO,
    PRESET_FROM: PRESET_FROM,
    INPUT_TO: INPUT_TO,
    INPUT_FROM: INPUT_FROM,
    PAGES: PAGES
  };
})();
