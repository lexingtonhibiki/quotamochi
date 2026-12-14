/* QuotaMochi · 总览页
 * 上：焦点卡（最紧 / 最快，或「全部平稳」）。
 * 左：额度账本（账号、窗口单元、速率、就地展开详情）。
 * 右：趋势（只画宿主给的历史）与余额。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var U = QM.util, F = QM.format;

  var lastBalance = Object.create(null);
  var pendingCharts = [];

  function rowColor(row) { return QM.preview.rowColor(row); }

  function providerName(accountId) {
    var entry = (QM.S.accounts || []).filter(function (a) { return a.account.id === accountId; })[0];
    if (!entry) return QM.t('common.unknown');
    var provider = (QM.S.providers || []).filter(function (p) { return p.id === entry.account.provider; })[0];
    return provider ? provider.name : entry.account.provider;
  }

  function tierLabel(tier) { return QM.t('focus.tier.' + (tier || 'rest')); }

  /* ---------- 焦点卡 ---------- */

  function focusCardHtml(row, kicker) {
    var w = row.binding;
    if (!w) return '';
    var valueText = w.remainingText || (w.pct == null ? '—' : F.percentText(w.pct) + '%');
    var parts = /^(.*?)(%| tokens| 次| credits)$/.exec(valueText);
    var line;
    if (w.state === 'exhausted') {
      line = U.fill(QM.t('focus.exhaustedSoon'), { t: w.resetText || QM.t('common.unknown') });
    } else if (w.pct != null && w.state !== 'ok') {
      line = U.fill(QM.t('focus.lowLeft'), { p: F.percentText(w.pct), t: w.resetText || QM.t('common.unknown') });
    } else if (w.resetText) {
      line = U.fill(QM.t('focus.nextReset'), {
        a: row.label, w: w.label || w.key, t: w.resetText
      });
    } else {
      line = QM.t('state.unknownReset');
    }
    var spark = QM.chart.spark((row.series[w.key] && row.series[w.key].pts) || [], rowColor(row));
    return '<article class="focus-card" data-focus="' + U.esc(row.id) + '">' +
      '<span class="ledger-spine" style="--acct:' + U.esc(rowColor(row)) + '"></span>' +
      '<div><div class="focus-kicker">' + U.esc(kicker) + '</div>' +
      '<div class="focus-title">' + U.esc(row.label) + ' · ' + U.esc(w.label || w.key) + '</div>' +
      '<div class="focus-value num" data-state="' + U.esc(w.state) + '">' +
      U.esc(parts ? parts[1] : valueText) + (parts ? '<small>' + U.esc(parts[2].trim()) + '</small>' : '') + '</div>' +
      '<div class="focus-line">' + U.esc(line) + '</div></div>' +
      '<div class="focus-side">' + spark +
      '<button type="button" class="btn btn-sm" data-row-open="' + U.esc(row.id) + '">' +
      U.esc(QM.t('focus.detail')) + '</button></div></article>';
  }

  function focusHtml() {
    var rows = QM.visibleItems().filter(function (row) { return !!row.binding; });
    if (!rows.length) return '';
    var tightest = rows.slice().sort(function (a, b) { return a.risk - b.risk; })[0];
    var fastest = rows.filter(function (row) {
      var w = row.binding;
      return w && w.rate != null && w.rate > 0;
    }).sort(function (a, b) { return b.binding.rate - a.binding.rate; })[0];

    var cards = focusCardHtml(tightest, QM.t('focus.tightest'));
    if (fastest && fastest.id !== tightest.id) cards += focusCardHtml(fastest, QM.t('focus.fastest'));

    var calm = rows.every(function (row) {
      var w = row.binding;
      return w && w.state === 'ok' && (w.rate == null || w.tier === 'rest' || w.tier === 'light');
    });
    if (calm) {
      var next = rows.filter(function (row) { return row.binding && row.binding.resetText; })
        .sort(function (a, b) { return a.binding.resetMin - b.binding.resetMin; })[0];
      return '<div class="calm-line"><b>' + U.esc(QM.t('focus.calm')) + '</b>' +
        (next ? ' · ' + U.esc(U.fill(QM.t('focus.nextReset'), {
          a: next.label, w: next.binding.label || next.binding.key, t: next.binding.resetText
        })) : '') + '</div>' + (cards ? '<div class="focus-row">' + cards + '</div>' : '');
    }
    return '<div class="focus-row">' + cards + '</div>';
  }

  /* ---------- 账本 ---------- */

  /* 稳定列契约：5h / 1w /（1m）各占一列，按键查找，缺的窗口留占位，
   * 只含 1w 的账号不会把周额度左移到 5h 列。 */
  var COLUMNS = ['5h', '1w', '1m'];

  function emptyCell() { return '<div class="wcell" aria-hidden="true"></div>'; }

  function cellFor(row, key) {
    var w = row.windows.filter(function (x) { return x.key === key; })[0];
    return w ? QM.meter.cell(w) : emptyCell();
  }

  function rowHtml(row) {
    var S = QM.S;
    var expanded = S.expanded === row.id;
    var cells = '';
    if (row.scalar && !row.windows.length) {
      /* 余额不是时间窗：横跨两个窗口列，不占 5h / 1w 的格子，也没有恢复时间。 */
      cells += QM.meter.scalarCell(row.scalar) + emptyCell();
    } else {
      cells += cellFor(row, COLUMNS[0]) + cellFor(row, COLUMNS[1]);
      /* 月度列始终占位，行尾的速率与箭头才不会因为列数变化而错位。 */
      cells += S.monthly ? cellFor(row, COLUMNS[2]) : emptyCell();
    }

    var binding = row.binding;
    var rateHtml = '<div class="ledger-rate">' +
      '<div class="rate-label num" data-tier="' + U.esc(binding ? binding.tier : 'rest') + '">' +
      U.esc(binding && binding.rate != null ? binding.rateText : '—') + '</div>' +
      QM.chart.spark(binding && row.series[binding.key] ? row.series[binding.key].pts : [], rowColor(row)) +
      '</div>';

    var head = '<div class="ledger-row" role="button" tabindex="0" data-row="' + U.esc(row.id) + '"' +
      ' aria-expanded="' + (expanded ? 'true' : 'false') + '"' +
      ' aria-label="' + U.esc(row.label) + '">' +
      '<span class="ledger-spine" style="--acct:' + U.esc(rowColor(row)) + '"></span>' +
      '<div class="ledger-name"><b>' + U.esc(row.label) + '</b>' +
      '<span>' + U.esc(row.kind === 'group' ? QM.t('ledger.group') : row.reason || providerName(row.accountId)) + '</span></div>' +
      cells + rateHtml +
      '<span class="ledger-chev" aria-hidden="true">›</span></div>';

    return head + (expanded ? detailHtml(row) : '');
  }

  function fact(label, value, tone) {
    return '<div class="fact"><span>' + U.esc(label) + '</span><b' +
      (tone ? ' data-tone="' + U.esc(tone) + '"' : '') + '>' + U.esc(value) + '</b></div>';
  }

  function detailHtml(row) {
    var S = QM.S;
    var w = row.binding;
    var facts = '';
    if (w) {
      facts += fact(QM.t('ledger.value'), w.remainingText || (w.pct == null ? '—' : F.percentText(w.pct) + '%'),
        w.state === 'critical' || w.state === 'exhausted' ? 'critical' : w.state === 'low' ? 'low' : null);
      facts += fact(QM.t('ledger.reset'), w.resetText ? '↻' + w.resetText : QM.t('common.unknown'),
        w.resetText ? null : 'muted');
      facts += fact(QM.t('ledger.resetAbs'), w.resetAbs || QM.t('common.unknown'), w.resetAbs ? null : 'muted');
      facts += fact(QM.t('ledger.rateTier'),
        (w.rate != null ? w.rateText : QM.t('common.unknown')) + ' · ' + tierLabel(w.tier),
        w.tier === 'extreme' ? 'critical' : w.tier === 'fast' ? 'low' : null);
      var forecast;
      if (w.predictMin == null) forecast = QM.t('ledger.forecastNone');
      else {
        forecast = '≈' + F.span(w.predictMin * 60000) + ' · ' +
          (w.resetMin != null && w.predictMin < w.resetMin ? QM.t('ledger.forecastEarly') : QM.t('ledger.forecastLate'));
      }
      facts += fact(QM.t('ledger.forecast'), forecast);
    }
    var observed = row.observedAt ? Date.parse(row.observedAt) : null;
    facts += fact(QM.t('ledger.sampledAt'), observed ? F.clock(observed) : QM.t('common.unknown'),
      observed ? null : 'muted');
    facts += fact(QM.t('ledger.source'), providerName(row.accountId));
    var cache = row.status === 'stale_cache'
      ? (w && w.state === 'cached' ? QM.t('ledger.cacheFresh') : QM.t('ledger.cacheStale'))
      : QM.t('ledger.cacheNone');
    facts += fact(QM.t('ledger.cache'), cache);

    var chartId = 'detail-chart-' + U.uid('x');
    pendingCharts.push({
      id: chartId,
      opts: {
        series: row.windows.map(function (win) {
          return {
            id: row.id + ':' + win.key,
            label: win.label || win.key,
            color: rowColor(row),
            pts: (row.series[win.key] && row.series[win.key].pts) || [],
            forecast: (row.series[win.key] && row.series[win.key].forecast) || null,
            exhaustAt: (row.series[win.key] && row.series[win.key].exhaustAt) || null
          };
        }),
        now: S.now,
        threshold: S.settings.watch,
        height: 180,
        emptyText: QM.t('trend.noHistory')
      }
    });

    return '<div class="detail-wrap is-open"><div class="detail-inner"><div class="detail">' +
      '<div><h4>' + U.esc(QM.t('ledger.facts')) + '</h4><div class="facts">' + facts + '</div>' +
      '<div class="detail-actions">' +
      '<button type="button" class="btn btn-sm" data-display-toggle="' + U.esc(row.id) + '">' +
      U.esc(row.widget ? QM.t('ledger.hideInWidget') : QM.t('ledger.showInWidget')) + '</button>' +
      '<button type="button" class="btn btn-sm" data-goto-account="' + U.esc(row.accountId) + '">' +
      U.esc(QM.t('ledger.gotoAccount')) + '</button>' +
      '</div></div>' +
      '<div><h4>' + U.esc(QM.t('ledger.trend')) + '</h4><div id="' + chartId + '"></div></div>' +
      '</div></div></div>';
  }

  function ledgerHtml() {
    var S = QM.S;
    var rows = QM.visibleItems();
    if (!rows.length) {
      return '<div class="empty"><b>' + U.esc(QM.t('ledger.empty')) + '</b>' +
        '<button type="button" class="btn btn-primary" data-goto-accounts="1">' +
        U.esc(QM.t('ledger.emptyAction')) + '</button></div>';
    }
    var head = '<div class="ledger-head" role="row">' +
      '<span></span><span>' + U.esc(QM.t('ledger.account')) + '</span>' +
      '<span>5h</span><span>1w</span>' +
      (S.monthly ? '<span>1m</span>' : '<span></span>') +
      '<span>' + U.esc(QM.t('ledger.rate')) + '</span><span></span></div>';
    return '<div class="ledger" data-monthly="' + (S.monthly ? 'on' : 'off') + '">' + head +
      rows.map(rowHtml).join('') + '</div>';
  }

  /* ---------- 趋势 ---------- */

  function trendHtml() {
    var S = QM.S;
    var keys = ['5h', '1w'];
    var available = keys.filter(function (key) {
      return QM.visibleItems().some(function (row) {
        return row.windows.some(function (w) { return w.key === key; });
      });
    });
    if (available.indexOf(S.trendWindow) < 0) S.trendWindow = available[0] || '5h';
    var seg = '<div class="seg" role="group" aria-label="' + U.esc(QM.t('trend.window')) + '">' +
      available.map(function (key) {
        return '<button type="button" data-trend-window="' + key + '" aria-pressed="' +
          (S.trendWindow === key ? 'true' : 'false') + '">' + key + '</button>';
      }).join('') + '</div>';

    var series = QM.visibleItems().filter(function (row) {
      return row.windows.some(function (w) { return w.key === S.trendWindow; });
    }).map(function (row) {
      var src = row.series[S.trendWindow] || {};
      return {
        id: row.id,
        label: row.short || row.label,
        color: rowColor(row),
        pts: src.pts || [],
        forecast: src.forecast || null,
        exhaustAt: src.exhaustAt || null
      };
    });

    var chartId = 'trend-chart';
    pendingCharts.push({
      id: chartId,
      opts: { series: series, now: S.now, threshold: S.settings.watch, height: 220, emptyText: QM.t('trend.empty') }
    });

    return '<div class="card-head"><h2 class="card-title">' + U.esc(QM.t('trend.title')) + '</h2>' +
      '<span class="spacer"></span>' + seg + '</div>' +
      '<div id="' + chartId + '"></div>';
  }

  /* ---------- 余额 ---------- */

  function balanceHtml() {
    var rows = QM.visibleItems().filter(function (row) { return !!row.scalar; });
    if (!rows.length) return '';
    var body = rows.map(function (row) {
      var text = row.scalar.text || F.money(row.scalar) || '—';
      var changed = lastBalance[row.id] != null && lastBalance[row.id] !== text;
      lastBalance[row.id] = text;
      return '<div class="balance-row' + (changed ? ' is-flash' : '') + '">' +
        '<span>' + U.esc(row.label) + '</span><b class="num">' + U.esc(text) + '</b></div>';
    }).join('');
    return '<div class="balance-block"><h4 class="card-sub">' + U.esc(QM.t('ledger.balance')) + '</h4>' +
      body + '<p class="note">' + U.esc(QM.t('ledger.balanceNote')) + '</p></div>';
  }

  /* ---------- 渲染 ---------- */

  function render(el) {
    var S = QM.S;
    pendingCharts = [];
    var monthly = QM.anyMonthly() || QM.visibleItems().some(function (r) { return r.hasMonthly; });

    el.innerHTML = '<div class="page-head"><h1 class="page-title">' + U.esc(QM.t('tab.overview')) + '</h1>' +
      '<span class="page-sub">' + U.esc(QM.t('sample.pill')) + ' · ' + U.esc(F.clock(S.now)) + '</span></div>' +
      focusHtml() +
      '<div class="overview">' +
      '<div class="overview-col"><section class="card" aria-label="' + U.esc(QM.t('ledger.title')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(QM.t('ledger.title')) + '</h2>' +
      '<span class="spacer"></span>' +
      '<div class="ledger-tools">' +
      (monthly
        ? '<button type="button" class="switch" role="switch" data-toggle="monthly" aria-checked="' +
          (S.monthly ? 'true' : 'false') + '" aria-label="' + U.esc(QM.t('ledger.monthly')) + '"></button>' +
          '<span class="note">' + U.esc(QM.t('ledger.monthly')) + '</span>'
        : '') +
      '<button type="button" class="switch" role="switch" data-toggle="onlyWidget" aria-checked="' +
      (S.onlyWidget ? 'true' : 'false') + '" aria-label="' + U.esc(QM.t('ledger.onlyWidget')) + '"></button>' +
      '<span class="note">' + U.esc(QM.t('ledger.onlyWidget')) + '</span>' +
      '</div></div>' + ledgerHtml() + balanceHtml() + '</section></div>' +
      '<div class="overview-col"><section class="card" aria-label="' + U.esc(QM.t('trend.title')) + '">' +
      trendHtml() + '</section></div>' +
      '</div>';

    pendingCharts.forEach(function (item) {
      var host = document.getElementById(item.id);
      if (host) QM.chart.render(host, item.opts);
    });
    pendingCharts = [];
  }

  function reflow() {
    if (QM.S.page !== 'overview') return;
    var el = document.getElementById('page-overview');
    if (el && !el.hidden) render(el);
  }

  function toggleRow(id) {
    QM.S.expanded = QM.S.expanded === id ? null : id;
    QM.render();
    var again = document.querySelector('[data-row="' + id.replace(/"/g, '\\"') + '"]');
    if (again) again.focus({ preventScroll: true });
  }

  /* ---------- 整行拖拽换序 ---------- */
  /* 拖动中只改 DOM 顺序做跟手预览，不写宿主；松手才调用 moveDisplay（带 revision）。
   * 拖动期间 QM.S.dragging 为真，后台状态到达时不会重绘账本换掉目标行。 */

  var drag = null;
  var dragEndedAt = 0;
  var dragWired = false;

  function rowsIn(list) {
    return Array.prototype.filter.call(list.children, function (node) {
      return node.classList && node.classList.contains('ledger-row');
    });
  }

  function orderOf(list) {
    return rowsIn(list).map(function (row) { return row.getAttribute('data-row'); });
  }

  function nodesOf(row) {
    var next = row.nextElementSibling;
    return next && next.classList.contains('detail-wrap') ? [row, next] : [row];
  }

  /** 除被拖行以外的「行 + 它的详情」块，顺序就是当前可见顺序。 */
  function blocksIn(list, except) {
    return rowsIn(list).filter(function (row) { return row !== except; }).map(function (row) {
      return { row: row, nodes: nodesOf(row) };
    });
  }

  function place(list, nodes, blocks, index) {
    var ref = null;
    if (index < blocks.length) {
      ref = blocks[index].nodes[0];
    } else if (blocks.length) {
      var last = blocks[blocks.length - 1].nodes;
      ref = last[last.length - 1].nextSibling;
    }
    nodes.forEach(function (node) { list.insertBefore(node, ref); });
  }

  /** 指针在第几块之后：行跟着指针走，插入目标位置。 */
  function preview(list, row, y) {
    var blocks = blocksIn(list, row);
    var index = blocks.length;
    for (var i = 0; i < blocks.length; i++) {
      var rect = blocks[i].row.getBoundingClientRect();
      if (y < rect.top + rect.height / 2) { index = i; break; }
    }
    place(list, nodesOf(row), blocks, index);
  }

  function restore(d) {
    var byId = {};
    blocksIn(d.list, null).forEach(function (block) {
      byId[block.row.getAttribute('data-row')] = block;
    });
    d.original.forEach(function (id) {
      var block = byId[id];
      if (block) block.nodes.forEach(function (node) { d.list.appendChild(node); });
    });
  }

  function endDrag(commit) {
    if (!drag) return;
    var d = drag;
    drag = null;
    if (!d.active) return;
    d.list.classList.remove('is-reordering');
    d.row.classList.remove('is-dragging');
    QM.S.dragging = false;
    dragEndedAt = Date.now();

    var order = orderOf(d.list);
    if (!commit || order.join('\n') === d.original.join('\n')) {
      /* 取消或原地不动：恢复原位，不写宿主。 */
      restore(d);
      QM.render();
      return;
    }
    var at = order.indexOf(d.id);
    var nextId = order[at + 1] || null;
    var prevId = order[at - 1] || null;
    var anchor = nextId || prevId;
    if (!anchor) { QM.render(); return; }
    QM.api.moveDisplay(d.id, anchor, !!nextId).then(function (ok) {
      if (!ok) {
        QM.toast({
          text: QM.t('toast.failed') + (QM.S.commandError ? ' · ' + QM.S.commandError : ''),
          kind: 'error'
        });
      }
      QM.render();
    });
  }

  function onPointerDown(event) {
    if (event.button != null && event.button !== 0) return;
    if (event.target.closest('button, a, input, textarea, select')) return;
    var row = event.target.closest('.ledger-row');
    if (!row || !row.parentNode) return;
    drag = {
      id: row.getAttribute('data-row'),
      row: row,
      list: row.parentNode,
      startX: event.clientX,
      startY: event.clientY,
      original: orderOf(row.parentNode),
      active: false
    };
  }

  function onPointerMove(event) {
    if (!drag) return;
    if (!drag.active) {
      var dx = event.clientX - drag.startX;
      var dy = event.clientY - drag.startY;
      if (dx * dx + dy * dy < 36) return;
      drag.active = true;
      QM.S.dragging = true;
      drag.list.classList.add('is-reordering');
      drag.row.classList.add('is-dragging');
      var selection = window.getSelection && window.getSelection();
      if (selection && selection.removeAllRanges) selection.removeAllRanges();
    }
    preview(drag.list, drag.row, event.clientY);
  }

  function wireDrag(el) {
    el.addEventListener('pointerdown', onPointerDown);
    if (dragWired) return;
    dragWired = true;
    window.addEventListener('pointermove', onPointerMove);
    window.addEventListener('pointerup', function () { endDrag(true); });
    window.addEventListener('pointercancel', function () { endDrag(false); });
    document.addEventListener('keydown', function (event) {
      if (event.key === 'Escape' && drag) endDrag(false);
    });
  }

  function wire(el) {
    wireDrag(el);
    el.addEventListener('click', function (event) {
      /* 拖拽结束的那一下点击不是「打开详情」。 */
      if (Date.now() - dragEndedAt < 350) return;
      var toggle = event.target.closest('[data-toggle]');
      if (toggle) {
        var key = toggle.getAttribute('data-toggle');
        if (key === 'monthly') {
          QM.S.monthly = !QM.S.monthly;
          QM.writeSetting('overviewMonthly', QM.S.monthly);
          QM.render();
        } else if (key === 'onlyWidget') {
          QM.S.onlyWidget = !QM.S.onlyWidget;
          QM.render();
        }
        return;
      }
      var open = event.target.closest('[data-row-open]');
      if (open) { toggleRow(open.getAttribute('data-row-open')); return; }
      var display = event.target.closest('[data-display-toggle]');
      if (display) {
        var id = display.getAttribute('data-display-toggle');
        var row = (QM.view || []).filter(function (r) { return r.id === id; })[0];
        if (row) {
          QM.api.setDisplay(id, 'widget', !row.widget).then(function (ok) {
            if (!ok) QM.toast({ text: QM.t('toast.failed'), kind: 'error' });
          });
        }
        return;
      }
      var gotoAccount = event.target.closest('[data-goto-account]');
      if (gotoAccount) {
        QM.S.accountId = gotoAccount.getAttribute('data-goto-account');
        QM.pages.show('accounts');
        return;
      }
      if (event.target.closest('[data-goto-accounts]')) { QM.pages.show('accounts'); return; }
      var trendBtn = event.target.closest('[data-trend-window]');
      if (trendBtn) {
        QM.S.trendWindow = trendBtn.getAttribute('data-trend-window');
        QM.render();
        return;
      }
      var rowEl = event.target.closest('[data-row]');
      if (rowEl && !event.target.closest('button')) toggleRow(rowEl.getAttribute('data-row'));
    });

    el.addEventListener('keydown', function (event) {
      var rowEl = event.target.closest('[data-row]');
      if (!rowEl || event.target !== rowEl) return;
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        toggleRow(rowEl.getAttribute('data-row'));
      }
    });
  }

  QM.pageOverview = { render: render, wire: wire, reflow: reflow };
  QM.pages.register('overview', QM.pageOverview);
})();
