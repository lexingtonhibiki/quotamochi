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
  var AGENT_QUERY_CMD = 'aqd quota query --windows 5h,1w --include-credits --sort reset --sort-window 1w --only-available --format json';
  var AGENT_CLAUDE_CMD = 'aqd claude-code install';
  var AGENT_POOL_CMD = 'aqd credits pool add --id my-pool --name "Team Pool" --unit credit --scale 0';

  var spyLock = { id: null, scrollTop: 0 };
  var spyProgrammaticUntil = 0;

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

  function sliderHtml(key, min, max, step, value, out, ticks) {
    return '<div class="slider-row"><input type="range" data-range="' + U.esc(key) + '" min="' + min +
      '" max="' + max + '" step="' + step + '" value="' + value + '" aria-label="' + U.esc(t('set.' + key)) + '">' +
      '<span class="out num" data-out="' + U.esc(key) + '">' + U.esc(out) + '</span>' +
      (ticks || '') + '</div>';
  }

  /* ---------- 各区块 ---------- */

  function samplingHtml() {
    var s = QM.S.settings;
    var ticks = '<div class="slider-ticks">' + STOPS.map(function (v) { return '<span>' + v + '</span>'; }).join('') + '</div>';
    return '<section class="card" id="set-sampling" aria-label="' + U.esc(t('set.sampling')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('set.sampling')) + '</h2></div>' +
      field(t('set.interval'), t('set.intervalHint'),
        sliderHtml('interval', 10, 60, 5, s.interval, s.interval + ' s', ticks)) +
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

  function langSelectHtml(current) {
    var code = QM.normalizeLang ? QM.normalizeLang(current) : (current || 'zh-CN');
    var langs = QM.LANGUAGES || [
      { code: 'zh-CN', label: '简体中文' },
      { code: 'en', label: 'English' }
    ];
    return '<select class="lang-select" data-setting="language" aria-label="' + U.esc(t('settings.languageSelect')) + '">' +
      langs.map(function (item) {
        return '<option value="' + U.esc(item.code) + '"' + (item.code === code ? ' selected' : '') + '>' +
          U.esc(item.label) + '</option>';
      }).join('') + '</select>';
  }

  function generalHtml() {
    var s = QM.S.settings;
    return '<section class="card" id="set-general" aria-label="' + U.esc(t('set.lang')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('set.lang')) + '</h2></div>' +
      field(t('settings.languageSelect'), null, langSelectHtml(s.lang)) +
      field(t('set.footer'), null, switchHtml('footer', s.footer, t('set.footer'))) +
      '</section>';
  }

  function formatMb(bytes) {
    var n = Number(bytes);
    if (!isFinite(n) || n < 0) n = 0;
    return (n / 1048576).toFixed(1);
  }

  function updatesHtml() {
    var updates = QM.S.updates;
    var status = (updates && updates.status) ? updates.status : { kind: 'idle' };
    var kind = status.kind || 'idle';
    var box = '';

    if (kind === 'checking') {
      box = '<div class="update-box"><div class="update-box-row">' +
        '<span class="update-box-status"><span class="spin" aria-hidden="true"></span><span>' +
        U.esc(t('set.checking')) + '</span></span>' +
        '<button type="button" class="btn btn-sm" data-action="check" disabled>' +
        U.esc(t('set.check')) + '</button>' +
        '</div></div>';
    } else if (kind === 'current') {
      box = '<div class="update-box"><div class="update-box-row">' +
        '<span class="chip chip-ok">' + U.esc(t('set.upToDate')) + '</span>' +
        '<button type="button" class="btn btn-sm" data-action="check">' +
        U.esc(t('set.check')) + '</button>' +
        '</div></div>';
    } else if (kind === 'available') {
      var availTag = status.value || QM.S.updateTag || '';
      box = '<div class="update-box"><div class="update-box-row">' +
        '<span class="chip chip-low">' + U.esc(t('set.available')) +
        (availTag ? ' · ' + U.esc(availTag) : '') + '</span>' +
        '<button type="button" class="btn btn-primary btn-sm" data-action="downloadUpdate">' +
        U.esc(t('set.downloadInstall')) + '</button>' +
        '<button type="button" class="btn btn-ghost btn-sm" data-action="openRelease">' +
        U.esc(t('set.releaseNotes')) + '</button>' +
        '</div></div>';
    } else if (kind === 'downloading') {
      var dl = status.value || {};
      var dlTag = dl.tag || QM.S.updateTag || '';
      var downloaded = Math.max(0, Number(dl.downloaded) || 0);
      var total = dl.total != null && Number(dl.total) > 0 ? Number(dl.total) : null;
      var pct = total ? Math.max(0, Math.min(100, Math.round((downloaded / total) * 100))) : null;
      var meterText = total
        ? formatMb(downloaded) + ' / ' + formatMb(total) + ' MB (' + pct + '%)'
        : formatMb(downloaded) + ' MB';
      box = '<div class="update-box">' +
        '<div class="update-progress">' +
        '<div class="update-progress-head">' +
        '<b>' + U.esc(t('set.downloading', { tag: dlTag })) + '</b>' +
        '<span class="num">' + U.esc(meterText) + '</span>' +
        '</div>' +
        '<div class="update-bar"' + (total == null ? ' data-indeterminate="true"' : '') + '>' +
        '<i' + (pct != null ? ' style="--pct:' + pct + ';width:' + pct + '%"' : '') + '></i>' +
        '</div></div>' +
        '<div class="update-box-row">' +
        '<button type="button" class="btn btn-sm" data-action="cancelUpdate">' +
        U.esc(t('common.cancel')) + '</button>' +
        '</div></div>';
    } else if (kind === 'verifying') {
      box = '<div class="update-box"><div class="update-box-row">' +
        '<span class="update-box-status"><span class="spin" aria-hidden="true"></span><span>' +
        U.esc(t('set.verifying')) + '</span></span>' +
        '</div></div>';
    } else if (kind === 'ready') {
      var readyTag = status.value || QM.S.updateTag || '';
      box = '<div class="update-box"><div class="update-box-row">' +
        '<span class="chip chip-ok">' + U.esc(t('set.ready', { tag: readyTag })) + '</span>' +
        '<button type="button" class="btn btn-primary btn-sm" data-action="installUpdate">' +
        U.esc(t('set.installNow')) + '</button>' +
        '<button type="button" class="btn btn-ghost btn-sm" data-action="openRelease">' +
        U.esc(t('set.releaseNotes')) + '</button>' +
        '</div></div>';
    } else if (kind === 'installing') {
      box = '<div class="update-box"><div class="update-box-row">' +
        '<span class="update-box-status"><span class="spin" aria-hidden="true"></span><span>' +
        U.esc(t('set.installing')) + '</span></span>' +
        '</div></div>';
    } else if (kind === 'error') {
      var hasTag = !!QM.S.updateTag;
      box = '<div class="update-box"><div class="update-box-row">' +
        '<span class="chip chip-crit">' + U.esc(status.value || t('toast.failed')) + '</span>' +
        (hasTag
          ? '<button type="button" class="btn btn-primary btn-sm" data-action="downloadUpdate">' +
            U.esc(t('set.retryDownload')) + '</button>'
          : '<button type="button" class="btn btn-sm" data-action="check">' +
            U.esc(t('set.check')) + '</button>') +
        '<button type="button" class="btn btn-ghost btn-sm" data-action="openRelease">' +
        U.esc(t('set.releasePage')) + '</button>' +
        '</div></div>';
    } else {
      box = '<div class="update-box"><div class="update-box-row">' +
        '<span class="note">' + U.esc(t('set.updateIdle')) + '</span>' +
        '<button type="button" class="btn btn-sm" data-action="check">' +
        U.esc(t('set.check')) + '</button>' +
        '</div></div>';
    }

    var s = QM.S.settings;
    return '<section class="card" id="set-updates" aria-label="' + U.esc(t('set.updates')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('set.updates')) + '</h2></div>' +
      field(t('set.version'), null, '<span class="num">' + U.esc(updates ? updates.version : t('common.unknown')) + '</span>') +
      field(t('set.check'), null, box) +
      field(t('set.checkOnStartup'), null, switchHtml('checkUpdates', s.checkUpdates, t('set.checkOnStartup'))) +
      '</section>';
  }

  function agentHtml() {
    var promptBody = t('agent.promptBody');
    return '<section class="card agent-cli-card" id="set-agent" data-settings-sec="set-agent" aria-label="' + U.esc(t('agent.nav')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('agent.title')) + '</h2>' +
      '<span class="spacer"></span><span class="chip">aqd CLI</span></div>' +
      '<p class="note">' + U.esc(t('agent.desc')) + '</p>' +
      '<div class="field-label">' + U.esc(t('agent.cmdLabel')) + '</div>' +
      '<div class="agent-cmd-row">' +
      '<code class="agent-cmd-code" data-allow-native-menu="true">' + U.esc(AGENT_QUERY_CMD) + '</code>' +
      '<button type="button" class="btn btn-sm" data-action="copyAgentCmd">' + U.esc(t('agent.copyCmd')) + '</button>' +
      '</div>' +
      '<div class="agent-prompt-box">' +
      '<div class="agent-prompt-head"><b>' + U.esc(t('agent.promptLabel')) + '</b>' +
      '<button type="button" class="btn btn-primary btn-sm" data-action="copyAgentPrompt">' + U.esc(t('agent.copyPrompt')) + '</button></div>' +
      '<pre class="agent-prompt-text" data-allow-native-menu="true">' + U.esc(promptBody) + '</pre>' +
      '</div>' +
      '<details><summary class="note">' + U.esc(t('agent.moreLabel')) + '</summary>' +
      '<div class="agent-more-list">' +
      '<div class="agent-more-item"><code data-allow-native-menu="true">' + U.esc(AGENT_CLAUDE_CMD) + '</code>' +
      '<button type="button" class="btn btn-ghost btn-sm" data-copy-cmd="' + U.esc(AGENT_CLAUDE_CMD) + '">' + U.esc(t('common.copy')) + '</button></div>' +
      '<div class="agent-more-item"><code data-allow-native-menu="true">' + U.esc(AGENT_POOL_CMD) + '</code>' +
      '<button type="button" class="btn btn-ghost btn-sm" data-copy-cmd="' + U.esc(AGENT_POOL_CMD) + '">' + U.esc(t('common.copy')) + '</button></div>' +
      '</div></details>' +
      '</section>';
  }

  function aboutHtml() {
    return '<section class="card" id="set-about" data-settings-sec="set-about" aria-label="' + U.esc(t('set.about')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('set.about')) + '</h2></div>' +
      field(t('set.dataLocation'), t('set.dataLocationHint'),
        '<button type="button" class="btn btn-sm" data-action="openDataDir">' +
        U.esc(t('set.openDataDir')) + '</button>') +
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
    ['set-agent', 'agent.nav'],
    ['set-updates', 'set.updates'],
    ['set-about', 'set.about']
  ];

  function updateNavHighlight(el, secId) {
    if (!el || !secId) return;
    QM.S.settingsActiveSection = secId;
    var links = el.querySelectorAll('.anchor-nav a[href^="#"]');
    for (var i = 0; i < links.length; i++) {
      var id = (links[i].getAttribute('href') || '').slice(1);
      if (id === secId) links[i].setAttribute('aria-current', 'location');
      else links[i].removeAttribute('aria-current');
    }
  }

  function render(el) {
    var y = el.scrollTop;
    var activeSec = QM.S.settingsActiveSection || 'set-sampling';
    var nav = '<nav class="anchor-nav" aria-label="' + U.esc(t('set.title')) + '">' +
      ANCHORS.map(function (a) {
        return '<a href="#' + a[0] + '"' + (a[0] === activeSec ? ' aria-current="location"' : '') + '>' +
          U.esc(t(a[1])) + '</a>';
      }).join('') + '</nav>';
    el.innerHTML = '<div class="page-head"><h1 class="page-title">' + U.esc(t('set.title')) + '</h1></div>' +
      '<div class="settings">' + nav +
      '<div class="settings-body">' + samplingHtml() + widgetHtml() + displayHtml() +
      motionHtml() + generalHtml() + agentHtml() + updatesHtml() + aboutHtml() + '</div></div>';
    el.scrollTop = y;

    if (QM.S.pendingSettingsAnchor) {
      var targetAnchor = QM.S.pendingSettingsAnchor;
      QM.S.pendingSettingsAnchor = null;
      var link = el.querySelector('.anchor-nav a[href="#' + targetAnchor + '"]');
      if (link) {
        handleAnchorClick(el, link, true);
        if (typeof requestAnimationFrame === 'function') {
          requestAnimationFrame(function () {
            var again = el.querySelector('.anchor-nav a[href="#' + targetAnchor + '"]');
            if (again) handleAnchorClick(el, again, true);
          });
        }
      }
    }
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

  function pulseSection(section) {
    if (!section || !section.classList) return;
    section.classList.remove('settings-card-flash');
    void section.offsetWidth;
    section.classList.add('settings-card-flash');
  }

  function handleAnchorClick(el, anchor, instant) {
    var href = anchor.getAttribute('href') || '';
    if (href.charAt(0) !== '#') return;
    var targetId = href.slice(1);
    var section = el.querySelector('#' + targetId) || document.getElementById(targetId);
    if (!section) return;

    updateNavHighlight(el, targetId);

    var pageRect = el.getBoundingClientRect();
    var secRect = section.getBoundingClientRect();
    var nav = el.querySelector('.anchor-nav');
    var horizontalNav = typeof window !== 'undefined' && window.innerWidth <= 879 && nav;
    var topPad = horizontalNav ? Math.round(nav.getBoundingClientRect().height) + 16 : 20;
    var minVisibleH = Math.min(120, Math.max(40, secRect.height * 0.8));

    var alreadyVisible = !instant &&
      secRect.top >= pageRect.top + topPad - 4 &&
      secRect.top <= pageRect.top + pageRect.height * 0.5 &&
      secRect.bottom > pageRect.top + topPad + minVisibleH;

    if (alreadyVisible) {
      spyLock = { id: targetId, scrollTop: el.scrollTop };
      pulseSection(section);
      return;
    }

    var maxTop = Math.max(0, (el.scrollHeight || 0) - (el.clientHeight || 0));
    var rawTop = targetId === 'set-sampling'
      ? 0
      : Math.max(0, el.scrollTop + (secRect.top - pageRect.top) - topPad);
    var targetTop = maxTop > 0 ? Math.min(maxTop, rawTop) : rawTop;
    spyLock = { id: targetId, scrollTop: targetTop };
    var useAuto = !!(instant || QM.S.motion === 'reduced');
    spyProgrammaticUntil = Date.now() + (useAuto ? 50 : 480);
    if (useAuto) {
      el.scrollTop = targetTop;
    } else if (typeof el.scrollTo === 'function') {
      el.scrollTo({ top: targetTop, behavior: 'smooth' });
    } else {
      el.scrollTop = targetTop;
    }
    pulseSection(section);
  }

  function handleScrollSpy(el) {
    if (Date.now() < spyProgrammaticUntil) return;
    if (spyLock && spyLock.id) {
      if (Math.abs((el.scrollTop || 0) - spyLock.scrollTop) <= 24) {
        updateNavHighlight(el, spyLock.id);
        return;
      }
      spyLock = { id: null, scrollTop: 0 };
    }

    var secs = el.querySelectorAll('.settings-body > section[id]');
    if (!secs || !secs.length) return;

    var scrollH = el.scrollHeight || 0;
    var clientH = el.clientHeight || 0;
    var atBottom = scrollH > clientH && ((el.scrollTop || 0) + clientH >= scrollH - 10);
    if (atBottom) {
      updateNavHighlight(el, secs[secs.length - 1].id);
      return;
    }

    var pageRect = el.getBoundingClientRect();
    var threshold = pageRect.top + Math.min(140, pageRect.height * 0.25);
    var active = secs[0].id;
    for (var i = 0; i < secs.length; i++) {
      if (secs[i].getBoundingClientRect().top <= threshold) active = secs[i].id;
    }
    updateNavHighlight(el, active);
  }

  function wire(el) {
    function cancelSpyLock() {
      spyProgrammaticUntil = 0;
      spyLock = { id: null, scrollTop: 0 };
    }
    el.addEventListener('wheel', cancelSpyLock, { passive: true });
    el.addEventListener('touchstart', cancelSpyLock, { passive: true });
    el.addEventListener('scroll', function () { handleScrollSpy(el); }, { passive: true });
    el.addEventListener('click', function (event) {
      var copyCmd = event.target.closest('[data-copy-cmd]');
      if (copyCmd) {
        var cmd = copyCmd.getAttribute('data-copy-cmd');
        if (QM.copyText) QM.copyText(cmd, t('ctx.copied', { v: cmd }));
        return;
      }
      var anchor = event.target.closest('.anchor-nav a[href^="#"]');
      if (anchor) {
        event.preventDefault();
        handleAnchorClick(el, anchor);
        return;
      }
      var setting = event.target.closest('[data-setting]');
      if (setting) {
        if (setting.tagName === 'SELECT') return;
        var key = setting.getAttribute('data-setting');
        if (key === 'language' || setting.getAttribute('aria-disabled') === 'true') return;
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
        else if (what === 'downloadUpdate') {
          QM.api.downloadUpdate().then(function (ok) {
            if (!ok) QM.toast({ text: QM.S.commandError || t('toast.failed'), kind: 'error' });
          });
        } else if (what === 'cancelUpdate') {
          QM.api.cancelUpdate().then(function (ok) {
            if (!ok) QM.toast({ text: QM.S.commandError || t('toast.failed'), kind: 'error' });
          });
        } else if (what === 'installUpdate') {
          QM.api.installUpdate().then(function (ok) {
            if (!ok) {
              QM.toast({
                text: QM.S.commandError || t('toast.failed'),
                kind: QM.S.synthetic ? 'info' : 'error'
              });
            }
          });
        } else if (what === 'openRelease') QM.api.openRelease();
        else if (what === 'openDataDir') {
          QM.api.openDataDir().then(function (ok) {
            if (!ok) QM.toast({ text: QM.S.commandError || t('toast.failed'), kind: 'error' });
          });
        } else if (what === 'openProject') QM.api.openProject();
        else if (what === 'copyAgentCmd') {
          if (QM.copyText) QM.copyText(AGENT_QUERY_CMD, t('agent.cmdCopied'));
        } else if (what === 'copyAgentPrompt') {
          if (QM.copyText) QM.copyText(t('agent.promptBody'), t('agent.promptCopied'));
        }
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
      var langSel = event.target.closest('select[data-setting="language"]');
      if (langSel) {
        var nextLang = QM.normalizeLang ? QM.normalizeLang(langSel.value) : langSel.value;
        QM.S.lang = nextLang;
        QM.S.settings.lang = nextLang;
        if (QM.applyLangAttr) QM.applyLangAttr(nextLang);
        QM.writeSetting('language', nextLang);
        QM.render();
        return;
      }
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
