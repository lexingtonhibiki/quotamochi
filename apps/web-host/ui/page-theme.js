/* QuotaMochi · 主题页
 * 左：宿主外观预设、颜色、账号色、阈值、效果、轮换、主题文件与背景。
 * 右：常驻粘性悬浮窗五态复刻 + 自定义预览背景 + 实时不透明度 + 试播。
 * 宿主的 5 个外观预设与设计稿的 4 种材质不是一一对应：材质形状由预设确定性派生（QM.MATERIAL_OF）。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var U = QM.util, F = QM.format;

  var PRESETS = [
    { id: 'paper', bg: '#F6F4EF', surface: '#FFFFFF', accent: '#0F7B6C', hostPreset: true },
    { id: 'terracotta', bg: '#F7F1EB', surface: '#FFFBF7', accent: '#C25E3A', hostPreset: false },
    { id: 'graphite', bg: '#13171F', surface: '#1D232F', accent: '#7FA8D9', hostPreset: true },
    { id: 'dusk', bg: '#191526', surface: '#241D36', accent: '#CCAEFF', hostPreset: true },
    { id: 'jade', bg: '#0B1A16', surface: '#122922', accent: '#34D89A', hostPreset: true },
    { id: 'contrast', bg: '#000000', surface: '#0C0C0C', accent: '#3DE0CC', hostPreset: true }
  ];
  var ROTATE_PRESETS = PRESETS.filter(function (p) { return p.hostPreset; });
  var MATERIAL_LABEL = { porcelain: 'theme.mat.porcelain', telemetry: 'theme.mat.telemetry', mochi: 'theme.mat.mochi', swiss: 'theme.mat.swiss' };
  var PARTICLES = ['trail', 'sparks', 'embers', 'pixels'];
  var PARTICLE_LABEL = { trail: 'theme.particle.trail', sparks: 'theme.particle.spark', embers: 'theme.particle.chip', pixels: 'theme.particle.pixel' };
  var ROTATE_DAYS = [1, 3, 7, 14];
  var SHAPES = QM.preview.SHAPES;
  var SHAPE_LABEL = {
    narrow: 'theme.preview.narrow', expanded: 'theme.preview.expanded', monthly: 'theme.preview.monthly',
    ball: 'theme.preview.ball', handle: 'theme.preview.handle'
  };
  var AUDITIONS = ['rest', 'light', 'fast', 'extreme', 'recover', 'zero'];

  var BACKDROPS = ['checker', 'desktop-light', 'desktop-dark', 'wallpaper', 'custom'];
  var BACKDROP_STORAGE_KEY = 'quotamochi.theme.backdrop.v1';
  var BACKDROP_MANUAL_KEY = 'quotamochi.theme.backdropManual.v1';
  var BACKDROP_IMG_KEY = 'quotamochi.theme.backdropImg.v1';
  var DATA_IMG_RE = /^data:image\/(?:png|jpeg|webp);base64,[A-Za-z0-9+/=]+$/;
  var MAX_BACKDROP_DIM = 960;
  var MAX_BACKDROP_CHARS = 524288;
  var MAX_UPLOAD_BYTES = 15 * 1024 * 1024;

  var backdropState = { loaded: false, mode: 'checker', manual: false, customImg: null };
  var bgCache = { rev: -1, uri: null, pending: false };

  function t(key, vars) { return QM.t(key, vars); }

  function eqHex(a, b) {
    return !!a && !!b && String(a).toLowerCase() === String(b).toLowerCase();
  }

  function isTerracottaActive(s) {
    var tc = QM.TERRACOTTA_THEME || { accent: '#C25E3A', background: '#F7F1EB', surface: '#FFFBF7' };
    return !s.preset && eqHex(s.accent, tc.accent) && eqHex(s.bg, tc.background) && eqHex(s.surface, tc.surface);
  }

  function presetLabel(id) {
    return id === 'terracotta' ? t('theme.preset.terracotta') : t('preset.' + id);
  }

  function tk(key, zh, en) {
    return QM.i18nHas && QM.i18nHas(key) ? QM.t(key) : QM.tr(zh, en);
  }

  function storageGet(key) {
    try { return typeof localStorage !== 'undefined' ? localStorage.getItem(key) : null; }
    catch (_) { return null; }
  }

  function storageSet(key, val) {
    try {
      if (typeof localStorage === 'undefined') return false;
      if (val == null) localStorage.removeItem(key);
      else localStorage.setItem(key, val);
      return true;
    } catch (_) { return false; }
  }

  function validDataImg(uri) {
    return typeof uri === 'string' && uri.length <= MAX_BACKDROP_CHARS + 64 && DATA_IMG_RE.test(uri);
  }

  function ensureBackdropLoaded() {
    if (backdropState.loaded) return;
    backdropState.loaded = true;
    var savedMode = storageGet(BACKDROP_STORAGE_KEY);
    var savedManual = storageGet(BACKDROP_MANUAL_KEY);
    var savedImg = storageGet(BACKDROP_IMG_KEY);
    if (validDataImg(savedImg)) backdropState.customImg = savedImg;
    backdropState.manual = savedManual === '1';
    if (savedMode && BACKDROPS.indexOf(savedMode) >= 0 && backdropState.manual) {
      backdropState.mode = (savedMode === 'custom' && !backdropState.customImg) ? 'checker' : savedMode;
    } else if (QM.S && QM.S.previewBackdrop && BACKDROPS.indexOf(QM.S.previewBackdrop) >= 0 && backdropState.manual) {
      backdropState.mode = QM.S.previewBackdrop;
    } else {
      backdropState.mode = (QM.S && QM.S.mode === 'dark') ? 'desktop-dark' : 'checker';
    }
    if (QM.S) {
      QM.S.previewBackdrop = backdropState.mode;
      QM.S.previewBackdropImg = backdropState.customImg;
    }
  }

  function effectiveBackdropMode() {
    ensureBackdropLoaded();
    if (!backdropState.manual) {
      backdropState.mode = (QM.S && QM.S.mode === 'dark') ? 'desktop-dark' : 'checker';
      if (QM.S) QM.S.previewBackdrop = backdropState.mode;
    }
    if (backdropState.mode === 'custom' && !validDataImg(backdropState.customImg)) return 'checker';
    return backdropState.mode;
  }

  function setBackdropMode(mode, isManual) {
    if (BACKDROPS.indexOf(mode) < 0) return;
    backdropState.mode = mode;
    if (isManual) {
      backdropState.manual = true;
      storageSet(BACKDROP_MANUAL_KEY, '1');
    }
    if (QM.S) QM.S.previewBackdrop = mode;
    storageSet(BACKDROP_STORAGE_KEY, mode);
  }

  function setCustomBackdropImg(uri) {
    if (uri && !validDataImg(uri)) return false;
    backdropState.customImg = uri || null;
    if (QM.S) QM.S.previewBackdropImg = backdropState.customImg;
    if (!uri) {
      storageSet(BACKDROP_IMG_KEY, null);
      backdropState.manual = false;
      storageSet(BACKDROP_MANUAL_KEY, null);
      if (backdropState.mode === 'custom') setBackdropMode((QM.S && QM.S.mode === 'dark') ? 'desktop-dark' : 'checker', false);
      return true;
    }
    var saved = storageSet(BACKDROP_IMG_KEY, uri);
    setBackdropMode('custom', true);
    return saved;
  }

  function applyStageBackdrop(stage) {
    if (!stage) return;
    var mode = effectiveBackdropMode();
    stage.setAttribute('data-backdrop', mode);
    if (mode === 'custom' && backdropState.customImg) {
      stage.style.setProperty('--stage-bg-img', 'url("' + backdropState.customImg + '")');
    } else {
      stage.style.removeProperty('--stage-bg-img');
    }
  }

  function currentBgRevision() {
    var s = QM.S && QM.S.settings;
    if (s && s.backgroundRevision != null) return Number(s.backgroundRevision) || 0;
    var ap = QM.S && QM.S.hostData && QM.S.hostData.appearance;
    return ap && ap.backgroundRevision != null ? (Number(ap.backgroundRevision) || 0) : 0;
  }

  function patchReplicaBgLayer(el) {
    if (!el) return;
    var stage = el.querySelector('#replica-stage');
    if (!stage) return;
    var replica = stage.querySelector('.replica');
    if (!replica) return;
    var shape = replica.getAttribute('data-shape');
    var existing = replica.querySelector('.replica-bg-layer');
    var s = QM.S && QM.S.settings;
    var uri = QM.S && QM.S.widgetBgDataUri;
    if (shape === 'ball' || shape === 'handle' || !s || s.backgroundOpacity == null ||
      typeof uri !== 'string' || !DATA_IMG_RE.test(uri)) {
      if (existing) existing.remove();
      return;
    }
    var alpha = (U.clamp(Number(s.backgroundOpacity), 0, 35) / 100).toFixed(2);
    if (!existing) {
      existing = document.createElement('div');
      existing.className = 'replica-bg-layer';
      existing.setAttribute('aria-hidden', 'true');
      replica.insertBefore(existing, replica.firstChild);
    }
    existing.style.backgroundImage = 'url("' + uri + '")';
    existing.style.opacity = alpha;
  }

  function syncWidgetBackground(el) {
    var s = QM.S && QM.S.settings;
    if (!s || s.backgroundOpacity == null) {
      bgCache.rev = -1;
      bgCache.uri = null;
      if (QM.S) QM.S.widgetBgDataUri = null;
      patchReplicaBgLayer(el);
      return;
    }
    var rev = currentBgRevision();
    if (bgCache.rev === rev && bgCache.uri) {
      QM.S.widgetBgDataUri = bgCache.uri;
      patchReplicaBgLayer(el);
      return;
    }
    if (bgCache.pending || !QM.api || !QM.api.background) return;
    bgCache.pending = true;
    var reqRev = rev;
    QM.api.background().then(function (uri) {
      bgCache.pending = false;
      var ok = typeof uri === 'string' && DATA_IMG_RE.test(uri);
      bgCache.rev = reqRev;
      bgCache.uri = ok ? uri : null;
      QM.S.widgetBgDataUri = bgCache.uri;
      if (QM.S.page === 'theme') {
        var page = document.getElementById('page-theme');
        if (page) patchReplicaBgLayer(page);
      }
    }, function () {
      bgCache.pending = false;
    });
  }

  function backdropLabel(id) {
    if (id === 'checker') return tk('theme.backdrop.checker', '棋盘格', 'Grid');
    if (id === 'desktop-light') return tk('theme.backdrop.desktopLight', '浅色桌面', 'Light');
    if (id === 'desktop-dark') return tk('theme.backdrop.desktopDark', '深色 IDE', 'Dark IDE');
    if (id === 'wallpaper') return tk('theme.backdrop.wallpaper', '渐变壁纸', 'Aurora');
    return tk('theme.backdrop.custom', '自定义图', 'Custom');
  }

  function encodeBackdropCanvas(img, preferPng) {
    var w = img.naturalWidth || img.width || 0;
    var h = img.naturalHeight || img.height || 0;
    if (!w || !h) return null;
    var scale = Math.min(1, MAX_BACKDROP_DIM / Math.max(w, h));
    var outW = Math.max(1, Math.round(w * scale));
    var outH = Math.max(1, Math.round(h * scale));
    var canvas = document.createElement('canvas');
    var ctx = canvas.getContext && canvas.getContext('2d');
    if (!ctx) return null;

    function drawAt(tw, th, mime, quality) {
      canvas.width = tw;
      canvas.height = th;
      ctx.clearRect(0, 0, tw, th);
      ctx.drawImage(img, 0, 0, tw, th);
      try { return quality != null ? canvas.toDataURL(mime, quality) : canvas.toDataURL(mime); }
      catch (_) { return null; }
    }

    if (preferPng) {
      var png = drawAt(outW, outH, 'image/png');
      if (png && png.length <= MAX_BACKDROP_CHARS && DATA_IMG_RE.test(png)) return png;
    }
    var qualities = [0.82, 0.72, 0.60];
    for (var i = 0; i < qualities.length; i++) {
      var jpg = drawAt(outW, outH, 'image/jpeg', qualities[i]);
      if (jpg && jpg.length <= MAX_BACKDROP_CHARS && DATA_IMG_RE.test(jpg)) return jpg;
    }
    var smallerW = Math.max(1, Math.round(outW * 0.72));
    var smallerH = Math.max(1, Math.round(outH * 0.72));
    var compact = drawAt(smallerW, smallerH, 'image/jpeg', 0.68);
    return (compact && compact.length <= MAX_BACKDROP_CHARS && DATA_IMG_RE.test(compact)) ? compact : null;
  }

  function processBackdropFile(file, pageEl) {
    if (!file) return;
    var type = String(file.type || '').toLowerCase();
    var okType = type === 'image/png' || type === 'image/jpeg' || type === 'image/webp' ||
      /\.(png|jpe?g|webp)$/i.test(file.name || '');
    if (!okType) {
      QM.toast({ text: tk('theme.backdrop.badFile', '请选择 PNG / JPG / WebP 图片', 'Choose a PNG, JPG, or WebP image'), kind: 'error' });
      return;
    }
    if (file.size > MAX_UPLOAD_BYTES) {
      QM.toast({ text: tk('theme.backdrop.tooLarge', '图片过大，无法保存到本地预览', 'Image is too large to save for preview'), kind: 'error' });
      return;
    }
    if (typeof FileReader === 'undefined' || typeof Image === 'undefined') return;
    var reader = new FileReader();
    reader.onload = function () {
      var raw = typeof reader.result === 'string' ? reader.result : '';
      if (!DATA_IMG_RE.test(raw)) {
        QM.toast({ text: tk('theme.backdrop.badFile', '请选择 PNG / JPG / WebP 图片', 'Choose a PNG, JPG, or WebP image'), kind: 'error' });
        return;
      }
      var img = new Image();
      img.onload = function () {
        var encoded = encodeBackdropCanvas(img, type === 'image/png');
        if (!encoded) {
          QM.toast({ text: tk('theme.backdrop.tooLarge', '图片过大，无法保存到本地预览', 'Image is too large to save for preview'), kind: 'error' });
          return;
        }
        var saved = setCustomBackdropImg(encoded);
        if (!saved) {
          QM.toast({ text: tk('theme.backdrop.tooLarge', '图片过大，无法保存到本地预览', 'Image is too large to save for preview') });
        }
        if (QM.S.page === 'theme' && pageEl) render(pageEl);
      };
      img.onerror = function () {
        QM.toast({ text: tk('theme.backdrop.badFile', '请选择 PNG / JPG / WebP 图片', 'Choose a PNG, JPG, or WebP image'), kind: 'error' });
      };
      img.src = raw;
    };
    reader.readAsDataURL(file);
  }

  function field(label, hint, control) {
    return '<div class="field"><div><div class="field-label">' + U.esc(label) + '</div>' +
      (hint ? '<div class="field-hint">' + U.esc(hint) + '</div>' : '') + '</div>' +
      '<div class="field-ctl">' + control + '</div></div>';
  }

  function switchHtml(key, on, label) {
    return '<button type="button" class="switch" role="switch" data-theme-switch="' + U.esc(key) + '"' +
      ' aria-checked="' + (on ? 'true' : 'false') + '" aria-label="' + U.esc(label) + '"></button>';
  }

  function segHtml(attr, options, current, labelOf) {
    return '<div class="seg" role="group">' +
      options.map(function (option) {
        return '<button type="button" ' + attr + '="' + U.esc(option) + '" aria-pressed="' +
          (option === current ? 'true' : 'false') + '">' + U.esc(labelOf(option)) + '</button>';
      }).join('') + '</div>';
  }

  function sliderHtml(key, min, max, step, value, out) {
    return '<div class="slider-row"><input type="range" data-theme-range="' + U.esc(key) + '" min="' + min +
      '" max="' + max + '" step="' + step + '" value="' + value + '" aria-label="' + U.esc(t('theme.' + key)) + '">' +
      '<span class="out num" data-theme-out="' + U.esc(key) + '">' + U.esc(out) + '</span></div>';
  }

  function colorRow(key, label, value) {
    return '<div class="field"><div><div class="field-label">' + U.esc(label) + '</div></div>' +
      '<div class="field-ctl">' +
      '<input type="color" class="input-swatch" data-theme-color="' + U.esc(key) + '" value="' + U.esc(value || '#000000') + '"' +
      ' aria-label="' + U.esc(label) + '">' +
      '<input type="text" class="input" style="width:96px" data-theme-hex="' + U.esc(key) + '" value="' +
      U.esc(value || '') + '" spellcheck="false" aria-label="' + U.esc(t('theme.hex')) + '">' +
      '</div></div>';
  }

  /* ---------- 区块 ---------- */

  function presetsHtml() {
    var s = QM.S.settings;
    var activePreset = s.preset || (isTerracottaActive(s) ? 'terracotta' : null);
    return '<section class="card" aria-label="' + U.esc(t('theme.material')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('theme.material')) + '</h2>' +
      '<span class="spacer"></span><span class="note">' + U.esc(t(MATERIAL_LABEL[QM.S.material] || 'theme.mat.porcelain')) + '</span></div>' +
      '<div class="preset-grid">' + PRESETS.map(function (preset) {
        var material = QM.MATERIAL_OF[preset.id];
        return '<button type="button" class="preset" data-preset="' + preset.id + '" aria-pressed="' +
          (activePreset === preset.id ? 'true' : 'false') + '">' +
          '<span class="preset-thumb" style="--thumb-accent:' + preset.accent + '">' +
          '<span style="background:' + preset.bg + '"></span><span style="background:' + preset.surface + '"></span></span>' +
          '<span class="preset-name">' + U.esc(presetLabel(preset.id)) + '</span>' +
          '<span class="note">' + U.esc(t(MATERIAL_LABEL[material] || 'theme.mat.porcelain')) + '</span></button>';
      }).join('') + '</div></section>';
  }

  function appearanceHtml() {
    var s = QM.S.settings;
    var accent = s.accent || '#2F55E4';
    var bg = s.bg || '#F4F3EF';
    var surface = s.surface || '#FBFAF7';
    var onBg = U.contrast(accent, bg);
    var onSurface = U.contrast(accent, surface);
    var ok = onBg >= 3 && onSurface >= 3;
    return '<section class="card" aria-label="' + U.esc(t('theme.appearance')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('theme.appearance')) + '</h2></div>' +
      colorRow('accent', t('theme.accent'), accent) +
      colorRow('background', t('theme.bg'), bg) +
      colorRow('surface', t('theme.surface'), surface) +
      /* 对比度读数是标记，不是普通提示：放进显式的 HTML 槽位，逐项转义。 */
      field(t('theme.contrast'), null,
        '<span class="readout">' + U.esc(t('theme.bg')) + ' <span class="' + (onBg >= 3 ? 'ok' : 'bad') + '">' +
        onBg.toFixed(2) + '</span> · ' + U.esc(t('theme.surface')) + ' <span class="' +
        (onSurface >= 3 ? 'ok' : 'bad') + '">' + onSurface.toFixed(2) + '</span>' +
        (ok ? '' : ' · ' + U.esc(QM.tr('低于 3:1，宿主会拒绝保存', 'Below 3:1; the host will reject the save'))) + '</span>') +
      field(t('theme.density'), null, segHtml('data-theme-density', ['comfortable', 'compact'], s.density,
        function (v) { return t('theme.density.' + v); })) +
      field(t('theme.values'), null, segHtml('data-theme-values', ['percent', 'absolute'], s.valueMode,
        function (v) { return t('theme.values.' + v); })) +
      field(t('theme.countdown'), null, switchHtml('countdown', s.countdown, t('theme.countdown'))) +
      '</section>';
  }

  function accountColorsHtml() {
    var accounts = QM.S.accounts || [];
    if (!accounts.length) return '';
    var rows = accounts.map(function (entry) {
      var id = entry.account.id;
      var row = (QM.view || []).filter(function (r) { return r.accountId === id; })[0];
      var current = row && row.color ? row.color : '';
      var pair = current ? QM.color.derivePair(current) : null;
      var near = current ? QM.color.nearStatus(current) : false;
      var cur = (current || '').toLowerCase();
      var swatches = QM.PALETTE.map(function (item) {
        var hex = QM.S.mode === 'dark' ? item.dark : item.light;
        var checked = !!cur && (
          cur === hex.toLowerCase() ||
          cur === item.light.toLowerCase() ||
          cur === item.dark.toLowerCase() ||
          (pair && (pair.light.toLowerCase() === item.light.toLowerCase() || pair.dark.toLowerCase() === item.dark.toLowerCase()))
        );
        var title = (QM.isZh && QM.isZh(QM.S.lang)) ? (item.zh || item.id) : (item.en || item.id);
        return '<button type="button" class="swatch" role="radio" aria-checked="' + (checked ? 'true' : 'false') +
          '" data-acct-pick="' + U.esc(id) + '" data-hex="' + U.esc(hex) + '" title="' + U.esc(title) +
          '" aria-label="' + U.esc(title) + '" style="background:' + U.esc(hex) + '"></button>';
      }).join('');
      var readout = pair
        ? '<span class="readout">' + U.esc(t('theme.readLight')) + ' <span style="color:' + U.esc(pair.light) + '">■</span> ' +
          U.esc(t('theme.readDark')) + ' <span style="color:' + U.esc(pair.dark) + '">■</span>' +
          (near ? ' · ' + U.esc(t('theme.stateNear')) : '') + '</span>'
        : '<span class="readout">' + U.esc(t('common.none')) + '</span>';
      return '<div class="acct-color-row"><span><b>' + U.esc(entry.account.alias) + '</b></span>' +
        '<span class="swatch-row" role="radiogroup" aria-label="' + U.esc(t('theme.acctColors')) + '">' +
        swatches + '<input type="text" class="input" style="width:92px" data-acct-hex="' + U.esc(id) + '"' +
        ' value="' + U.esc(current) + '" placeholder="#RRGGBB" spellcheck="false" aria-label="' +
        U.esc(t('theme.hex')) + '"></span>' + readout + '</div>';
    }).join('');
    return '<section class="card" aria-label="' + U.esc(t('theme.acctColors')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('theme.acctColors')) + '</h2></div>' +
      '<p class="note">' + U.esc(t('theme.acctHint')) + '</p>' + rows + '</section>';
  }

  function thresholdsHtml() {
    var s = QM.S.settings;
    return '<section class="card" aria-label="' + U.esc(t('theme.thresholds')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('theme.thresholds')) + '</h2></div>' +
      field(t('theme.watch'), t('theme.thresholdHint'),
        sliderHtml('watch', 5, 99, 1, s.watch, s.watch + '%')) +
      field(t('theme.urgent'), null, sliderHtml('urgent', 5, 50, 1, s.urgent, s.urgent + '%')) +
      '</section>';
  }

  function effectsHtml() {
    var s = QM.S.settings;
    return '<section class="card" aria-label="' + U.esc(t('theme.effects')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('theme.effects')) + '</h2></div>' +
      field(t('theme.intensity'), t('theme.intensityHint'),
        sliderHtml('intensity', 0, 150, 5, s.intensity, s.intensity + '%')) +
      field(t('theme.sensitivity'), null,
        sliderHtml('sensitivity', 25, 300, 5, s.sensitivity, s.sensitivity + '%')) +
      field(t('theme.particle'), null, stylePicker()) +
      '</section>';
  }

  function rotationHtml() {
    var s = QM.S.settings;
    var included = s.rotatePresets || [];
    var checks = ROTATE_PRESETS.map(function (preset) {
      var on = included.indexOf(preset.id) >= 0;
      return '<button type="button" class="btn btn-sm' + (on ? ' btn-primary' : '') + '" data-rotate-include="' +
        preset.id + '" aria-pressed="' + (on ? 'true' : 'false') + '">' + U.esc(presetLabel(preset.id)) + '</button>';
    }).join('');
    return '<section class="card" aria-label="' + U.esc(t('theme.rotation')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('theme.rotation')) + '</h2></div>' +
      field(t('theme.rotate'), t('theme.rotateHint'), switchHtml('rotation', s.rotation, t('theme.rotate'))) +
      field(t('theme.rotateEvery'), null, segHtml('data-rotate-days', ROTATE_DAYS.map(String), String(s.rotateDays),
        function (v) { return v + ' ' + QM.tr('天', 'd'); })) +
      field(t('theme.rotateInclude'), null, '<span class="audition-bar">' + checks + '</span>') +
      '<div class="editor-actions"><button type="button" class="btn btn-sm" data-action="rotateNow">' +
      U.esc(t('theme.rotateNow')) + '</button></div></section>';
  }

  function filesHtml() {
    var s = QM.S.settings;
    var hasBg = s.backgroundOpacity != null;
    return '<section class="card" aria-label="' + U.esc(t('theme.files')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('theme.files')) + '</h2></div>' +
      '<div class="editor-actions">' +
      '<button type="button" class="btn btn-sm" data-file="theme:0">' + U.esc(t('theme.importTheme')) + '</button>' +
      '<button type="button" class="btn btn-sm" data-file="theme:1">' + U.esc(t('theme.exportTheme')) + '</button>' +
      '<button type="button" class="btn btn-sm" data-file="effects:0">' + U.esc(t('theme.importEffects')) + '</button>' +
      '<button type="button" class="btn btn-sm" data-file="effects:1">' + U.esc(t('theme.exportEffects')) + '</button>' +
      '<button type="button" class="btn btn-sm" data-file="layout:0">' + U.esc(t('theme.importLayout')) + '</button>' +
      '</div>' +
      field(hasBg ? t('theme.changeBg') : t('theme.chooseBg'), null,
        '<span class="field-ctl"><button type="button" class="btn btn-sm" data-file="background:0">' +
        U.esc(hasBg ? t('theme.changeBg') : t('theme.chooseBg')) + '</button>' +
        (hasBg ? '<button type="button" class="btn btn-sm btn-danger" data-action="clearBg">' +
          U.esc(t('theme.removeBg')) + '</button>' : '') + '</span>') +
      /* 宿主把背景浓度存在 0–35；滑杆不给宿主存不下的值。 */
      (hasBg ? field(t('theme.bgOpacity'), null,
        sliderHtml('backgroundOpacity', 0, 35, 5, Math.min(s.backgroundOpacity, 35),
          Math.min(s.backgroundOpacity, 35) + '%')) : '') +
      '</section>';
  }

  function stylePicker() {
    return segHtml('data-theme-particle', PARTICLES, QM.S.settings.particleStyle, function (v) { return t(PARTICLE_LABEL[v]); });
  }

  function previewHtml() {
    ensureBackdropLoaded();
    var shape = QM.S.previewShape || QM.S.settings.layout || 'expanded';
    var collapsed = !!QM.S.previewCollapsed;
    var opacity = U.clamp(Math.round(Number(QM.S.settings.opacity == null ? 100 : QM.S.settings.opacity)), 35, 100);
    var audition = AUDITIONS.map(function (kind) {
      return '<button type="button" class="btn btn-sm" data-audition="' + kind + '" aria-pressed="' + ((QM.S.audition || 'rest') === kind) + '">' +
        U.esc(t('theme.aud.' + kind)) + '</button>';
    }).join('');
    var collapseLabel = collapsed
      ? tk('theme.previewExpand', '展开预览', 'Expand preview')
      : tk('theme.previewCollapse', '收起预览', 'Collapse preview');
    var activeBackdrop = effectiveBackdropMode();
    var backdropBar = '<div class="preview-toolbar">' +
      '<div class="preview-backdrop-bar">' +
      '<span class="preview-bar-label">' + U.esc(tk('theme.backdrop', '预览背景', 'Preview backdrop')) + '</span>' +
      segHtml('data-preview-backdrop', BACKDROPS, activeBackdrop, backdropLabel) +
      (backdropState.customImg
        ? '<button type="button" class="btn btn-ghost btn-sm" data-action="clearBackdrop"' +
          ' aria-label="' + U.esc(tk('theme.backdrop.clear', '清除背景图', 'Clear custom backdrop')) + '"' +
          ' title="' + U.esc(tk('theme.backdrop.clear', '清除背景图', 'Clear custom backdrop')) + '">×</button>'
        : '') +
      '<input type="file" class="sr" id="preview-backdrop-file" accept="image/png,image/jpeg,image/webp">' +
      '</div>' +
      '<div class="preview-opacity-row">' +
      '<label class="preview-bar-label" for="preview-widget-opacity">' +
      U.esc(tk('theme.widgetOpacity', '悬浮窗不透明度', 'Widget opacity')) + '</label>' +
      '<input type="range" id="preview-widget-opacity" data-preview-opacity min="35" max="100" step="1" value="' +
      opacity + '" aria-label="' + U.esc(tk('theme.widgetOpacity', '悬浮窗不透明度', 'Widget opacity')) + '">' +
      '<span class="out num" data-preview-opacity-out>' + opacity + '%</span>' +
      '</div></div>';

    return '<div class="card-head"><h2 class="card-title">' + U.esc(t('theme.preview')) + '</h2>' +
      '<button type="button" class="btn btn-ghost btn-sm theme-preview-collapse" data-action="togglePreview"' +
      ' aria-expanded="' + (collapsed ? 'false' : 'true') + '">' + U.esc(collapseLabel) + '</button>' +
      '</div><div class="theme-preview-body">' +
      '<div class="preview-choices">' +
      segHtml('data-preview-shape', SHAPES, shape, function (v) { return t(SHAPE_LABEL[v]); }) + '</div>' +
      '<div class="replica-stage" id="replica-stage"></div>' +
      (shape === 'ball' ? '<p class="orb-hint">' + U.esc(t('theme.orbHint')) + '</p>' : '') +
      backdropBar +
      '<div class="preview-choices">' +
      (shape === 'handle' ? '<span class="note">' + QM.tr('将悬浮窗拖至屏幕边缘即可收起为把手。','Drag to a screen edge to dock.') + '</span>' :
      '<button type="button" class="btn btn-primary btn-sm" data-apply-layout="' + shape + '">' +
      QM.tr('应用并打开悬浮窗','Apply and open widget') + '</button>') + '</div>' +
      (shape === 'ball' || shape === 'handle' ? '' :
      '<div class="card-head"><h3 class="card-title">' + t('theme.particle') + '</h3>' +
      switchHtml('burn', QM.S.settings.burn, t('theme.effects')) + '</div>' +
      '<div class="preview-choices">' + stylePicker() + '</div>' +
      '<div class="audition-bar">' + audition + '</div>' +
      '<p class="note">' + (QM.S.motion === 'reduced' ? QM.tr('已开启减少动态效果。','Reduced motion is enabled.') :
       !QM.S.settings.burn || !QM.S.settings.intensity ? QM.tr('请开启动效并将强度调至大于零。','Enable effects and raise intensity above zero.') :
       QM.S.audition ? QM.tr('模拟消耗 · 仅预览，点击静息返回当前读数。','Simulation only · Select Rest for current readings.') : t('theme.audNote')) + '</p>') +
      '</div>';
  }

  function renderStageOnly(el) {
    if (!el) return;
    var stage = el.querySelector('#replica-stage');
    if (!stage) return;
    var shape = QM.S.previewShape || QM.S.settings.layout || 'expanded';
    applyStageBackdrop(stage);
    QM.preview.render(stage, shape, { orbIndex: QM.S.previewOrbIdx || 0 });
    patchReplicaBgLayer(el);
    var meters = el.querySelectorAll('#replica-stage [data-meter]');
    for (var i = 0; i < meters.length; i++) meters[i].setAttribute('data-meter', 'rep:' + i);
  }

  function orbAccountCount() {
    var rows = QM.widgetItems ? QM.widgetItems() : [];
    if (QM.preview && QM.preview.orbEntries) {
      return Math.max(1, QM.preview.orbEntries(rows).length);
    }
    var count = 0;
    for (var i = 0; i < rows.length; i++) {
      if ((rows[i].windows || []).some(function (w) { return w.pct != null && isFinite(w.pct); })) count++;
    }
    return Math.max(1, count);
  }

  function cycleOrb(el, delta) {
    var n = orbAccountCount();
    QM.S.previewOrbIdx = (((QM.S.previewOrbIdx || 0) + delta) % n + n) % n;
    renderStageOnly(el);
  }

  function render(el) {
    var y = el.scrollTop;
    var oldPreview = el.querySelector('.theme-preview');
    var previewY = oldPreview ? oldPreview.scrollTop : 0;
    var oldBody = el.querySelector('.theme-preview-body');
    var bodyY = oldBody ? oldBody.scrollTop : 0;
    var oldStage = el.querySelector('#replica-stage');
    var stageY = oldStage ? oldStage.scrollTop : 0;
    var stageX = oldStage ? oldStage.scrollLeft : 0;

    /* Law A：预览始终固定在左侧，右侧为可滚动材质与参数面板（与账号/设置页锚点极性完全一致）。 */
    el.innerHTML = '<div class="page-head"><h1 class="page-title">' + U.esc(t('theme.title')) + '</h1></div>' +
      '<div class="theme">' +
      '<div class="theme-preview' + (QM.S.previewCollapsed ? ' is-collapsed' : '') + '">' +
      '<section class="card">' + previewHtml() + '</section></div>' +
      '<div class="theme-controls">' +
      presetsHtml() + appearanceHtml() + accountColorsHtml() + thresholdsHtml() +
      effectsHtml() + rotationHtml() + filesHtml() +
      '</div></div>';

    var stage = el.querySelector('#replica-stage');
    if (stage) {
      applyStageBackdrop(stage);
      QM.preview.render(stage, QM.S.previewShape || QM.S.settings.layout || 'expanded', { orbIndex: QM.S.previewOrbIdx || 0 });
    }
    syncWidgetBackground(el);
    /* 预览里的条要参与特效定位：给它们独立的 meter key。 */
    var meters = el.querySelectorAll('#replica-stage [data-meter]');
    for (var i = 0; i < meters.length; i++) meters[i].setAttribute('data-meter', 'rep:' + i);
    if (stage) {
      stage.scrollTop = stageY;
      stage.scrollLeft = stageX;
    }
    var nextBody = el.querySelector('.theme-preview-body');
    if (nextBody) nextBody.scrollTop = bodyY;
    var nextPreview = el.querySelector('.theme-preview');
    if (nextPreview) nextPreview.scrollTop = previewY;
    el.scrollTop = y;
    if (QM.S.audition && QM.S.page === 'theme') {
      if (meters.length) QM.effects.audition(QM.S.audition);
      else if (el.querySelector('[data-audition]')) {
        el.querySelector('.theme-preview .note').textContent = QM.tr('请先选择带时间窗口的额度。','Select a time-based quota to preview.');
      }
    }
  }

  /* ---------- 事件 ---------- */

  function writeTheme(patch, label) {
    return QM.writeTheme(patch).then(function (ok) {
      if (ok && label) QM.toast({ text: label, ms: 1800 });
      QM.render();
      return ok;
    });
  }

  function applyAccountColor(accountId, hex) {
    if (!U.hexOk(hex)) {
      QM.toast({ text: QM.tr('请输入 #RRGGBB', 'Enter #RRGGBB'), kind: 'error' });
      return;
    }
    var pair = QM.color.derivePair(hex);
    if (!pair) return;
    var target = QM.S.mode === 'dark' ? pair.dark : pair.light;
    QM.api.setAccountColor(accountId, U.toRgb(target)).then(function (ok) {
      if (!ok) QM.toast({ text: t('toast.failed'), kind: 'error' });
      else QM.render();
    });
  }

  function wire(el) {
    el.addEventListener('wheel', function (event) {
      var shape = QM.S.previewShape || QM.S.settings.layout || 'expanded';
      if (shape !== 'ball') return;
      if (!event.target || !event.target.closest || !event.target.closest('#replica-stage')) return;
      event.preventDefault();
      cycleOrb(el, event.deltaY > 0 ? 1 : -1);
    }, { passive: false });

    el.addEventListener('click', function (event) {
      var pearl = event.target.closest('[data-orb-idx], [data-orb-pearl]');
      if (pearl) {
        event.stopPropagation();
        var rawIdx = pearl.getAttribute('data-orb-idx');
        if (rawIdx == null) rawIdx = pearl.getAttribute('data-orb-pearl');
        QM.S.previewOrbIdx = Math.max(0, Number(rawIdx) || 0);
        renderStageOnly(el);
        return;
      }
      var orbCycle = event.target.closest('[data-orb-cycle], .replica[data-shape="ball"]');
      if (orbCycle) {
        cycleOrb(el, 1);
        return;
      }
      var apply = event.target.closest('[data-apply-layout]');
      if (apply) {
        var layout = apply.getAttribute('data-apply-layout');
        QM.api.writeSetting('widgetLayout', layout).then(function(ok) {
          if (ok) document.getElementById('btn-back').click();
          else QM.toast({text:t('toast.failed'), kind:'error'});
        });
        return;
      }
      var preset = event.target.closest('[data-preset]');
      if (preset) {
        var pid = preset.getAttribute('data-preset');
        if (pid === 'terracotta') {
          var tc = QM.TERRACOTTA_THEME || { accent: '#C25E3A', background: '#F7F1EB', surface: '#FFFBF7' };
          writeTheme({ accent: tc.accent, background: tc.background, surface: tc.surface });
        } else {
          QM.api.applyPreset(pid).then(function (ok) {
            if (!ok) QM.toast({ text: t('toast.failed'), kind: 'error' });
          });
        }
        return;
      }
      var sw = event.target.closest('[data-theme-switch]');
      if (sw) {
        var key = sw.getAttribute('data-theme-switch');
        if (key === 'burn') { QM.writeSetting('burn', !QM.S.settings.burn); QM.render(); }
        else if (key === 'countdown') writeTheme({ showCountdown: !QM.S.settings.countdown });
        else if (key === 'rotation') { QM.writeSetting('rotation', !QM.S.settings.rotation); QM.render(); }
        return;
      }
      var density = event.target.closest('[data-theme-density]');
      if (density) { writeTheme({ density: density.getAttribute('data-theme-density') }); return; }
      var values = event.target.closest('[data-theme-values]');
      if (values) { writeTheme({ valueMode: values.getAttribute('data-theme-values') }); return; }
      var particle = event.target.closest('[data-theme-particle]');
      if (particle) {
        QM.S.audition = 'extreme';
        QM.writeSetting('particleStyle', particle.getAttribute('data-theme-particle'));
        QM.render();
        return;
      }
      var days = event.target.closest('[data-rotate-days]');
      if (days) { QM.writeSetting('rotateDays', Number(days.getAttribute('data-rotate-days'))); QM.render(); return; }
      var include = event.target.closest('[data-rotate-include]');
      if (include) {
        var id = include.getAttribute('data-rotate-include');
        var list = (QM.S.settings.rotatePresets || []).slice();
        var at = list.indexOf(id);
        if (at >= 0) list.splice(at, 1); else list.push(id);
        QM.writeSetting('rotatePresets', list);
        QM.render();
        return;
      }
      var shape = event.target.closest('[data-preview-shape]');
      if (shape) {
        QM.S.previewShape = shape.getAttribute('data-preview-shape');
        QM.render();
        return;
      }
      var backdrop = event.target.closest('[data-preview-backdrop]');
      if (backdrop) {
        ensureBackdropLoaded();
        var pickMode = backdrop.getAttribute('data-preview-backdrop');
        if (pickMode === 'custom') {
          if (!backdropState.customImg || backdropState.mode === 'custom') {
            var fileInput = el.querySelector('#preview-backdrop-file');
            if (fileInput) { fileInput.value = ''; fileInput.click(); }
            return;
          }
        }
        setBackdropMode(pickMode, true);
        var stageEl = el.querySelector('#replica-stage');
        applyStageBackdrop(stageEl);
        var btns = el.querySelectorAll('[data-preview-backdrop]');
        for (var i = 0; i < btns.length; i++) {
          btns[i].setAttribute('aria-pressed', btns[i].getAttribute('data-preview-backdrop') === effectiveBackdropMode() ? 'true' : 'false');
        }
        return;
      }
      var audition = event.target.closest('[data-audition]');
      if (audition) {
        var kind = audition.getAttribute('data-audition');
        QM.S.audition = kind === 'rest' ? null : kind;
        QM.effects.stop();
        render(el);
        return;
      }
      var pick = event.target.closest('[data-acct-pick]');
      if (pick) {
        applyAccountColor(pick.getAttribute('data-acct-pick'), pick.getAttribute('data-hex'));
        return;
      }
      var file = event.target.closest('[data-file]');
      if (file) {
        var parts = file.getAttribute('data-file').split(':');
        QM.api.themeFile(parts[0], parts[1] === '1');
        return;
      }
      var action = event.target.closest('[data-action]');
      if (action) {
        var what = action.getAttribute('data-action');
        if (what === 'rotateNow') QM.api.rotateTheme();
        else if (what === 'clearBg') {
          bgCache.rev = -1;
          bgCache.uri = null;
          QM.S.widgetBgDataUri = null;
          QM.api.clearBackground();
        } else if (what === 'clearBackdrop') {
          setCustomBackdropImg(null);
          render(el);
        } else if (what === 'togglePreview') {
          QM.S.previewCollapsed = !QM.S.previewCollapsed;
          render(el);
        }
      }
    });

    el.addEventListener('input', function (event) {
      var previewOpacity = event.target.closest('[data-preview-opacity]');
      if (previewOpacity) {
        var val = U.clamp(Math.round(Number(previewOpacity.value) || 100), 35, 100);
        QM.S.settings.opacity = val;
        var outEl = el.querySelector('[data-preview-opacity-out]');
        if (outEl) outEl.textContent = val + '%';
        var rep = el.querySelector('#replica-stage .replica');
        if (rep) rep.style.setProperty('--replica-opacity', (val / 100).toFixed(2));
        return;
      }
      var range = event.target.closest('[data-theme-range]');
      if (range) {
        var key = range.getAttribute('data-theme-range');
        var out = el.querySelector('[data-theme-out="' + key + '"]');
        if (out) out.textContent = range.value + '%';
        if (key === 'backgroundOpacity') {
          QM.S.settings.backgroundOpacity = U.clamp(Math.round(Number(range.value) || 0), 0, 35);
          patchReplicaBgLayer(el);
        }
        return;
      }
      var color = event.target.closest('[data-theme-color]');
      if (color) {
        var hexField = el.querySelector('[data-theme-hex="' + color.getAttribute('data-theme-color') + '"]');
        if (hexField) hexField.value = color.value;
        return;
      }
      var hex = event.target.closest('[data-theme-hex]');
      if (hex && U.hexOk(hex.value)) {
        var swatch = el.querySelector('[data-theme-color="' + hex.getAttribute('data-theme-hex') + '"]');
        if (swatch) swatch.value = hex.value;
      }
    });

    el.addEventListener('change', function (event) {
      if (event.target && event.target.id === 'preview-backdrop-file') {
        var chosen = event.target.files && event.target.files[0];
        processBackdropFile(chosen, el);
        return;
      }
      var previewOpacity = event.target.closest('[data-preview-opacity]');
      if (previewOpacity) {
        var opVal = U.clamp(Math.round(Number(previewOpacity.value) || 100), 35, 100);
        QM.writeSetting('opacity', opVal);
        return;
      }
      var range = event.target.closest('[data-theme-range]');
      if (range) {
        var key = range.getAttribute('data-theme-range');
        var value = Number(range.value);
        var s = QM.S.settings;
        if (key === 'watch') {
          /* 危急 ≤ 预警 − 5：两个值分属不同宿主存储，一起写。 */
          var urgent = Math.min(s.urgent, value - 5);
          QM.writeSetting('watch', value);
          if (urgent !== s.urgent && urgent >= 5) QM.writeTheme({ lowThreshold: urgent });
        } else if (key === 'urgent') {
          var capped = Math.min(value, s.watch - 5);
          if (capped < 5) capped = 5;
          QM.writeTheme({ lowThreshold: capped });
        } else {
          QM.writeSetting(key, value);
        }
        QM.render();
        return;
      }
      var color = event.target.closest('[data-theme-color]');
      var hex = event.target.closest('[data-theme-hex]');
      var target = color || hex;
      if (target) {
        var name = color ? color.getAttribute('data-theme-color') : hex.getAttribute('data-theme-hex');
        var value = (color ? color.value : hex.value);
        if (!U.hexOk(value)) {
          QM.toast({ text: QM.tr('请输入 #RRGGBB', 'Enter #RRGGBB'), kind: 'error' });
          QM.render();
          return;
        }
        var patch = {};
        patch[name] = value;
        writeTheme(patch);
        return;
      }
      var acctHex = event.target.closest('[data-acct-hex]');
      if (acctHex) applyAccountColor(acctHex.getAttribute('data-acct-hex'), acctHex.value);
    });
  }

  QM.pageTheme = {
    render: render,
    wire: wire,
    PRESETS: PRESETS,
    BACKDROPS: BACKDROPS,
    DATA_IMG_RE: DATA_IMG_RE
  };
  QM.pages.register('theme', QM.pageTheme);
})();
