/* QuotaMochi · 悬浮窗五态复刻（主题页预览用）
 * 尺寸取自设计稿（窄 252 / 展开 330 / 展开+月度 430 / 球 72 / 把手 14×72）；
 * 真实窗口尺寸由 apps/native/src/appearance.rs 决定，这里只做外观复刻，不是原生像素级实现。
 * 复刻与真实悬浮窗共用同一份读数、状态与速率档位。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var U = QM.util, F = QM.format;

  var SHAPES = ['narrow', 'expanded', 'monthly', 'ball', 'handle'];

  function rowColor(row) {
    if (!row.color) return 'var(--acct-stone)';
    var pair = QM.color.derivePair(row.color);
    if (!pair) return 'var(--acct-stone)';
    return QM.S.mode === 'dark' ? pair.dark : pair.light;
  }

  function worstState(row) {
    var order = ['exhausted', 'critical', 'low', 'stale', 'cached', 'missing', 'pending', 'none', 'ok'];
    var best = 'ok';
    row.windows.forEach(function (w) {
      if (order.indexOf(w.state) < order.indexOf(best)) best = w.state;
    });
    if (best === 'ok' && row.status !== 'healthy') best = 'stale';
    return best;
  }

  /* ---------- 列按 window key 定死：缺某一窗的行留空位，1w 永远不挪到 5h 的位置 ---------- */
  /* 与原生悬浮窗、总览账本同一套固定窗口索引；只有所有账号都缺这一窗时，整列才隐去。 */

  var COLUMN_KEYS = ['5h', '1w', '1m'];

  function columnsFor(rows, shape) {
    var allowed = shape === 'monthly' ? COLUMN_KEYS : COLUMN_KEYS.slice(0, 2);
    return allowed.filter(function (key) {
      return rows.some(function (row) {
        return row.windows.some(function (w) { return w.key === key; });
      });
    });
  }

  function emptyCell(shape) {
    return shape === 'narrow'
      ? '<div class="replica-narrow-cell" data-empty="true"></div>'
      : '<div class="replica-exp-cell" data-empty="true"></div>';
  }

  function rowGrid(shape, count) {
    return 'grid-template-columns:' + (NAME_W[shape] || 72) + 'px repeat(' + count + ', minmax(0, 1fr))';
  }

  /** 列标题：与行同一套栅格，5h / 1w / 1m 固定不变（原生 draw_headers 同）。 */
  function captionsHtml(shape, columns) {
    if (!columns.length) return '';
    return '<div class="replica-captions" data-shape="' + shape + '" style="' + rowGrid(shape, columns.length) + '">' +
      '<span></span>' + columns.map(function (key) { return '<span>' + U.esc(key) + '</span>'; }).join('') +
      '</div>';
  }

  function narrowCell(w) {
    var pct = w.pct == null ? 0 : U.clamp(w.pct, 0, 100);
    var valueText = w.remainingText || (w.pct == null ? '—' : F.percentText(w.pct) + '%');
    var parts = /^(.*?)(%| tokens| 次| credits)$/.exec(valueText);
    /* 窄格里放不下「读数 + 条 + 恢复时间」一行：读数与恢复时间各占半行，细条在格内第二行。
     * 三样东西都在同一格里，不挤到上一行或下一行。 */
    return '<div class="replica-narrow-cell">' +
      '<div class="replica-narrow-top">' +
      '<span class="replica-narrow-value num" data-reading data-state="' + U.esc(w.state) + '">' +
      U.esc(parts ? parts[1] : valueText) + (parts ? '<small>' + U.esc(parts[2].trim()) + '</small>' : '') +
      '</span>' +
      '<span class="replica-time num">' + U.esc(QM.S.settings.showReset ? (w.resetText || '—') : '') + '</span>' +
      '</div>' +
      QM.meter.html({ pct: pct, state: w.state, tier: w.tier, key: 'rep:' + w.rateKey }) +
      '</div>';
  }

  function expandedCell(w) {
    var valueText = w.remainingText || (w.pct == null ? '—' : F.percentText(w.pct) + '%');
    var parts = /^(.*?)(%| tokens| 次| credits)$/.exec(valueText);
    return '<div class="replica-exp-cell">' +
      '<div class="replica-exp-top"><span class="num" data-reading data-state="' + U.esc(w.state) + '">' +
      U.esc(parts ? parts[1] : valueText) + (parts ? '<small>' + U.esc(parts[2].trim()) + '</small>' : '') +
      '</span><span class="t num">' + U.esc(QM.S.settings.showReset ? (w.resetText || '—') : '') + '</span></div>' +
      QM.meter.html({ pct: w.pct, state: w.state, tier: w.tier, key: 'rep:' + w.rateKey }) +
      '<div class="replica-exp-meta">' + U.esc((w.meta && w.meta.text) || '') + '</div>' +
      '</div>';
  }

  function balanceRow(row) {
    var text = row.scalar ? (row.scalar.text || F.money(row.scalar) || '—') : '—';
    return '<div class="replica-balance"><span>' + U.esc(row.short || row.label) + '</span><b class="num">' +
      U.esc(text) + '</b></div>';
  }

  function ringSvg(row, size) {
    var w = row.binding || row.windows[0];
    var pct = w && w.pct != null ? U.clamp(w.pct, 0, 100) : 0;
    var state = w ? w.state : 'none';
    var r = (size - 10) / 2;
    var c = 2 * Math.PI * r;
    var dash = c * (pct / 100);
    var stroke = QM.meter.quotaColor(state);
    var edge = QM.meter.edgeColor(state, w ? w.tier : 'rest');
    return '<svg class="replica-ball" viewBox="0 0 ' + size + ' ' + size + '" role="img" aria-label="' +
      U.esc((row.short || row.label) + ' ' + (w ? F.percentText(w.pct) + '%' : '—')) + '">' +
      '<circle cx="' + size / 2 + '" cy="' + size / 2 + '" r="' + r + '" fill="none" stroke="var(--sunken)" stroke-width="4"/>' +
      '<circle cx="' + size / 2 + '" cy="' + size / 2 + '" r="' + r + '" fill="none" stroke="' + U.esc(stroke) +
      '" stroke-width="4" stroke-linecap="round" stroke-dasharray="' + dash.toFixed(2) + ' ' + c.toFixed(2) +
      '" transform="rotate(-90 ' + size / 2 + ' ' + size / 2 + ')"/>' +
      '<circle cx="' + (size / 2 + r) + '" cy="' + size / 2 + '" r="1.5" fill="' + U.esc(edge) +
      '" transform="rotate(' + (pct * 3.6 - 90) + ' ' + size / 2 + ' ' + size / 2 + ')"/>' +
      '<text x="' + size / 2 + '" y="' + (size / 2 + 4) + '" text-anchor="middle" font-size="15" font-weight="600" fill="var(--ink)">' +
      U.esc(w && w.pct != null ? F.percentText(w.pct) : '—') + '</text></svg>';
  }

  /* ---------- 名称列：与原生同宽，放不下就明确截断 ---------- */
  /* 原生 widget_view::name_width：窄 48 / 展开 72；宽度 < 365 时用短名（row_label 的 compact）。 */

  var NAME_W = { narrow: 48, expanded: 72, monthly: 72 };
  var NAME_CHROME = 8; /* 3px 色条 + 4px 间距 + 1px 余量 */
  var probe = null;

  function measure(text) {
    if (typeof document === 'undefined' || !document.body) return text.length * 7;
    if (!probe) {
      probe = document.createElement('span');
      probe.style.cssText = 'position:absolute;visibility:hidden;white-space:nowrap;' +
        'left:-9999px;top:0;font-weight:600;font-size:var(--t-meta)';
      document.body.appendChild(probe);
    }
    probe.textContent = text;
    return probe.getBoundingClientRect().width;
  }

  /** 放不下时截断并加省略号；原值留在 title 里可查。 */
  function fitName(label, width) {
    if (measure(label) <= width) return label;
    var ellipsis = '…';
    var lo = 0;
    var hi = label.length;
    while (lo < hi) {
      var mid = Math.ceil((lo + hi) / 2);
      if (measure(label.slice(0, mid) + ellipsis) <= width) lo = mid; else hi = mid - 1;
    }
    return label.slice(0, lo) + ellipsis;
  }

  function nameHtml(row, shape) {
    var width = (NAME_W[shape] || 72) - NAME_CHROME;
    var full = shape === 'monthly' ? row.label : (row.short || row.label);
    return '<div class="replica-name" title="' + U.esc(full) + '"><i></i>' +
      U.esc(fitName(full, width)) + '</div>';
  }

  function html(shape, rows) {
    var list = rows;
    if (!list.length) {
      return '<div class="replica" data-shape="' + shape + '"><p class="note">' +
        U.esc(QM.t('replica.noData')) + '</p></div>';
    }
    if (shape === 'ball') {
      var top = list.slice().sort(function (a, b) { return a.risk - b.risk; })[0];
      return '<div class="replica" data-shape="ball">' + ringSvg(top, 56) + '</div>';
    }
    if (shape === 'handle') {
      var dots = list.slice(0, 6).map(function (row) {
        return '<span class="handle-dot" data-state="' + U.esc(worstState(row)) + '" title="' +
          U.esc(row.label) + '"></span>';
      }).join('');
      return '<div class="replica" data-shape="handle" role="img" aria-label="' +
        U.esc(list.map(function (r) { return r.label + ' ' + QM.t('state.' + worstState(r)); }).join('，')) +
        '"><div class="replica-handle"><div class="handle-dots">' + dots + '</div></div></div>';
    }


    /* 列由 window key 决定，并且按可见行里实际出现过的窗来定：没有账号带 1m 时，
     * 月度预览不凭空多一列；只要有一个账号带 1m，其他缺它的行就在那一列留空位。 */
    var columns = columnsFor(list, shape);
    var grid = rowGrid(shape, columns.length);
    var body = list.map(function (row) {
      if (row.scalar) return balanceRow(row);
      var cells = columns.map(function (key) {
        var w = row.windows.filter(function (x) { return x.key === key; })[0];
        if (!w) return emptyCell(shape);
        return shape === 'narrow' ? narrowCell(w) : expandedCell(w);
      }).join('');
      return '<div class="replica-row" data-shape="' + shape + '" style="--acct:' + U.esc(rowColor(row)) +
        ';' + grid + '">' + nameHtml(row, shape) + cells + '</div>';
    }).join('');

    return '<div class="replica" data-shape="' + shape + '">' +
      captionsHtml(shape, columns) + '<div class="replica-grid">' + body + '</div></div>';
  }

  function render(el, shape) {
    if (!el) return;
    var rows = QM.widgetItems();
    el.innerHTML = html(shape, rows);
  }

  QM.preview = {
    SHAPES: SHAPES,
    render: render,
    html: html,
    rowColor: rowColor,
    worstState: worstState
  };
})();
