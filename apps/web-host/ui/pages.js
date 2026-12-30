/* QuotaMochi · 外壳：顶栏、页签、采样状态、外观切换、返回悬浮窗、键盘
 * 页面模块各自渲染自己的 <section class="page">；这里只管外壳与切换。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var U = QM.util, F = QM.format;

  var PAGES = ['overview', 'accounts', 'settings', 'theme'];
  var MODULES = {};

  /* 当前材质对应的暗面宿主预设（亮面宿主只有 paper 一个预设）。 */
  var DARK_FOR = { porcelain: 'jade', telemetry: 'graphite', mochi: 'dusk', swiss: 'contrast' };
  var LIGHT_FOR = { porcelain: 'paper', telemetry: 'paper', mochi: 'paper', swiss: 'paper' };

  function $(id) { return document.getElementById(id); }

  /* ---------- 采样状态 ---------- */

  function sampleInfo() {
    var S = QM.S;
    var newest = null;
    var failing = false;
    (QM.view || []).forEach(function (row) {
      if (row.observedAt) {
        var at = Date.parse(row.observedAt);
        if (isFinite(at) && (newest == null || at > newest)) newest = at;
      }
      if (row.status === 'auth_expired' || row.status === 'adapter_error' || row.status === 'rate_limited') {
        failing = true;
      }
    });
    var intervalMs = S.settings.interval * 1000;
    var fresh = newest != null && (S.now - newest) <= intervalMs * 1.25;
    return { newest: newest, fresh: fresh, failing: failing };
  }

  /* ---------- 顶栏 ---------- */

  function topbarHtml() {
    var S = QM.S;
    var info = sampleInfo();
    /* 胶囊文案整句来自词表：英文「0m ago」之间要有空格，中文「0m前」不能有。 */
    var age = info.newest == null ? null : F.ago(info.newest, S.now);
    var sampleText = age == null ? QM.t('sample.pill') : QM.t('sample.pillAgo', { t: age });
    /* 窄宽度只留时长（0m前 / 0m ago），状态点与 title 不变。 */
    var sampleShort = age == null ? '' : QM.t('sample.agoShort', { t: age });
    var stateText = info.failing ? QM.t('sample.failing')
      : info.fresh ? QM.t('sample.fresh') : QM.t('sample.stale');

    var updateKind = S.updates && S.updates.status ? S.updates.status.kind : null;
    var hasUpdateDot = updateKind === 'available' || updateKind === 'downloading' ||
      updateKind === 'verifying' || updateKind === 'ready' || updateKind === 'installing';
    var tabs = PAGES.map(function (id) {
      var selected = S.page === id;
      var dot = id === 'settings' && hasUpdateDot
        ? '<span class="nav-tab-dot" aria-hidden="true"></span>'
        : '';
      return '<button type="button" role="tab" class="tab" id="tab-' + id + '" data-page="' + id +
        '" aria-selected="' + (selected ? 'true' : 'false') + '" tabindex="' + (selected ? '0' : '-1') + '"' +
        ' aria-controls="page-' + id + '">' + U.esc(QM.t('tab.' + id)) + dot + '</button>';
    }).join('');

    /* 演示标签有长短两版：窄宽度下只留短版，意思不变，占位少一截。 */
    var demo = QM.t('chrome.demo');
    var demoShort = QM.t('chrome.demo.short') || demo;
    var back = QM.t('chrome.back');

    return '<span class="brand-dot" aria-hidden="true"></span>' +
      '<span class="brand-name">' + U.esc(QM.t('app.name')) + '</span>' +
      (S.synthetic ? '<span class="chip chip-demo" title="' + U.esc(demo) + '">' +
        '<span class="chip-long">' + U.esc(demo) + '</span>' +
        '<span class="chip-short">' + U.esc(demoShort) + '</span></span>' : '') +
      '<div class="tabs" role="tablist" aria-label="' + U.esc(QM.t('app.name')) + '">' +
      '<span class="nav-pill-slider" aria-hidden="true"></span>' + tabs + '</div>' +
      '<span class="topbar-spacer"></span>' +
      '<div class="topbar-right">' +
      '<span class="sample-pill" id="sample-pill" data-fresh="' + (info.fresh ? 'true' : 'false') + '"' +
      ' data-failing="' + (info.failing ? 'true' : 'false') + '"' +
      ' title="' + U.esc(info.failing ? QM.t('sample.failingTip') : stateText) + '">' +
      '<span class="sample-dot" aria-hidden="true"></span>' +
      '<span class="sample-text">' + U.esc(sampleText) + '</span>' +
      '<span class="sample-short">' + U.esc(sampleShort) + '</span>' +
      '<span class="sr">' + U.esc(stateText) + '</span></span>' +
      '<div class="mode-switch" role="group" aria-label="' + U.esc(QM.t('chrome.mode.hint')) + '">' +
      modeButton('light', S.mode === 'light') +
      modeButton('dark', S.mode === 'dark') +
      '</div>' +
      '<button type="button" class="btn btn-ghost btn-sm" id="btn-refresh"' +
      ' aria-label="' + U.esc(QM.t('chrome.refresh')) + '" title="' + U.esc(QM.t('chrome.refresh')) + '">' +
      '<svg class="btn-mark" viewBox="0 0 16 16" aria-hidden="true" focusable="false">' +
      '<path d="M13 8a5 5 0 1 1-1.6-3.7" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>' +
      '<path d="M11.2 1.6v3h-3" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"' +
      ' stroke-linejoin="round"/></svg>' +
      '<span class="btn-label">' + U.esc(QM.t('chrome.refresh')) + '</span></button>' +
      /* 返回悬浮窗：窄宽度只留图标，aria-label 与 title 始终是完整名称，
         所以小尺寸下仍有可见标识和完整可访问名称。 */
      '<button type="button" class="btn btn-primary btn-sm" id="btn-back"' +
      ' aria-label="' + U.esc(back) + '" title="' + U.esc(back) + '">' +
      '<svg class="btn-mark" viewBox="0 0 16 16" aria-hidden="true" focusable="false">' +
      '<rect x="9.25" y="2.75" width="4" height="10.5" rx="1.5" fill="none" stroke="currentColor" stroke-width="1.3"/>' +
      '<path d="M2.75 8h4.5M5.25 5.5 7.75 8l-2.5 2.5" fill="none" stroke="currentColor" stroke-width="1.3"' +
      ' stroke-linecap="round" stroke-linejoin="round"/></svg>' +
      '<span class="btn-label">' + U.esc(back) + '</span></button>' +
      '</div>';
  }

  /* 亮 / 暗：宽屏显示文字，窄屏只留图标；aria-label 与 title 始终是完整名称。 */
  function modeButton(mode, pressed) {
    var label = QM.t('chrome.mode.' + mode);
    var mark = {
      light: '<circle cx="8" cy="8" r="2.6" fill="none" stroke="currentColor" stroke-width="1.3"/>' +
        '<path d="M8 1.8v1.9M8 12.3v1.9M1.8 8h1.9M12.3 8h1.9M3.6 3.6l1.3 1.3M11.1 11.1l1.3 1.3M3.6 12.4l1.3-1.3M11.1 4.9l1.3-1.3"' +
        ' fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/>',
      dark: '<path d="M12.6 9.9A5 5 0 0 1 6.1 3.4a5 5 0 1 0 6.5 6.5Z" fill="none" stroke="currentColor"' +
        ' stroke-width="1.3" stroke-linejoin="round"/>'
    }[mode];
    return '<button type="button" data-mode-pick="' + mode + '"' +
      ' aria-pressed="' + (pressed ? 'true' : 'false') + '"' +
      ' aria-label="' + U.esc(label) + '" title="' + U.esc(label) + '">' +
      '<svg class="mode-mark" viewBox="0 0 16 16" aria-hidden="true" focusable="false">' + mark + '</svg>' +
      '<span class="mode-label">' + U.esc(label) + '</span></button>';
  }

  var lastPillRect = null;

  function syncNavSlider(animate) {
    var tabsWrap = document.querySelector('#topbar .tabs');
    if (!tabsWrap) return;
    var slider = tabsWrap.querySelector('.nav-pill-slider');
    var active = tabsWrap.querySelector('.tab[aria-selected="true"]');
    if (!slider || !active) return;
    var left = active.offsetLeft || 0;
    var width = active.offsetWidth || 0;
    if (!width) return;
    if (animate && lastPillRect && QM.S.motion !== 'reduced' &&
      (Math.abs(lastPillRect.left - left) > 0.5 || Math.abs(lastPillRect.width - width) > 0.5)) {
      slider.style.transition = 'none';
      slider.style.width = lastPillRect.width + 'px';
      slider.style.transform = 'translateX(' + lastPillRect.left + 'px)';
      void slider.offsetWidth;
      slider.style.transition = '';
    }
    slider.style.width = width + 'px';
    slider.style.transform = 'translateX(' + left + 'px)';
    slider.classList.add('is-ready');
    lastPillRect = { left: left, width: width };
  }

  function renderTopbar() {
    var el = $('topbar');
    if (!el) return;
    var focused = document.activeElement;
    var focusId = (focused && el.contains(focused) && focused.id &&
      focused.matches && focused.matches(':focus-visible')) ? focused.id : null;
    el.innerHTML = topbarHtml();
    syncNavSlider(true);
    if (focusId) {
      var again = document.getElementById(focusId);
      if (again) again.focus({ preventScroll: true });
    }
  }

  /* ---------- 原生桌面感自定义毛玻璃右键菜单（QM.ctxMenu） ---------- */

  var ctxMenuEl = null;
  var ctxTarget = null;

  function resolveCtxTarget(input) {
    if (!input) return null;
    if (typeof input === 'object' && input.accountId) {
      return {
        row: input,
        rowId: input.id || null,
        accountId: input.accountId,
        label: input.label || input.accountId,
        widget: !!input.widget
      };
    }
    var id = String(input);
    var viewRows = QM.S.view || [];
    var rowById = viewRows.filter(function (r) { return r.id === id; })[0];
    if (rowById) {
      return {
        row: rowById,
        rowId: rowById.id,
        accountId: rowById.accountId,
        label: rowById.label || rowById.accountId,
        widget: !!rowById.widget
      };
    }
    var acctRows = viewRows.filter(function (r) { return r.accountId === id; });
    var acctEntry = (QM.S.accounts || []).filter(function (a) { return a.account && a.account.id === id; })[0];
    if (!acctRows.length && !acctEntry) return null;
    var first = acctRows[0] || null;
    var allWidget = acctRows.length > 0 && acctRows.every(function (r) { return !!r.widget; });
    return {
      row: first,
      rowId: first ? first.id : null,
      accountId: id,
      label: (acctEntry && acctEntry.account.alias) || (first && first.label) || id,
      widget: allWidget
    };
  }

  function ensureCtxMenuEl() {
    if (ctxMenuEl && ctxMenuEl.parentNode) return ctxMenuEl;
    if (typeof document === 'undefined' || !document.body) return null;
    ctxMenuEl = document.getElementById('qm-ctx-menu');
    if (!ctxMenuEl) {
      ctxMenuEl = document.createElement('div');
      ctxMenuEl.id = 'qm-ctx-menu';
      ctxMenuEl.className = 'qm-ctx-menu';
      ctxMenuEl.setAttribute('role', 'menu');
      document.body.appendChild(ctxMenuEl);
    }
    ctxMenuEl.onclick = function (event) {
      var btn = event.target && event.target.closest && event.target.closest('[data-ctx-action]');
      if (!btn || !ctxTarget) return;
      var action = btn.getAttribute('data-ctx-action');
      var target = ctxTarget;
      closeCtxMenu();
      runCtxAction(action, target);
    };
    return ctxMenuEl;
  }

  function closeCreditMenu() {
    if (!QM.S.creditMenuOpen) return;
    QM.S.creditMenuOpen = null;
    if (typeof document === 'undefined' || !document.querySelectorAll) return;
    var pops = document.querySelectorAll('.cp-overflow-pop.is-open');
    for (var i = 0; i < pops.length; i++) pops[i].classList.remove('is-open');
    var btns = document.querySelectorAll('[data-cp-more][aria-expanded="true"]');
    for (var j = 0; j < btns.length; j++) btns[j].setAttribute('aria-expanded', 'false');
  }

  function closeCtxMenu() {
    ctxTarget = null;
    if (ctxMenuEl && ctxMenuEl.classList) ctxMenuEl.classList.remove('is-open');
  }

  function runCtxAction(action, target) {
    if (!target) return;
    if (action === 'refresh') {
      QM.api.refresh(target.accountId);
      return;
    }
    if (action === 'widget') {
      if (target.rowId) {
        QM.api.setDisplay(target.rowId, 'widget', !target.widget).then(function (ok) {
          if (!ok) QM.toast({ text: QM.t('toast.failed'), kind: 'error' });
        });
      }
      return;
    }
    if (action === 'solo') {
      if (target.rowId && QM.soloTrend) {
        QM.soloTrend(target.rowId);
        if (QM.S.page !== 'overview') showPage('overview', false);
        else QM.render();
      }
      return;
    }
    if (action === 'copy') {
      var copyId = target.accountId || target.rowId || '';
      if (QM.copyText) QM.copyText(copyId, QM.t('ctx.copied', { v: copyId }));
      return;
    }
    if (action === 'edit') {
      QM.S.poolId = null;
      QM.S.accountId = target.accountId;
      if (QM.accountEditor && QM.accountEditor.reset) QM.accountEditor.reset();
      showPage('accounts', false);
    }
  }

  function openCtxMenu(rowOrId, clientX, clientY) {
    closeCreditMenu();
    var target = resolveCtxTarget(rowOrId);
    var menu = ensureCtxMenuEl();
    if (!target || !menu) return;
    ctxTarget = target;

    var soloed = !!(target.rowId && QM.isTrendSolo && QM.isTrendSolo(target.rowId));
    var hasCyclical = !!(target.row && !(target.row.scalar && !target.row.windows.length));
    var itemsHtml =
      '<div class="qm-ctx-head">' + U.esc(target.label) + '</div>' +
      '<button type="button" class="qm-ctx-item" role="menuitem" data-ctx-action="refresh">' +
      U.esc(QM.t('ctx.refresh')) + '</button>' +
      (target.rowId
        ? '<button type="button" class="qm-ctx-item" role="menuitem" data-ctx-action="widget">' +
          U.esc(QM.t(target.widget ? 'ctx.hideWidget' : 'ctx.showWidget')) + '</button>'
        : '') +
      (hasCyclical
        ? '<button type="button" class="qm-ctx-item" role="menuitem" data-ctx-action="solo">' +
          U.esc(QM.t(soloed ? 'ctx.restoreTrend' : 'ctx.soloTrend')) + '</button>'
        : '') +
      '<button type="button" class="qm-ctx-item" role="menuitem" data-ctx-action="copy">' +
      U.esc(QM.t('ctx.copyTarget')) + '</button>' +
      '<div class="qm-ctx-sep" role="separator"></div>' +
      '<button type="button" class="qm-ctx-item" role="menuitem" data-ctx-action="edit">' +
      U.esc(QM.t('ctx.editAccount')) + '</button>';

    menu.innerHTML = itemsHtml;
    menu.classList.add('is-open');

    var vw = window.innerWidth || 1280;
    var vh = window.innerHeight || 800;
    var rect = menu.getBoundingClientRect ? menu.getBoundingClientRect() : { width: 220, height: 210 };
    var mw = rect.width || 220;
    var mh = rect.height || 210;
    var x = Number(clientX) || 0;
    var y = Number(clientY) || 0;
    var flipX = (x + mw + 10 > vw);
    var flipY = (y + mh + 10 > vh);
    var left = Math.max(8, Math.min(vw - mw - 8, flipX ? x - mw : x));
    var top = Math.max(8, Math.min(vh - mh - 8, flipY ? y - mh : y));
    menu.style.left = Math.round(left) + 'px';
    menu.style.top = Math.round(top) + 'px';
    menu.style.transformOrigin = (flipY ? 'bottom ' : 'top ') + (flipX ? 'right' : 'left');
  }

  function isNativeMenuAllowed(target) {
    if (!target) return false;
    if (target.closest && target.closest('input:not([type=button]):not([type=checkbox]):not([type=radio]):not([type=range]), textarea, [contenteditable="true"], [data-allow-native-menu="true"]')) {
      return true;
    }
    var sel = window.getSelection && window.getSelection();
    return !!(sel && String(sel.toString() || '').trim().length > 0);
  }

  QM.ctxMenu = { open: openCtxMenu, close: closeCtxMenu };

  /* ---------- 外观切换 ---------- */

  function pickMode(mode) {
    if (mode !== 'light' && mode !== 'dark') return;
    closeCtxMenu();
    closeCreditMenu();
    var material = QM.S.material;
    var preset = mode === 'light' ? (LIGHT_FOR[material] || 'paper') : (DARK_FOR[material] || 'graphite');
    QM.api.applyPreset(preset).then(function (ok) {
      if (!ok) {
        QM.toast({ text: QM.t('toast.failed') + (QM.S.commandError ? ' · ' + QM.S.commandError : ''), kind: 'error' });
      }
    });
  }

  /* ---------- 返回悬浮窗（沿用宿主动作） ---------- */

  function backToWidget() {
    var prefs = QM.S.hostData && QM.S.hostData.prefs;
    var guide = $('widget-guide');
    if (prefs && !prefs.widgetGuideDismissed && !QM.S.widgetGuideSeen && guide && guide.showModal) {
      guide.querySelector('h2').textContent = QM.tr('使用悬浮窗', 'Using the widget');
      guide.querySelector('p').textContent = QM.tr(
        '自动闪避会让鼠标穿过悬浮窗。需要操作时，将鼠标移入并按 Ctrl + Alt，或从系统托盘恢复交互。',
        'Auto-dodge lets the pointer pass through. Hover and press Ctrl + Alt to interact, or restore interaction from the system tray.');
      guide.querySelector('span').textContent = QM.tr('不再显示', 'Do not show again');
      guide.querySelector('[value=cancel]').textContent = QM.t('common.cancel');
      guide.querySelector('[value=open]').textContent = QM.tr('打开悬浮窗', 'Open widget');
      guide.returnValue = '';
      guide.onclose = function () {
        if (guide.returnValue !== 'open') return;
        QM.S.widgetGuideSeen = true;
        QM.api.showWidget(null, guide.querySelector('input').checked);
      };
      guide.showModal();
      return;
    }
    QM.api.showWidget(null, false);
  }

  /* ---------- 页面切换 ---------- */

  function showPage(id, moveFocus) {
    if (PAGES.indexOf(id) < 0) return;
    closeCtxMenu();
    closeCreditMenu();
    if (id !== 'theme') QM.S.audition = null;
    QM.S.page = id;
    /* 换页后不再有上一页的落点：清池，不让粒子挂在一个看不见的页面上。 */
    if (QM.effects && QM.effects.stop) QM.effects.stop();
    PAGES.forEach(function (page) {
      var el = $('page-' + page);
      if (!el) return;
      var active = page === id;
      el.hidden = !active;
      el.setAttribute('aria-hidden', active ? 'false' : 'true');
      if (active) {
        el.classList.remove('page-enter');
        void el.offsetWidth;
        el.classList.add('page-enter');
      }
    });
    render();
    if (moveFocus) {
      var tab = $('tab-' + id);
      if (tab) tab.focus({ preventScroll: true });
    }
  }

  function editing(pageId) {
    var el = $('page-' + pageId);
    var focused = document.activeElement;
    return !!(el && focused && el.contains(focused) &&
      focused.matches('input:not([type=checkbox]):not([type=range]),textarea,select'));
  }

  function render(keep) {
    renderTopbar();
    var S = QM.S;
    var el = $('page-' + S.page);
    if (!el) return;

    if (!S.connected && S.connectionError) {
      el.innerHTML = '<div class="quiet"><b>' + U.esc(QM.t('conn.lost')) + '</b>' +
        '<span class="note">' + U.esc(S.connectionError) + '</span>' +
        '<button type="button" class="btn" data-shell="retry">' + U.esc(QM.t('conn.retry')) + '</button></div>';
      return;
    }
    if (!S.hostData) {
      el.innerHTML = '<div class="quiet"><span class="spin" aria-hidden="true"></span><b>' +
        U.esc(QM.t('conn.loading')) + '</b></div>';
      return;
    }
    if (keep === S.page && editing(S.page)) return;

    var mod = MODULES[S.page];
    if (mod && mod.render) mod.render(el);
  }

  /* ---------- 事件 ---------- */

  function wire() {
    var topbar = $('topbar');
    if (topbar) {
      topbar.addEventListener('click', function (event) {
        var tab = event.target.closest('[data-page]');
        if (tab) { showPage(tab.getAttribute('data-page'), false); return; }
        var mode = event.target.closest('[data-mode-pick]');
        if (mode) { pickMode(mode.getAttribute('data-mode-pick')); return; }
        if (event.target.closest('#btn-refresh')) { QM.api.refresh(null); return; }
        if (event.target.closest('#btn-back')) { backToWidget(); }
      });

      topbar.addEventListener('keydown', function (event) {
        var tab = event.target.closest('[data-page]');
        if (!tab) return;
        var index = PAGES.indexOf(tab.getAttribute('data-page'));
        var next = null;
        if (event.key === 'ArrowRight') next = PAGES[(index + 1) % PAGES.length];
        else if (event.key === 'ArrowLeft') next = PAGES[(index + PAGES.length - 1) % PAGES.length];
        else if (event.key === 'Home') next = PAGES[0];
        else if (event.key === 'End') next = PAGES[PAGES.length - 1];
        if (!next) return;
        event.preventDefault();
        showPage(next, true);
      });
    }

    var pages = $('pages');
    if (pages) {
      pages.addEventListener('click', function (event) {
        if (event.target.closest('[data-shell=retry]')) QM.api.fetchState();
      });
      /* 按着鼠标期间后台不重绘：按下与抬起不会落在不同元素上，松手后补一次。 */
      pages.addEventListener('pointerdown', function () {
        QM.S.pointerDown = true;
        QM.S.pointerDownAt = Date.now();
      });
      var release = function () {
        if (!QM.S.pointerDown && !QM.S.renderPending) return;
        QM.S.pointerDown = false;
        if (!QM.S.dragging && QM.S.renderPending) {
          QM.S.renderPending = false;
          QM.render();
        }
      };
      window.addEventListener('pointerup', release, true);
      window.addEventListener('pointercancel', release, true);
      window.addEventListener('blur', release);
    }

    document.addEventListener('keydown', function (event) {
      if (event.key === 'Escape') {
        closeCtxMenu();
        closeCreditMenu();
        QM.hideToast();
        QM.hideTip();
      }
    });

    document.addEventListener('pointerdown', function (event) {
      if (ctxMenuEl && ctxMenuEl.classList.contains('is-open')) {
        if (!event.target || !event.target.closest || !event.target.closest('#qm-ctx-menu')) {
          closeCtxMenu();
        }
      }
    }, true);

    /* Law B：全局禁止原生 WebView2/Edge 浏览器右键菜单泄漏，账号行弹出自定义毛玻璃菜单。 */
    document.addEventListener('contextmenu', function (event) {
      var target = event.target;
      var rowHost = target && target.closest && target.closest('[data-ctx-row], [data-row], [data-account]');
      if (rowHost) {
        var rowId = rowHost.getAttribute('data-ctx-row') ||
          rowHost.getAttribute('data-row') ||
          rowHost.getAttribute('data-account');
        if (rowId) {
          event.preventDefault();
          openCtxMenu(rowId, event.clientX, event.clientY);
          return;
        }
      }
      if (!isNativeMenuAllowed(target)) {
        event.preventDefault();
        closeCtxMenu();
        closeCreditMenu();
      }
    });

    window.addEventListener('blur', function () { closeCtxMenu(); closeCreditMenu(); });
    window.addEventListener('scroll', closeCtxMenu, true);

    document.addEventListener('mouseover', function (event) {
      var tipHost = event.target.closest('[data-tip]');
      if (tipHost) QM.tip(tipHost, tipHost.getAttribute('data-tip'));
    });
    document.addEventListener('mouseout', function (event) {
      if (event.target.closest && event.target.closest('[data-tip]')) QM.hideTip();
    });
    document.addEventListener('focusin', function (event) {
      var tipHost = event.target.closest && event.target.closest('[data-tip]');
      if (tipHost) QM.tip(tipHost, tipHost.getAttribute('data-tip'));
    });
    document.addEventListener('focusout', function () { QM.hideTip(); });

    window.addEventListener('resize', function () {
      closeCtxMenu();
      closeCreditMenu();
      syncNavSlider(false);
      if (QM.S.page === 'overview' && QM.pageOverview) QM.pageOverview.reflow();
    });

    /* 页面模块的监听挂在稳定的 <section> 上；页面内容每次重绘都会换掉。 */
    PAGES.forEach(function (id) {
      var mod = MODULES[id];
      var el = $('page-' + id);
      if (mod && mod.wire && el) mod.wire(el);
    });
  }

  function register(id, mod) { MODULES[id] = mod; }

  QM.pages = {
    render: render,
    renderTopbar: renderTopbar,
    show: showPage,
    wire: wire,
    register: register,
    backToWidget: backToWidget,
    pickMode: pickMode,
    sampleInfo: sampleInfo
  };
})();
