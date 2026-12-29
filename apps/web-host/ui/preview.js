/* QuotaMochi · 悬浮窗五态 1:1 复刻（主题页预览用）
 * 逻辑尺寸与原生常量对齐：窄 252 / 展开 344 / 展开+月度 428 / 球 56 / 把手 14×72。
 * 与原生悬浮窗共享同一份读数、状态、速率档位、6 段多账号球环与积分池底部条。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var U = QM.util, F = QM.format;

  var SHAPES = ['narrow', 'expanded', 'monthly', 'ball', 'handle'];
  var UNIT_RE = /^(.*?)(%| tokens| 次| credits| req)$/;
  var COLUMN_KEYS = ['5h', '1w', '1m'];
  var NAME_W = { narrow: 48, expanded: 72, monthly: 72 };
  var NAME_CHROME = 6; /* 共享 6px 左对齐脊线（含可选 2px 色条） */

  function rowColor(row) {
    if (!row.color) return 'var(--acct-stone)';
    var pair = QM.color.derivePair(row.color);
    if (!pair) return 'var(--acct-stone)';
    return QM.S.mode === 'dark' ? pair.dark : pair.light;
  }

  function worstState(row) {
    var order = ['exhausted', 'critical', 'low', 'stale', 'cached', 'missing', 'pending', 'none', 'ok'];
    var best = 'ok';
    (row.windows || []).forEach(function (w) {
      if (order.indexOf(w.state) < order.indexOf(best)) best = w.state;
    });
    if (best === 'ok' && row.status !== 'healthy') best = 'stale';
    return best;
  }

  function hasCritical(row) {
    return row.status === 'healthy' && (row.windows || []).some(function (w) {
      return w.state === 'critical' || w.state === 'exhausted';
    });
  }

  function poolAccent(provider) {
    if (provider === 'openai-credits') return 'var(--cp-openai)';
    if (provider === 'workbuddy' || provider === 'workbuddy-ai' || provider === 'workbuddy-cn') return 'var(--cp-workbuddy)';
    if (provider === 'trae' || provider === 'trae-ai' || provider === 'trae-ai-credits' ||
      provider === 'trae-cn' || provider === 'trae-cn-credits') return 'var(--cp-trae)';
    return 'var(--accent)';
  }

  /* ---------- 列按 window key 定死：缺某一窗的行留空位，1w 永远不挪到 5h 的位置 ---------- */

  function columnsFor(rows, shape) {
    var allowed = shape === 'monthly' ? COLUMN_KEYS : COLUMN_KEYS.slice(0, 2);
    return allowed.filter(function (key) {
      return rows.some(function (row) {
        return (row.windows || []).some(function (w) { return w.key === key; });
      });
    });
  }

  function emptyCell(shape) {
    return shape === 'narrow'
      ? '<div class="replica-narrow-cell" data-empty="true"></div>'
      : '<div class="replica-exp-cell" data-empty="true"></div>';
  }

  function rowGrid(shape, count) {
    return 'grid-template-columns:' + (NAME_W[shape] || 72) + 'px repeat(' + Math.max(1, count) + ', minmax(0, 1fr))';
  }

  function splitReading(text) {
    var m = UNIT_RE.exec(String(text || ''));
    return m
      ? U.esc(m[1]) + '<small>' + U.esc(m[2].trim()) + '</small>'
      : U.esc(text);
  }

  /** 列标题：含底部分割细线、左侧演示/新鲜度槽位与右上角 ··· 指示（匹配原生 header）。 */
  function captionsHtml(shape, columns) {
    if (!columns.length) return '';
    var S = QM.S;
    var leftHtml = '<span class="replica-cap-left"></span>';
    if (S.synthetic) {
      leftHtml = '<span class="replica-cap-left replica-cap-demo">' +
        U.esc(QM.tr('演示', 'Demo')) + '</span>';
    } else if (shape !== 'narrow') {
      var info = QM.pages && QM.pages.sampleInfo ? QM.pages.sampleInfo() : null;
      var age = info && info.newest != null ? F.ago(info.newest, S.now) : null;
      var fresh = age == null ? '' : (S.lang === 'en' ? age + ' ago' : age + '前');
      leftHtml = '<span class="replica-cap-left">' + U.esc(fresh) + '</span>';
    }
    var more = '<span class="replica-more" aria-hidden="true"><i></i><i></i><i></i></span>';
    return '<div class="replica-captions" data-shape="' + shape + '" style="' + rowGrid(shape, columns.length) + '">' +
      leftHtml + columns.map(function (key) { return '<span>' + U.esc(key) + '</span>'; }).join('') +
      more + '</div>';
  }

  function narrowCell(w) {
    var pct = w.pct == null ? 0 : U.clamp(w.pct, 0, 100);
    var valueText = w.remainingText || (w.pct == null ? '—' : F.percentText(w.pct) + '%');
    return '<div class="replica-narrow-cell">' +
      '<div class="replica-narrow-top">' +
      '<span class="replica-narrow-value num" data-reading data-state="' + U.esc(w.state) + '">' +
      splitReading(valueText) + '</span>' +
      '<span class="replica-time num">' + U.esc(QM.S.settings.showReset ? (w.resetText || '—') : '') + '</span>' +
      '</div>' +
      QM.meter.html({ pct: pct, state: w.state, tier: w.tier, key: 'rep:' + w.rateKey }) +
      '</div>';
  }

  function expandedCell(w) {
    var valueText = w.remainingText || (w.pct == null ? '—' : F.percentText(w.pct) + '%');
    return '<div class="replica-exp-cell">' +
      '<div class="replica-exp-top"><span class="num" data-reading data-state="' + U.esc(w.state) + '">' +
      splitReading(valueText) + '</span><span class="t num">' +
      U.esc(QM.S.settings.showReset ? (w.resetText || '—') : '') + '</span></div>' +
      QM.meter.html({ pct: w.pct, state: w.state, tier: w.tier, key: 'rep:' + w.rateKey }) +
      '<div class="replica-exp-meta">' + U.esc((w.meta && w.meta.text) || '') + '</div>' +
      '</div>';
  }

  function balanceRow(row, shape) {
    var text = row.scalar ? (row.scalar.text || F.money(row.scalar) || '—') : '—';
    var grid = 'grid-template-columns:' + (NAME_W[shape] || 72) + 'px minmax(0, 1fr)';
    return '<div class="replica-balance" style="--acct:' + U.esc(rowColor(row)) + ';' + grid + '">' +
      nameHtml(row, shape) + '<b class="num">' + U.esc(text) + '</b></div>';
  }

  /* ---------- 悬浮球：原生 6 段多账号 SVG 环 + 堆叠中心读数（draw_ball 1:1） ---------- */

  function arcPath(cx, cy, r, from, to) {
    var span = to - from;
    if (span <= 0.001) return '';
    if (span >= Math.PI * 2 - 0.001) span = Math.PI * 2 - 0.001;
    var a0 = -Math.PI / 2 + from;
    var a1 = a0 + span;
    var x0 = cx + Math.cos(a0) * r;
    var y0 = cy + Math.sin(a0) * r;
    var x1 = cx + Math.cos(a1) * r;
    var y1 = cy + Math.sin(a1) * r;
    var large = span > Math.PI ? 1 : 0;
    return 'M' + x0.toFixed(2) + ' ' + y0.toFixed(2) +
      ' A' + r.toFixed(2) + ' ' + r.toFixed(2) + ' 0 ' + large + ' 1 ' +
      x1.toFixed(2) + ' ' + y1.toFixed(2);
  }

  function ringSvg(rows, size) {
    var s = size || 56;
    var c = s / 2;
    var thickness = Math.max(2, s * 0.07);
    var outer = s * 0.5 - thickness * 0.5;
    var inner = outer - thickness * 0.5;

    var entries = [];
    (rows || []).forEach(function (row) {
      var best = null;
      (row.windows || []).forEach(function (w) {
        if (w.pct == null || !isFinite(w.pct)) return;
        if (!best || w.pct < best.pct) best = w;
      });
      if (best) entries.push({ pct: best.pct, row: row, w: best });
    });

    var segments = entries.map(function (item) {
      return {
        ratio: U.clamp(item.pct, 0, 100),
        fill: item.row.color ? rowColor(item.row) : QM.meter.quotaColor('ok'),
        exhausted: item.pct <= 0,
        overflow: false
      };
    });
    if (segments.length > 6) {
      segments = segments.slice(0, 5);
      segments.push({ ratio: 0, fill: 'var(--ink-3)', exhausted: false, overflow: true });
    }

    var arcs = '';
    if (segments.length) {
      var count = segments.length;
      var gap = 3 * Math.PI / 180;
      var span = (Math.PI * 2 - gap * count) / count;
      for (var i = 0; i < count; i++) {
        var seg = segments[i];
        var from = i * (span + gap);
        var to = from + span;
        arcs += '<path d="' + arcPath(c, c, outer, from, to) +
          '" fill="none" stroke="var(--sunken)" stroke-width="' + thickness.toFixed(2) + '"/>';
        if (seg.overflow) {
          var dotR = Math.max(0.8, thickness * 0.28);
          for (var step = 0; step < 3; step++) {
            var da = -Math.PI / 2 + from + span * (0.25 + 0.25 * step);
            arcs += '<circle cx="' + (c + Math.cos(da) * outer).toFixed(2) +
              '" cy="' + (c + Math.sin(da) * outer).toFixed(2) +
              '" r="' + dotR.toFixed(2) + '" fill="var(--ink-3)"/>';
          }
        } else if (seg.exhausted) {
          var rungs = Math.max(2, Math.min(12, Math.floor(span * outer / 4)));
          for (var r = 0; r < rungs; r++) {
            var ra = -Math.PI / 2 + from + span * (r + 0.5) / rungs;
            var cos = Math.cos(ra), sin = Math.sin(ra);
            arcs += '<line x1="' + (c + cos * (outer - thickness * 0.5)).toFixed(2) +
              '" y1="' + (c + sin * (outer - thickness * 0.5)).toFixed(2) +
              '" x2="' + (c + cos * (outer + thickness * 0.5)).toFixed(2) +
              '" y2="' + (c + sin * (outer + thickness * 0.5)).toFixed(2) +
              '" stroke="var(--ink-3)" stroke-width="1"/>';
          }
        } else if (seg.ratio > 0) {
          arcs += '<path d="' + arcPath(c, c, outer, from, from + span * (seg.ratio / 100)) +
            '" fill="none" stroke="' + U.esc(seg.fill) +
            '" stroke-width="' + thickness.toFixed(2) + '"/>';
        }
      }
    } else {
      arcs = '<circle cx="' + c + '" cy="' + c + '" r="' + outer.toFixed(2) +
        '" fill="none" stroke="var(--sunken)" stroke-width="' + thickness.toFixed(2) + '"/>';
    }

    var shown = entries.slice().sort(function (a, b) { return a.pct - b.pct; })[0] || null;
    var valSize = Math.min(22, Math.max(11, 20 * s / 72));
    var subSize = Math.min(12, Math.max(7.5, 10 * s / 72));
    var centerText = '';
    var ariaLabel = QM.t('replica.noData');
    if (shown) {
      var st = shown.w.state;
      var valFill = (st === 'critical' || st === 'exhausted') ? 'var(--critical)'
        : st === 'low' ? 'var(--low)' : 'var(--ink)';
      var pctStr = F.percentText(shown.pct) + '%';
      var rawShort = shown.row.short || shown.row.label || '';
      var ascii = rawShort.replace(/[^\x20-\x7E]/g, '').trim().slice(0, 4);
      var subLabel = ascii ? (shown.w.key + '·' + ascii) : shown.w.key;
      ariaLabel = (shown.row.short || shown.row.label) + ' ' + pctStr + ' ' + subLabel;
      centerText =
        '<text x="' + c + '" y="' + (c - inner * 0.14).toFixed(1) +
        '" text-anchor="middle" dominant-baseline="central" font-size="' + valSize.toFixed(1) +
        '" font-weight="700" fill="' + valFill + '" class="num">' + U.esc(pctStr) + '</text>' +
        '<text x="' + c + '" y="' + (c + inner * 0.42).toFixed(1) +
        '" text-anchor="middle" dominant-baseline="central" font-size="' + subSize.toFixed(1) +
        '" font-weight="600" fill="var(--ink-2)">' + U.esc(subLabel) + '</text>';
    } else {
      centerText = '<text x="' + c + '" y="' + c +
        '" text-anchor="middle" dominant-baseline="central" font-size="14" font-weight="600" fill="var(--ink-3)">—</text>';
    }

    return '<svg class="replica-ball" viewBox="0 0 ' + s + ' ' + s + '" role="img" aria-label="' + U.esc(ariaLabel) + '">' +
      '<circle cx="' + c + '" cy="' + c + '" r="' + inner.toFixed(2) + '" fill="var(--surface)"/>' +
      arcs +
      '<circle cx="' + c + '" cy="' + c + '" r="' + (s * 0.5 - 0.5).toFixed(2) +
      '" fill="none" stroke="var(--hairline-strong)" stroke-width="1"/>' +
      centerText + '</svg>';
  }

  /* ---------- 积分池底部条（匹配原生 credit_pool_rows 3 区 22px HUD 行） ---------- */

  function widgetCreditPools() {
    var S = QM.S;
    var list = (S.creditPools && S.creditPools.length) ? S.creditPools
      : (S.hostData && S.hostData.creditPools && S.hostData.creditPools.length) ? S.hostData.creditPools
      : (S.synthetic && QM.fixtures && QM.fixtures.creditPools) ? QM.fixtures.creditPools
      : null;
    if (list && list.length) {
      return list.filter(function (pool) {
        if (!pool || pool.widget === false) return false;
        var ev = pool.evaluated || pool;
        return ev.remainingMinor != null || ev.remainingTextZh || ev.remainingTextEn ||
          pool.syncStatus === 'auth_required' || !!pool.error;
      });
    }
    /* 向后兼容旧字段 openaiGrant / openaiSync */
    var g = S.openaiGrant, sync = S.openaiSync;
    if (g && sync && sync.widget && g.remainingCents != null) {
      var amt = '$' + (g.remainingCents / 100).toFixed(2);
      var exhausted = g.remainingCents <= 0;
      return [{
        poolId: 'openai-credits',
        provider: 'openai-credits',
        label: 'OpenAI API',
        shortLabel: 'OA',
        widget: true,
        syncStatus: sync.error ? 'offline' : (sync.enabled ? 'synced' : 'idle'),
        remainingMinor: g.remainingCents,
        remainingTextZh: amt,
        remainingTextEn: amt,
        exhausted: exhausted,
        urgency: exhausted ? 'exhausted' : (g.expiresOn ? 'normal' : 'unknown'),
        stale: !g.automatic || !sync.enabled || !!sync.error,
        nearestExpiry: g.expiresOn ? {
          expiry: { kind: 'date', date: g.expiresOn },
          expiringMinor: g.expiringCents != null ? g.expiringCents : g.remainingCents,
          daysLeft: null,
          partial: g.expiringCents != null && g.expiringCents < g.remainingCents
        } : null
      }];
    }
    return [];
  }

  function formatMmDd(expiry) {
    if (!expiry) return '';
    var raw = expiry.date || expiry.at || (typeof expiry === 'string' ? expiry : '');
    var m = /\d{4}-(\d{2})-(\d{2})/.exec(raw);
    return m ? (m[1] + '-' + m[2]) : '';
  }

  function creditPillInfo(pool) {
    var ev = pool.evaluated || pool;
    var en = QM.S.lang === 'en';
    var syncStatus = pool.syncStatus || '';
    var urgency = ev.urgency || 'unknown';
    var freshness = ev.freshness || '';
    var ne = ev.nearestExpiry || null;
    if (syncStatus === 'auth_required') {
      return { tone: 'auth', text: en ? 'Auth' : '需登录' };
    }
    if (ev.stale || freshness === 'stale_offline' || freshness === 'stale_age' || freshness === 'stale_past_expiry') {
      return { tone: 'stale', text: en ? 'Last' : '上次' };
    }
    if (ev.exhausted || urgency === 'exhausted') {
      return { tone: 'exhausted', text: en ? 'Empty' : '已用尽' };
    }
    if (urgency === 'expired') {
      return { tone: 'expired', text: en ? 'Expired' : '已到期' };
    }
    if (urgency === 'urgent') {
      var d0 = ne && ne.daysLeft != null && ne.daysLeft <= 0;
      return { tone: 'urgent', text: d0 ? (en ? 'Due today' : '今日到期') : (en ? 'Due 1d' : '明到期') };
    }
    if (urgency === 'soon') {
      var days = ne && ne.daysLeft != null ? Math.max(1, Math.round(ne.daysLeft)) : 7;
      return { tone: 'soon', text: en ? ('Exp ' + days + 'd') : (days + '天到期') };
    }
    if (urgency === 'perpetual') {
      return { tone: 'perpetual', text: en ? 'No exp' : '永久' };
    }
    var mmdd = ne ? formatMmDd(ne.expiry) : '';
    if (mmdd) {
      var partial = !!(ne && ne.partial);
      return {
        tone: 'normal',
        text: en ? ((partial ? '1st ' : 'Exp ') + mmdd) : ((partial ? '近 ' : '到期 ') + mmdd)
      };
    }
    return { tone: 'unknown', text: en ? 'No date' : '到期未知' };
  }

  function creditFooterHtml(shape, pools, hasRows) {
    if (!pools.length) return '';
    var en = QM.S.lang === 'en';
    var nameW = NAME_W[shape] || 72;
    var narrow = shape === 'narrow';
    var maxRows = 3;
    var shown = pools.slice(0, maxRows);
    var extra = pools.length - shown.length;
    var grid = 'grid-template-columns:' + nameW + 'px auto minmax(0, 1fr)';

    var rowsHtml = shown.map(function (pool) {
      var ev = pool.evaluated || pool;
      var accent = poolAccent(pool.provider || pool.poolId);
      var rawName = narrow
        ? (pool.shortLabel || pool.label)
        : (pool.provider === 'openai-credits' && pool.label === 'OpenAI API' ? 'OpenAI' : (pool.label || pool.shortLabel));
      var amount = (en ? (ev.remainingTextEn || ev.remainingTextZh) : (ev.remainingTextZh || ev.remainingTextEn)) || '—';
      var pill = creditPillInfo(pool);
      var amtState = (ev.exhausted || ev.urgency === 'exhausted') ? 'exhausted'
        : ev.urgency === 'urgent' ? 'urgent'
        : ev.stale ? 'stale' : '';
      return '<div class="replica-cp-row" style="' + grid + '">' +
        '<div class="replica-name" title="' + U.esc(pool.label || rawName) + '">' +
        '<i class="replica-spine" style="--acct:' + U.esc(accent) + '"></i>' +
        '<span>' + U.esc(fitName(rawName, nameW - NAME_CHROME)) + '</span></div>' +
        '<span class="replica-cp-amt num"' + (amtState ? ' data-state="' + amtState + '"' : '') + '>' +
        U.esc(amount) + '</span>' +
        '<span class="replica-cp-pill" data-tone="' + U.esc(pill.tone) + '">' + U.esc(pill.text) + '</span>' +
        '</div>';
    }).join('');

    if (extra > 0) {
      rowsHtml += '<div class="replica-cp-row" style="' + grid + '">' +
        '<div class="replica-name"><span class="muted">+' + extra + '</span></div>' +
        '<span></span><span class="replica-cp-pill" data-tone="unknown">' +
        U.esc(en ? ('+' + extra + ' pools') : ('另有 ' + extra + ' 个积分池')) + '</span></div>';
    }

    return '<div class="replica-credits' + (hasRows ? '' : ' is-solo') + '">' + rowsHtml + '</div>';
  }

  /* ---------- 名称列：与原生同宽，放不下就明确截断 ---------- */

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
    var crit = hasCritical(row);
    var spine = crit
      ? '<i class="replica-spine is-critical"></i>'
      : (row.color ? '<i class="replica-spine"></i>' : '');
    return '<div class="replica-name" title="' + U.esc(full) + '">' + spine +
      '<span>' + U.esc(fitName(full, width)) + '</span></div>';
  }

  function html(shape, rows) {
    var list = rows || [];
    var pools = widgetCreditPools();
    if (!list.length && !pools.length) {
      return '<div class="replica" data-shape="' + shape + '"><p class="note">' +
        U.esc(QM.t('replica.noData')) + '</p></div>';
    }
    if (shape === 'ball') {
      return '<div class="replica" data-shape="ball">' + ringSvg(list, 56) + '</div>';
    }
    if (shape === 'handle') {
      var dots = list.slice(0, 6).map(function (row) {
        return '<span class="handle-dot" data-state="' + U.esc(worstState(row)) + '" style="--acct:' +
          U.esc(row.color ? rowColor(row) : 'var(--accent)') + '" title="' +
          U.esc(row.label) + '"></span>';
      }).join('');
      return '<div class="replica" data-shape="handle" role="img" aria-label="' +
        U.esc(list.map(function (r) { return r.label + ' ' + QM.t('state.' + worstState(r)); }).join('，')) +
        '"><div class="replica-handle"><div class="handle-dots">' + dots + '</div></div></div>';
    }

    var columns = columnsFor(list, shape);
    var grid = rowGrid(shape, columns.length);
    var body = list.map(function (row) {
      if (row.scalar) return balanceRow(row, shape);
      var cells = columns.map(function (key) {
        var w = (row.windows || []).filter(function (x) { return x.key === key; })[0];
        if (!w) return emptyCell(shape);
        return shape === 'narrow' ? narrowCell(w) : expandedCell(w);
      }).join('');
      return '<div class="replica-row" data-shape="' + shape + '" style="--acct:' + U.esc(rowColor(row)) +
        ';' + grid + '">' + nameHtml(row, shape) + cells + '</div>';
    }).join('');

    var hasRows = list.length > 0;
    return '<div class="replica" data-shape="' + shape + '">' +
      (hasRows ? captionsHtml(shape, columns) + '<div class="replica-grid">' + body + '</div>' : '') +
      creditFooterHtml(shape, pools, hasRows) + '</div>';
  }

  /** 试播更新 [data-reading].textContent 时保留 <small> 单位标签。 */
  function bindReadingSpans(el) {
    if (typeof Object.defineProperty !== 'function' || typeof Node === 'undefined') return;
    var desc = Object.getOwnPropertyDescriptor(Node.prototype, 'textContent');
    if (!desc || !desc.set) return;
    var nodes = el.querySelectorAll('[data-reading]');
    for (var i = 0; i < nodes.length; i++) {
      (function (node) {
        Object.defineProperty(node, 'textContent', {
          configurable: true,
          get: function () { return desc.get.call(this); },
          set: function (val) {
            var m = UNIT_RE.exec(String(val));
            if (m) {
              this.innerHTML = U.esc(m[1]) + '<small>' + U.esc(m[2].trim()) + '</small>';
            } else {
              desc.set.call(this, val);
            }
          }
        });
      })(nodes[i]);
    }
  }

  function render(el, shape) {
    if (!el) return;
    var rows = QM.widgetItems();
    el.innerHTML = html(shape, rows);
    bindReadingSpans(el);
  }

  QM.preview = {
    SHAPES: SHAPES,
    render: render,
    html: html,
    rowColor: rowColor,
    worstState: worstState,
    creditPools: widgetCreditPools,
    poolAccent: poolAccent
  };
})();
