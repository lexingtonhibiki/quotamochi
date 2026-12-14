/* QuotaMochi · 设置页
 * 全部写入走宿主偏好（QM.api.writeSetting）或 setDisplay / moveDisplay。
 * 宿主没有的项（托盘兜底、四向修饰键、跟随系统外观）如实标为不可用，不伪造开关。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var U = QM.util;

  var STOPS = [10, 15, 20, 30, 45, 60];
  var INPUT_MODES = ['interactive', 'dodge', 'hover', 'through'];
  var MOTION = ['system', 'always', 'never'];
  var SCALES = [90, 100, 115];

  function t(key, vars) { return QM.t(key, vars); }

  function field(label, hint, control, disabled) {
    return '<div class="field' + (disabled ? ' is-disabled' : '') + '">' +
      '<div><div class="field-label">' + U.esc(label) + '</div>' +
      (hint ? '<div class="field-hint">' + U.esc(hint) + '</div>' : '') + '</div>' +
      '<div class="field-ctl">' + control + '</div></div>';
  }

  function switchHtml(key, on, label, disabled) {
    return '<button type="button" class="switch" role="switch" data-setting="' + U.esc(key) + '"' +
      ' aria-checked="' + (on ? 'true' : 'false') + '" aria-label="' + U.esc(label) + '"' +
      (disabled ? ' aria-disabled="true"' : '') + '></button>';
  }

  function segHtml(key, options, current) {
    return '<div class="seg" role="group" aria-label="' + U.esc(t('set.' + key)) + '">' +
      options.map(function (option) {
        return '<button type="button" data-seg="' + U.esc(key) + '" data-value="' + U.esc(option) + '"' +
          ' aria-pressed="' + (option === current ? 'true' : 'false') + '">' +
          U.esc(t('set.' + key + '.' + option)) + '</button>';
      }).join('') + '</div>';
  }

  function sliderHtml(key, min, max, step, value, out) {
    return '<div class="slider-row"><input type="range" data-range="' + U.esc(key) + '" min="' + min +
      '" max="' + max + '" step="' + step + '" value="' + value + '" aria-label="' + U.esc(t('set.' + key)) + '">' +
      '<span class="out num" data-out="' + U.esc(key) + '">' + U.esc(out) + '</span></div>';
  }

  /* ---------- 各区块 ---------- */

  function samplingHtml() {
    var s = QM.S.settings;
    var ticks = '<div class="slider-ticks">' + STOPS.map(function (v) { return '<span>' + v + '</span>'; }).join('') + '</div>';
    return '<section class="card" id="set-sampling" aria-label="' + U.esc(t('set.sampling')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('set.sampling')) + '</h2></div>' +
      field(t('set.interval'), t('set.intervalHint'),
        sliderHtml('interval', 10, 60, 5, s.interval, s.interval + ' s') + ticks) +
      '</section>';
  }

  function widgetHtml() {
    var s = QM.S.settings;
    var dep = s.inputMode === 'interactive';
    return '<section class="card" id="set-widget" aria-label="' + U.esc(t('set.widget')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('set.widget')) + '</h2></div>' +
      field(t('set.inputMode'), null, segHtml('inputMode', INPUT_MODES, s.inputMode)) +
      field(t('set.keyWake'),
        dep ? t('set.modifierDep') : t('set.modifierHint'),
        switchHtml('keyWake', s.keyWake, t('set.keyWake'), dep)) +
      field(t('set.pin'), null, switchHtml('pin', s.pin, t('set.pin'))) +
      field(t('set.snap'), null, switchHtml('snap', s.snap, t('set.snap'))) +
      field(t('set.fold'), null, switchHtml('fold', s.fold, t('set.fold'))) +
      field(t('set.opacity'), null, sliderHtml('opacity', 35, 100, 5, s.opacity, s.opacity + '%')) +
      field(t('set.scale'), null, segHtml('scale', SCALES.map(String), String(s.scale))) +
      field(t('set.showReset'), null, switchHtml('showReset', s.showReset, t('set.showReset'))) +
      field(t('set.showBalances'), null, switchHtml('showBalances', s.showBalances, t('set.showBalances'))) +
      field(t('set.widgetMonthly'), t('set.widgetMonthlyHint'),
        switchHtml('widgetMonthly', s.widgetMonthly, t('set.widgetMonthly'))) +
      field(t('set.tray'), t('set.trayHint'),
        '<span class="note">' + U.esc(QM.tr('宿主没有此项', 'Not available in the host')) + '</span>', true) +
      '</section>';
  }

  function displayHtml() {
    var items = QM.S.items || [];
    var rows = items.map(function (item, index) {
      return '<div class="sortable-row" draggable="true" data-sort-id="' + U.esc(item.id) + '"' +
        ' data-sort-index="' + index + '">' +
        '<span class="grip" aria-hidden="true">⋮⋮</span>' +
        '<span><b>' + U.esc(item.label) + '</b>' +
        '<span class="sub note">' + U.esc(item.kind === 'group' ? t('ledger.group') : item.accountId) + '</span></span>' +
        '<span class="field-ctl">' +
        '<button type="button" class="btn btn-sm btn-ghost" data-move="up" data-id="' + U.esc(item.id) + '"' +
        (index === 0 ? ' disabled' : '') + ' aria-label="' + U.esc(t('common.up')) + '">↑</button>' +
        '<button type="button" class="btn btn-sm btn-ghost" data-move="down" data-id="' + U.esc(item.id) + '"' +
        (index === items.length - 1 ? ' disabled' : '') + ' aria-label="' + U.esc(t('common.down')) + '">↓</button>' +
        '<button type="button" class="switch" role="switch" data-display-scope="global" data-id="' + U.esc(item.id) + '"' +
        ' aria-checked="' + (item.enabled ? 'true' : 'false') + '" aria-label="' + U.esc(t('common.show')) + '"></button>' +
        '<button type="button" class="switch" role="switch" data-display-scope="widget" data-id="' + U.esc(item.id) + '"' +
        ' aria-checked="' + (item.widget ? 'true' : 'false') + '" aria-label="' + U.esc(t('ledger.showInWidget')) + '"></button>' +
        '</span></div>';
    }).join('');
    return '<section class="card" id="set-display" aria-label="' + U.esc(t('set.display')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('set.display')) + '</h2>' +
      '<span class="spacer"></span><span class="note">' + U.esc(t('common.show')) + ' / ' +
      U.esc(t('ledger.showInWidget')) + '</span></div>' +
      '<p class="note">' + U.esc(t('set.displayHint')) + '</p>' +
      '<div class="sortable" role="list">' + (rows || '<p class="note">' + U.esc(t('ledger.empty')) + '</p>') + '</div>' +
      '</section>';
  }

  function motionHtml() {
    var s = QM.S.settings;
    return '<section class="card" id="set-motion" aria-label="' + U.esc(t('set.motion')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('set.motion')) + '</h2></div>' +
      field(t('set.motionPref'), null, segHtml('motionPref', MOTION, s.motionPref)) +
      field(t('set.burn'), null, switchHtml('burn', s.burn, t('set.burn'))) +
      field(t('set.hatch'), null, switchHtml('hatch', s.hatch, t('set.hatch'))) +
      '</section>';
  }

  function generalHtml() {
    var s = QM.S.settings;
    return '<section class="card" id="set-general" aria-label="' + U.esc(t('set.lang')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('set.lang')) + '</h2></div>' +
      field(t('set.lang'), null, segHtml('language', ['zh', 'en'], s.lang)) +
      field(t('set.footer'), null, switchHtml('footer', s.footer, t('set.footer'))) +
      '</section>';
  }

  function updatesHtml() {
    var updates = QM.S.updates;
    var status = updates ? updates.status : { kind: 'idle' };
    var line;
    if (status.kind === 'checking') line = '<span class="spin" aria-hidden="true"></span> ' + U.esc(t('set.checking'));
    else if (status.kind === 'current') line = '<span class="chip chip-ok">' + U.esc(t('set.upToDate')) + '</span>';
    else if (status.kind === 'available') {
      line = '<span class="chip chip-low">' + U.esc(t('set.available')) + ' · ' + U.esc(status.value || '') + '</span>' +
        '<button type="button" class="btn btn-sm" data-action="openRelease">' + U.esc(t('set.openRelease')) + '</button>';
    } else if (status.kind === 'error') {
      line = '<span class="chip chip-crit">' + U.esc(status.value || t('toast.failed')) + '</span>';
    } else line = '<span class="note">' + U.esc(t('common.unknown')) + '</span>';

    var s = QM.S.settings;
    return '<section class="card" id="set-updates" aria-label="' + U.esc(t('set.updates')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('set.updates')) + '</h2></div>' +
      field(t('set.version'), null, '<span class="num">' + U.esc(updates ? updates.version : t('common.unknown')) + '</span>') +
      field(t('set.check'), null, '<span class="field-ctl">' + line +
        '<button type="button" class="btn btn-sm" data-action="check"' +
        (status.kind === 'checking' ? ' disabled' : '') + '>' + U.esc(t('set.check')) + '</button></span>') +
      field(t('set.checkOnStartup'), null, switchHtml('checkUpdates', s.checkUpdates, t('set.checkOnStartup'))) +
      '</section>';
  }

  function aboutHtml() {
    return '<section class="card" id="set-about" aria-label="' + U.esc(t('set.about')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('set.about')) + '</h2></div>' +
      field(t('set.dataLocation'), null, '<span class="note">' + U.esc(t('set.dataLocationValue')) + '</span>') +
      field(t('set.project'), null,
        '<button type="button" class="btn btn-sm" data-action="openProject">' + U.esc(t('set.project')) + '</button>') +
      '</section>';
  }

  var ANCHORS = [
    ['set-sampling', 'set.sampling'],
    ['set-widget', 'set.widget'],
    ['set-display', 'set.display'],
    ['set-motion', 'set.motion'],
    ['set-general', 'set.lang'],
    ['set-updates', 'set.updates'],
    ['set-about', 'set.about']
  ];

  function render(el) {
    var nav = '<nav class="anchor-nav" aria-label="' + U.esc(t('set.title')) + '">' +
      ANCHORS.map(function (a) {
        return '<a href="#' + a[0] + '">' + U.esc(t(a[1])) + '</a>';
      }).join('') + '</nav>';
    el.innerHTML = '<div class="page-head"><h1 class="page-title">' + U.esc(t('set.title')) + '</h1></div>' +
      '<div class="settings">' + nav +
      '<div class="settings-body">' + samplingHtml() + widgetHtml() + displayHtml() +
      motionHtml() + generalHtml() + updatesHtml() + aboutHtml() + '</div></div>';
  }

  /* ---------- 事件 ---------- */

  function setToggle(key) {
    var s = QM.S.settings;
    var next = !s[key];
    if (key === 'motionPref') return;
    QM.writeSetting(key, next);
    /* 关掉动效后立刻清池，不等下一次状态。 */
    if (key === 'burn' && !next && QM.effects && QM.effects.stop) QM.effects.stop();
    QM.render();
  }

  function move(id, direction) {
    var items = QM.S.items || [];
    var index = items.map(function (i) { return i.id; }).indexOf(id);
    if (index < 0) return;
    var anchorIndex = direction === 'up' ? index - 1 : index + 1;
    if (anchorIndex < 0 || anchorIndex >= items.length) return;
    QM.api.moveDisplay(id, items[anchorIndex].id, direction === 'up').then(function (ok) {
      if (!ok) QM.toast({ text: t('toast.failed'), kind: 'error' });
    });
  }

  function wire(el) {
    el.addEventListener('click', function (event) {
      var setting = event.target.closest('[data-setting]');
      if (setting) {
        var key = setting.getAttribute('data-setting');
        if (setting.getAttribute('aria-disabled') === 'true') return;
        setToggle(key);
        return;
      }
      var seg = event.target.closest('[data-seg]');
      if (seg) {
        var segKey = seg.getAttribute('data-seg');
        var raw = seg.getAttribute('data-value');
        var value = segKey === 'scale' ? Number(raw) : raw;
        if (segKey === 'motionPref') {
          QM.writeSetting('reduceMotion', value);
          QM.S.settings.motionPref = value;
        } else if (segKey === 'language') {
          QM.writeSetting('language', value);
          QM.S.settings.lang = value;
          QM.S.lang = value;
        } else {
          QM.writeSetting(segKey, value);
        }
        QM.render();
        return;
      }
      var display = event.target.closest('[data-display-scope]');
      if (display) {
        var id = display.getAttribute('data-id');
        var scope = display.getAttribute('data-display-scope');
        var item = (QM.S.items || []).filter(function (i) { return i.id === id; })[0];
        if (!item) return;
        var enabled = scope === 'widget' ? !item.widget : !item.enabled;
        QM.api.setDisplay(id, scope, enabled).then(function (ok) {
          if (!ok) QM.toast({ text: t('toast.failed'), kind: 'error' });
        });
        return;
      }
      var moveBtn = event.target.closest('[data-move]');
      if (moveBtn) { move(moveBtn.getAttribute('data-id'), moveBtn.getAttribute('data-move')); return; }
      var action = event.target.closest('[data-action]');
      if (action) {
        var what = action.getAttribute('data-action');
        if (what === 'check') QM.api.checkRelease();
        else if (what === 'openRelease') QM.api.openRelease();
        else if (what === 'openProject') QM.api.openProject();
      }
    });

    el.addEventListener('input', function (event) {
      var range = event.target.closest('[data-range]');
      if (!range) return;
      var key = range.getAttribute('data-range');
      var value = Number(range.value);
      var out = el.querySelector('[data-out="' + key + '"]');
      if (out) out.textContent = key === 'interval' ? value + ' s' : value + '%';
    });

    el.addEventListener('change', function (event) {
      var range = event.target.closest('[data-range]');
      if (!range) return;
      var key = range.getAttribute('data-range');
      var value = Number(range.value);
      if (key === 'interval') {
        /* 吸附到设计稿给的档位，宿主范围仍是 10–60。 */
        var nearest = STOPS[0];
        STOPS.forEach(function (stop) { if (Math.abs(stop - value) < Math.abs(nearest - value)) nearest = stop; });
        value = nearest;
      }
      QM.writeSetting(key, value);
      QM.render();
    });

    el.addEventListener('keydown', function (event) {
      if (!event.altKey) return;
      var row = event.target.closest('[data-sort-id]');
      if (!row) return;
      if (event.key === 'ArrowUp') { event.preventDefault(); move(row.getAttribute('data-sort-id'), 'up'); }
      else if (event.key === 'ArrowDown') { event.preventDefault(); move(row.getAttribute('data-sort-id'), 'down'); }
    });

    /* 拖拽排序：松手时发一次 moveDisplay。 */
    var dragId = null;
    el.addEventListener('dragstart', function (event) {
      var row = event.target.closest('[data-sort-id]');
      if (!row) return;
      dragId = row.getAttribute('data-sort-id');
      row.classList.add('is-dragging');
      if (event.dataTransfer) event.dataTransfer.effectAllowed = 'move';
    });
    el.addEventListener('dragend', function (event) {
      var row = event.target.closest('[data-sort-id]');
      if (row) row.classList.remove('is-dragging');
      var overs = el.querySelectorAll('.is-over');
      for (var i = 0; i < overs.length; i++) overs[i].classList.remove('is-over');
      dragId = null;
    });
    el.addEventListener('dragover', function (event) {
      var row = event.target.closest('[data-sort-id]');
      if (!row || !dragId) return;
      event.preventDefault();
      var overs = el.querySelectorAll('.is-over');
      for (var i = 0; i < overs.length; i++) overs[i].classList.remove('is-over');
      row.classList.add('is-over');
    });
    el.addEventListener('drop', function (event) {
      var row = event.target.closest('[data-sort-id]');
      if (!row || !dragId) return;
      event.preventDefault();
      var targetId = row.getAttribute('data-sort-id');
      if (targetId === dragId) return;
      var items = QM.S.items || [];
      var from = items.map(function (i) { return i.id; }).indexOf(dragId);
      var to = items.map(function (i) { return i.id; }).indexOf(targetId);
      if (from < 0 || to < 0) return;
      QM.api.moveDisplay(dragId, targetId, from > to).then(function (ok) {
        if (!ok) QM.toast({ text: t('toast.failed'), kind: 'error' });
      });
    });
  }

  QM.pageSettings = { render: render, wire: wire };
  QM.pages.register('settings', QM.pageSettings);
})();
