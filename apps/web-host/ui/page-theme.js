/* QuotaMochi · 主题页
 * 左：宿主外观预设、颜色、账号色、阈值、效果、轮换、主题文件与背景。
 * 右：悬浮窗五态复刻 + 试播（合成样本走同一条速率与特效管线，不写任何状态）。
 * 宿主的 5 个外观预设与设计稿的 4 种材质不是一一对应：材质形状由预设确定性派生（QM.MATERIAL_OF）。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var U = QM.util, F = QM.format;

  var PRESETS = [
    { id: 'paper', bg: '#F6F4EF', surface: '#FFFFFF', accent: '#0F7B6C' },
    { id: 'graphite', bg: '#13171F', surface: '#1D232F', accent: '#7FA8D9' },
    { id: 'dusk', bg: '#191526', surface: '#241D36', accent: '#CCAEFF' },
    { id: 'jade', bg: '#0B1A16', surface: '#122922', accent: '#34D89A' },
    { id: 'contrast', bg: '#000000', surface: '#0C0C0C', accent: '#3DE0CC' }
  ];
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

  function t(key, vars) { return QM.t(key, vars); }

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
    return '<section class="card" aria-label="' + U.esc(t('theme.material')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('theme.material')) + '</h2>' +
      '<span class="spacer"></span><span class="note">' + U.esc(t(MATERIAL_LABEL[QM.S.material] || 'theme.mat.porcelain')) + '</span></div>' +
      '<div class="preset-grid">' + PRESETS.map(function (preset) {
        var material = QM.MATERIAL_OF[preset.id];
        return '<button type="button" class="preset" data-preset="' + preset.id + '" aria-pressed="' +
          (s.preset === preset.id ? 'true' : 'false') + '">' +
          '<span class="preset-thumb" style="--thumb-accent:' + preset.accent + '">' +
          '<span style="background:' + preset.bg + '"></span><span style="background:' + preset.surface + '"></span></span>' +
          '<span class="preset-name">' + U.esc(t('preset.' + preset.id)) + '</span>' +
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
        var title = QM.S.lang === 'en' ? (item.en || item.id) : item.zh;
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
        sliderHtml('watch', 5, 95, 1, s.watch, s.watch + '%')) +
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
    var checks = PRESETS.map(function (preset) {
      var on = included.indexOf(preset.id) >= 0;
      return '<button type="button" class="btn btn-sm' + (on ? ' btn-primary' : '') + '" data-rotate-include="' +
        preset.id + '" aria-pressed="' + (on ? 'true' : 'false') + '">' + U.esc(t('preset.' + preset.id)) + '</button>';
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
    var shape = QM.S.previewShape || QM.S.settings.layout || 'expanded';
    var audition = AUDITIONS.map(function (kind) {
      return '<button type="button" class="btn btn-sm" data-audition="' + kind + '" aria-pressed="' + ((QM.S.audition || 'rest') === kind) + '">' +
        U.esc(t('theme.aud.' + kind)) + '</button>';
    }).join('');
    return '<div class="card-head"><h2 class="card-title">' + U.esc(t('theme.preview')) + '</h2>' +
      '</div><div class="preview-choices">' +
      segHtml('data-preview-shape', SHAPES, shape, function (v) { return t(SHAPE_LABEL[v]); }) + '</div>' +
      '<div class="replica-stage" id="replica-stage"></div>' +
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
       QM.S.audition ? QM.tr('模拟消耗 · 仅预览，点击静息返回当前读数。','Simulation only · Select Rest for current readings.') : t('theme.audNote')) + '</p>');
  }

  function render(el) {
    var y = el.scrollTop;
    var old = el.querySelector('#replica-stage');
    var innerY = old ? old.scrollTop : 0;
    el.innerHTML = '<div class="page-head"><h1 class="page-title">' + U.esc(t('theme.title')) + '</h1></div>' +
      '<div class="theme"><div class="theme-controls">' +
      presetsHtml() + appearanceHtml() + accountColorsHtml() + thresholdsHtml() +
      effectsHtml() + rotationHtml() + filesHtml() +
      '</div><div class="theme-preview"><section class="card">' + previewHtml() + '</section></div></div>';
    var stage = el.querySelector('#replica-stage');
    if (stage) QM.preview.render(stage, QM.S.previewShape || QM.S.settings.layout || 'expanded');
    /* 预览里的条要参与特效定位：给它们独立的 meter key。 */
    var meters = el.querySelectorAll('#replica-stage [data-meter]');
    for (var i = 0; i < meters.length; i++) meters[i].setAttribute('data-meter', 'rep:' + i);
    if (stage) stage.scrollTop = innerY;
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
    el.addEventListener('click', function (event) {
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
        QM.api.applyPreset(preset.getAttribute('data-preset')).then(function (ok) {
          if (!ok) QM.toast({ text: t('toast.failed'), kind: 'error' });
        });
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
        else if (what === 'clearBg') QM.api.clearBackground();
      }
    });

    el.addEventListener('input', function (event) {
      var range = event.target.closest('[data-theme-range]');
      if (range) {
        var key = range.getAttribute('data-theme-range');
        var out = el.querySelector('[data-theme-out="' + key + '"]');
        if (out) out.textContent = range.value + '%';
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

  QM.pageTheme = { render: render, wire: wire, PRESETS: PRESETS };
  QM.pages.register('theme', QM.pageTheme);
})();
