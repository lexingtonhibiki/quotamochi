/* QuotaMochi · 悬浮窗五态 1:1 复刻（主题页预览用）
 * 逻辑尺寸与原生常量对齐：窄 252 / 展开 344 / 展开+月度 428 / 球 72（60px 表盘 + 6px 透明边距） / 把手 14×72。
 * 与原生悬浮窗共享同一份读数、状态、速率档位、无边框统一单环悬浮球与积分池底部条（上限 4 行）。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var U = QM.util, F = QM.format;

  var SHAPES = ['narrow', 'expanded', 'monthly', 'ball', 'handle'];
  var UNIT_RE = /^(.*?)(%| tokens| 次| credits| req)$/;
  var DATA_IMG_RE = /^data:image\/(?:png|jpeg|webp);base64,[A-Za-z0-9+/=]+$/;
  var COLUMN_KEYS = ['5h', '1w', '1m'];
  var NAME_W = { narrow: 48, expanded: 72, monthly: 72 };
  var NAME_CHROME = 6; /* 共享 6px 左对齐脊线（含可选 2px 色条） */
  var MAX_WIDGET_CREDIT_POOLS = 4; /* 对齐 Rust appearance.rs::MAX_WIDGET_CREDIT_POOLS */
  var ORB_CANVAS = 72;
  var ORB_CORE_R = 29.8;
  var ORB_RING_R = 25.2;
  var ORB_RING_T = 3.5;
  var ORB_PEARL_ARC_R = 19.2;
  var ORB_PEARL_PITCH = 11.5 * Math.PI / 180;
  var MAX_ORB_PEARLS = 6;
  var PROVIDER_GLYPHS = {
    'codex': 'CX',
    'antigravity': 'AG',
    'opencode-go': 'GO',
    'opendesign': 'OD',
    'command-code': 'CC',
    'claude-code': 'CL',
    'deepseek': 'DS'
  };
  var orbSeq = 0;

  function isZhLang() {
    var lang = String((QM.S && QM.S.lang) || QM.lang || '').toLowerCase();
    return !lang || lang === 'zh' || lang.indexOf('zh-') === 0;
  }

  function tk(key, vars, zhFallback, enFallback) {
    if (QM.i18nHas && QM.i18nHas(key)) return QM.t(key, vars);
    var raw = isZhLang() ? zhFallback : enFallback;
    return U && U.fill ? U.fill(raw, vars) : raw;
  }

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
        U.esc(tk('chrome.demo.short', null, '演示', 'Demo')) + '</span>';
    } else if (shape !== 'narrow') {
      var info = QM.pages && QM.pages.sampleInfo ? QM.pages.sampleInfo() : null;
      var age = info && info.newest != null ? F.ago(info.newest, S.now) : null;
      var fresh = age == null ? '' : tk('sample.agoShort', { t: age }, age + '前', age + ' ago');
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

  /* ---------- 悬浮球：无边框 72×72 SVG 表盘（对齐原生 apps/native/src/ui/orb.rs） ---------- */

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

  function orbGlyph(row) {
    var rawShort = String((row && (row.short || row.label)) || '').trim();
    var ascii = rawShort.replace(/[^\x20-\x7E]/g, '').trim().slice(0, 4);
    if (ascii) return ascii;
    var pid = row && row.provider;
    if (pid && PROVIDER_GLYPHS[pid]) return PROVIDER_GLYPHS[pid];
    var providers = (QM.S && QM.S.providers) || [];
    for (var i = 0; i < providers.length; i++) {
      if (providers[i].id === pid && providers[i].code) {
        return String(providers[i].code).slice(0, 4);
      }
    }
    return rawShort.slice(0, 3);
  }

  function orbToneOf(entry) {
    if (!entry || !entry.w) return 'missing';
    var st = entry.w.state;
    if (st === 'missing' || st === 'pending' || st === 'none' || entry.pct == null || !isFinite(entry.pct)) {
      return 'missing';
    }
    if (st === 'exhausted' || entry.pct <= 0) return 'exhausted';
    if (st === 'stale' || st === 'limited' || (entry.row && entry.row.status && entry.row.status !== 'healthy')) {
      return 'stale';
    }
    if (st === 'critical') return 'critical';
    if (st === 'low') return 'low';
    return 'healthy';
  }

  function orbToneRank(tone) {
    if (tone === 'exhausted') return 0;
    if (tone === 'critical') return 1;
    if (tone === 'low') return 2;
    if (tone === 'stale') return 3;
    if (tone === 'healthy') return 4;
    return 5;
  }

  function orbPearlColor(entry, tone) {
    if (tone === 'exhausted' || tone === 'critical') return 'var(--critical)';
    if (tone === 'low') return 'var(--low)';
    if (tone === 'stale' || tone === 'missing') return 'var(--ink-3)';
    return entry.row && entry.row.color ? rowColor(entry.row) : QM.meter.quotaColor('ok');
  }

  function orbEntries(rows) {
    var entries = [];
    (rows || []).forEach(function (row) {
      if (!row || row.scalar) return;
      var bestNum = null;
      var bestAny = null;
      (row.windows || []).forEach(function (w) {
        if (!w || w.state === 'none') return;
        if (!bestAny) bestAny = w;
        if (w.pct != null && isFinite(w.pct)) {
          if (!bestNum || w.pct < bestNum.pct) bestNum = w;
        }
      });
      var picked = bestNum || bestAny;
      if (picked) {
        var entry = {
          pct: bestNum ? U.clamp(bestNum.pct, 0, 100) : null,
          row: row,
          w: picked
        };
        entry.tone = orbToneOf(entry);
        entries.push(entry);
      }
    });
    return entries;
  }

  function orbSvg(rows, size, orbIndex) {
    var s = size || ORB_CANVAS;
    var c = s / 2;
    var dark = QM.S && QM.S.mode === 'dark';
    var id = 'qm-orb-' + (++orbSeq);

    /* 为每个非标量账号提取最紧缺时间窗，保持视觉与中心数字 100% 语义统一。 */
    var entries = orbEntries(rows);

    /* 聚焦条目：支持外部滚轮/点击微珠切换（previewOrbIdx）；默认聚焦最紧缺项。 */
    var idxOpt = orbIndex !== undefined ? orbIndex : (QM.S ? QM.S.previewOrbIdx : null);
    var shown = null;
    if (entries.length && idxOpt != null && isFinite(Number(idxOpt))) {
      var n = entries.length;
      var norm = ((Math.trunc(Number(idxOpt)) % n) + n) % n;
      shown = entries[norm];
    } else {
      shown = entries.slice().sort(function (a, b) {
        var ap = a.pct == null ? 1e9 : a.pct;
        var bp = b.pct == null ? 1e9 : b.pct;
        if (ap !== bp) return ap - bp;
        return orbToneRank(a.tone) - orbToneRank(b.tone);
      })[0] || null;
    }

    var tone = shown ? shown.tone : 'missing';
    var pct = shown && shown.pct != null ? U.clamp(shown.pct, 0, 100) : null;
    var isAlert = tone === 'critical' || tone === 'exhausted';
    var hasArc = tone !== 'exhausted' && tone !== 'missing' && pct != null && pct > 0.05;
    var fullArc = hasArc && pct >= 99.95;

    var arcColor = tone === 'critical' ? QM.meter.quotaColor('critical')
      : tone === 'low' ? QM.meter.quotaColor('low')
      : tone === 'stale' ? 'var(--ink-3)'
      : (shown && shown.row.color ? rowColor(shown.row) : QM.meter.quotaColor('ok'));
    var arcOpacity = tone === 'stale' ? '0.62' : '1';

    /* <defs>：软径向阴影、陶瓷/曜石曲率光泽、顶光高光、内高光边、危急红晕与陈旧斜纹 */
    var shAlphaCore = dark ? '0.42' : '0.18';
    var shAlphaMid = dark ? '0.20' : '0.09';
    var shRgb = dark ? '0,0,0' : '15,20,31';
    var auraPeak = tone === 'exhausted'
      ? (dark ? '0.32' : '0.24')
      : (dark ? '0.22' : '0.16');
    var auraMid = tone === 'exhausted'
      ? (dark ? '0.14' : '0.10')
      : (dark ? '0.09' : '0.06');

    var defs = '<defs>' +
      '<radialGradient id="' + id + '-sh" cx="50%" cy="50%" r="50%">' +
        '<stop offset="76%" stop-color="rgb(' + shRgb + ')" stop-opacity="' + shAlphaCore + '"/>' +
        '<stop offset="89%" stop-color="rgb(' + shRgb + ')" stop-opacity="' + shAlphaMid + '"/>' +
        '<stop offset="100%" stop-color="rgb(' + shRgb + ')" stop-opacity="0"/>' +
      '</radialGradient>' +
      '<linearGradient id="' + id + '-sheen" x1="0%" y1="0%" x2="0%" y2="100%">' +
        '<stop offset="0%" stop-color="#FFFFFF" stop-opacity="' + (dark ? '0.08' : '0.32') + '"/>' +
        '<stop offset="52%" stop-color="#FFFFFF" stop-opacity="0"/>' +
        '<stop offset="100%" stop-color="' + (dark ? '#000000' : '#17181B') + '" stop-opacity="' + (dark ? '0.22' : '0.05') + '"/>' +
      '</linearGradient>' +
      '<radialGradient id="' + id + '-dome" cx="50%" cy="28%" r="54%">' +
        '<stop offset="0%" stop-color="#FFFFFF" stop-opacity="' + (dark ? '0.06' : '0.14') + '"/>' +
        '<stop offset="100%" stop-color="#FFFFFF" stop-opacity="0"/>' +
      '</radialGradient>' +
      '<linearGradient id="' + id + '-rim" x1="0%" y1="0%" x2="0%" y2="100%">' +
        '<stop offset="0%" stop-color="#FFFFFF" stop-opacity="' + (dark ? '0.20' : '0.62') + '"/>' +
        '<stop offset="55%" stop-color="#FFFFFF" stop-opacity="' + (dark ? '0.06' : '0.18') + '"/>' +
        '<stop offset="100%" stop-color="#FFFFFF" stop-opacity="' + (dark ? '0.02' : '0.08') + '"/>' +
      '</linearGradient>';

    if (isAlert) {
      defs += '<radialGradient id="' + id + '-aura" cx="50%" cy="50%" r="50%">' +
        '<stop offset="80%" stop-color="var(--critical)" stop-opacity="' + auraPeak + '"/>' +
        '<stop offset="91%" stop-color="var(--critical)" stop-opacity="' + auraMid + '"/>' +
        '<stop offset="100%" stop-color="var(--critical)" stop-opacity="0"/>' +
      '</radialGradient>';
    }
    if (tone === 'exhausted') {
      defs += '<radialGradient id="' + id + '-inaura" cx="50%" cy="50%" r="50%">' +
        '<stop offset="68%" stop-color="var(--critical)" stop-opacity="0"/>' +
        '<stop offset="94%" stop-color="var(--critical)" stop-opacity="' + (dark ? '0.15' : '0.11') + '"/>' +
        '<stop offset="100%" stop-color="var(--critical)" stop-opacity="' + (dark ? '0.08' : '0.05') + '"/>' +
      '</radialGradient>';
    }
    if (tone === 'stale') {
      defs += '<pattern id="' + id + '-hatch" width="4" height="4" patternUnits="userSpaceOnUse" patternTransform="rotate(45)">' +
        '<line x1="0" y1="0" x2="0" y2="4" stroke="var(--ink)" stroke-opacity="' + (dark ? '0.20' : '0.16') + '" stroke-width="1.3"/>' +
      '</pattern>';
    }
    defs += '</defs>';

    /* Layer 0: 软径向阴影 + 危急/耗尽红晕（均在 6px 透明安全边距内，永不裁切） */
    var layers = '<circle class="replica-orb-shadow" cx="' + c + '" cy="' + (c + 1.45).toFixed(2) +
      '" r="33.4" fill="url(#' + id + '-sh)"/>';
    if (isAlert) {
      layers += '<circle class="replica-orb-aura" cx="' + c + '" cy="' + c +
        '" r="34.4" fill="url(#' + id + '-aura)"/>';
    }

    /* Layer 1: 60px 陶瓷/曜石表盘 + 顶部曲率光泽 + 0.75px 内高光边 */
    layers += '<circle class="replica-orb-disc" cx="' + c + '" cy="' + c + '" r="' + ORB_CORE_R.toFixed(1) + '" fill="var(--surface)"/>' +
      '<circle cx="' + c + '" cy="' + c + '" r="' + ORB_CORE_R.toFixed(1) + '" fill="url(#' + id + '-sheen)"/>' +
      '<circle cx="' + c + '" cy="' + c + '" r="' + ORB_CORE_R.toFixed(1) + '" fill="url(#' + id + '-dome)"/>';
    if (tone === 'exhausted') {
      layers += '<circle class="replica-orb-inner-aura" cx="' + c + '" cy="' + c + '" r="29.4" fill="url(#' + id + '-inaura)"/>';
    }
    layers += '<circle cx="' + c + '" cy="' + c + '" r="' + (ORB_CORE_R - 0.75).toFixed(2) +
      '" fill="none" stroke="url(#' + id + '-rim)" stroke-width="0.75"/>';

    /* Layer 2: 统一单环轨道 + 圆头进度弧（严格 1:1 对应中心百分比） */
    if (tone === 'exhausted') {
      layers += '<circle class="replica-orb-track" cx="' + c + '" cy="' + c + '" r="' + ORB_RING_R.toFixed(1) +
        '" fill="none" stroke="var(--critical)" stroke-opacity="' + (dark ? '0.24' : '0.20') +
        '" stroke-width="' + ORB_RING_T.toFixed(1) + '"/>';
    } else if (tone === 'missing') {
      layers += '<circle class="replica-orb-track" cx="' + c + '" cy="' + c + '" r="' + ORB_RING_R.toFixed(1) +
        '" fill="none" stroke="var(--ink)" stroke-opacity="' + (dark ? '0.22' : '0.18') +
        '" stroke-width="' + ORB_RING_T.toFixed(1) + '" stroke-dasharray="7.3 5.9"/>';
    } else if (tone === 'stale') {
      layers += '<circle class="replica-orb-track" cx="' + c + '" cy="' + c + '" r="' + ORB_RING_R.toFixed(1) +
        '" fill="none" stroke="var(--ink)" stroke-opacity="' + (dark ? '0.11' : '0.09') +
        '" stroke-width="' + ORB_RING_T.toFixed(1) + '"/>' +
        '<circle cx="' + c + '" cy="' + c + '" r="' + ORB_RING_R.toFixed(1) +
        '" fill="none" stroke="url(#' + id + '-hatch)" stroke-width="' + ORB_RING_T.toFixed(1) + '"/>';
    } else {
      layers += '<circle class="replica-orb-track" cx="' + c + '" cy="' + c + '" r="' + ORB_RING_R.toFixed(1) +
        '" fill="none" stroke="var(--ink)" stroke-opacity="' + (dark ? '0.10' : '0.09') +
        '" stroke-width="' + ORB_RING_T.toFixed(1) + '"/>';
    }

    if (hasArc) {
      if (fullArc) {
        layers += '<circle class="replica-orb-arc" cx="' + c + '" cy="' + c + '" r="' + ORB_RING_R.toFixed(1) +
          '" fill="none" stroke="' + U.esc(arcColor) + '" stroke-opacity="' + arcOpacity +
          '" stroke-width="' + ORB_RING_T.toFixed(1) + '"/>';
      } else {
        var sweep = Math.PI * 2 * (pct / 100);
        layers += '<path class="replica-orb-arc" d="' + arcPath(c, c, ORB_RING_R, 0, sweep) +
          '" fill="none" stroke="' + U.esc(arcColor) + '" stroke-opacity="' + arcOpacity +
          '" stroke-width="' + ORB_RING_T.toFixed(1) + '" stroke-linecap="round"/>';
        if (tone === 'healthy' && pct > 3 && pct < 99.5) {
          var tipX = c + Math.sin(sweep) * ORB_RING_R;
          var tipY = c - Math.cos(sweep) * ORB_RING_R;
          layers += '<circle class="replica-orb-tip" cx="' + tipX.toFixed(2) + '" cy="' + tipY.toFixed(2) +
            '" r="0.95" fill="#FFFFFF" fill-opacity="' + (dark ? '0.62' : '0.48') + '"/>';
        }
      }
    }

    /* Layer 3: 底部内轨多账号状态微珠（账号数 > 1 时绘制，最多 6 颗，支持点击切换聚焦） */
    if (entries.length > 1) {
      var pearlList = entries.slice(0, MAX_ORB_PEARLS);
      var shownOrigIdx = entries.indexOf(shown);
      if (shown && pearlList.indexOf(shown) < 0) {
        pearlList[MAX_ORB_PEARLS - 1] = shown;
      }
      var pCount = pearlList.length;
      var pearlsHtml = '<g class="replica-orb-pearls">';
      for (var pi = 0; pi < pCount; pi++) {
        var pe = pearlList[pi];
        var origIdx = entries.indexOf(pe);
        var isActive = pe === shown;
        var step = pi - (pCount - 1) * 0.5;
        var ang = step * ORB_PEARL_PITCH;
        var px = c + ORB_PEARL_ARC_R * Math.sin(ang);
        var py = c + ORB_PEARL_ARC_R * Math.cos(ang);
        var pr = isActive ? 1.35 : 1.0;
        var pCol = orbPearlColor(pe, pe.tone);
        if (isActive) {
          pearlsHtml += '<circle cx="' + px.toFixed(2) + '" cy="' + py.toFixed(2) +
            '" r="' + (pr + 0.65).toFixed(2) + '" fill="none" stroke="' + (dark ? '#FFFFFF' : 'var(--ink)') +
            '" stroke-opacity="0.26" stroke-width="0.5"/>';
        }
        if (pe.tone === 'stale' || pe.tone === 'missing') {
          pearlsHtml += '<circle class="replica-orb-pearl' + (isActive ? ' is-active' : '') +
            '" cx="' + px.toFixed(2) + '" cy="' + py.toFixed(2) + '" r="' + pr.toFixed(2) +
            '" fill="none" stroke="' + U.esc(pCol) + '" stroke-width="0.65" stroke-opacity="0.78"/>';
        } else {
          pearlsHtml += '<circle class="replica-orb-pearl' + (isActive ? ' is-active' : '') +
            '" cx="' + px.toFixed(2) + '" cy="' + py.toFixed(2) + '" r="' + pr.toFixed(2) +
            '" fill="' + U.esc(pCol) + '" fill-opacity="' + (isActive ? '0.96' : '0.76') + '"/>';
        }
        pearlsHtml += '<circle class="replica-orb-pearl-hit" data-orb-idx="' + origIdx +
          '" cx="' + px.toFixed(2) + '" cy="' + py.toFixed(2) + '" r="3.4"><title>' +
          U.esc((pe.row && (pe.row.label || pe.row.short)) || '') + '</title></circle>';
      }
      pearlsHtml += '</g>';
      layers += pearlsHtml;
    }

    /* Layer 4: 光学居中表格数字排版（46px 净空内径） */
    var centerText = '';
    var ariaLabel = QM.t('replica.noData');
    if (shown && pct != null) {
      var valFill = isAlert ? 'var(--critical)'
        : tone === 'low' ? 'var(--low)'
        : tone === 'stale' ? 'var(--ink-2)' : 'var(--ink)';
      var valOpacity = tone === 'stale' ? ' fill-opacity="0.70"' : '';
      var pctStr = F.percentText(pct) + '%';
      var valSize = pctStr.length >= 4 ? '14.5' : '17';
      var glyph = orbGlyph(shown.row);
      var subLabel = glyph ? (shown.w.key + '·' + glyph) : shown.w.key;
      ariaLabel = (shown.row.short || shown.row.label) + ' ' + pctStr + ' ' + subLabel;
      centerText =
        '<text x="' + c + '" y="31.2" text-anchor="middle" dominant-baseline="central"' +
        ' font-size="' + valSize + '" font-weight="700" letter-spacing="-0.03em" fill="' + valFill + '"' + valOpacity +
        ' class="num">' + U.esc(pctStr) + '</text>' +
        '<text x="' + c + '" y="42.8" text-anchor="middle" dominant-baseline="central"' +
        ' font-size="8.4" font-weight="600" fill="var(--ink-2)" fill-opacity="' + (tone === 'stale' ? '0.62' : '0.88') + '">' +
        U.esc(subLabel) + '</text>';
    } else {
      centerText = '<text x="' + c + '" y="' + c +
        '" text-anchor="middle" dominant-baseline="central" font-size="14" font-weight="600" fill="var(--ink-3)">—</text>';
    }

    /* Layer 5: 1px 外缘轮廓细线（亮暗任意壁纸清晰边界） */
    var hairline = isAlert
      ? '<circle cx="' + c + '" cy="' + c + '" r="' + ORB_CORE_R.toFixed(1) +
        '" fill="none" stroke="var(--critical)" stroke-opacity="' + (dark ? '0.36' : '0.28') + '" stroke-width="1"/>'
      : '<circle cx="' + c + '" cy="' + c + '" r="' + ORB_CORE_R.toFixed(1) +
        '" fill="none" stroke="var(--hairline-strong)" stroke-width="1"/>';

    return '<svg class="replica-ball" data-tone="' + U.esc(tone) + '" viewBox="0 0 ' + s + ' ' + s +
      '" role="img" aria-label="' + U.esc(ariaLabel) + '">' +
      defs + layers + centerText + hairline + '</svg>';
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
    var syncStatus = pool.syncStatus || '';
    var urgency = ev.urgency || 'unknown';
    var freshness = ev.freshness || '';
    var ne = ev.nearestExpiry || null;
    if (syncStatus === 'auth_required') {
      return { tone: 'auth', text: tk('cp.pill.auth', null, '需登录', 'Sign in') };
    }
    if (ev.stale || freshness === 'stale_offline' || freshness === 'stale_age' || freshness === 'stale_past_expiry') {
      return { tone: 'stale', text: tk('cp.pill.stale', null, '上次读数', 'Last reading') };
    }
    if (ev.exhausted || urgency === 'exhausted') {
      return { tone: 'exhausted', text: tk('cp.pill.exhausted', null, '已用尽', 'Empty') };
    }
    if (urgency === 'expired') {
      return { tone: 'expired', text: tk('time.expired', null, '已过期', 'Expired') };
    }
    if (urgency === 'urgent') {
      var d0 = ne && ne.daysLeft != null && ne.daysLeft <= 0;
      return {
        tone: 'urgent',
        text: d0
          ? tk('time.expiresToday', null, '今到期', 'Due today')
          : tk('cp.pill.tomorrow', null, '明到期', 'Due 1d')
      };
    }
    if (urgency === 'soon') {
      var days = ne && ne.daysLeft != null ? Math.max(1, Math.round(ne.daysLeft)) : 7;
      return {
        tone: 'soon',
        text: tk('time.expiresInDays', { n: days }, days + '天到期', 'Due in ' + days + 'd')
      };
    }
    if (urgency === 'perpetual') {
      return { tone: 'perpetual', text: tk('cp.pill.perpetual', null, '永久', 'Perpetual') };
    }
    var mmdd = ne ? formatMmDd(ne.expiry) : '';
    if (mmdd) {
      return {
        tone: 'normal',
        text: tk('time.duePrefix', null, '到期', 'Due') + ' ' + mmdd
      };
    }
    return { tone: 'unknown', text: tk('cp.pill.unknown', null, '到期未知', 'Expiry unknown') };
  }

  function creditFooterHtml(shape, pools, hasRows) {
    if (!pools.length) return '';
    var zh = isZhLang();
    var nameW = NAME_W[shape] || 72;
    var narrow = shape === 'narrow';
    var maxRows = MAX_WIDGET_CREDIT_POOLS;
    var shown = pools.slice(0, maxRows);
    var extra = pools.length - shown.length;
    var grid = 'grid-template-columns:' + nameW + 'px auto minmax(0, 1fr)';

    var rowsHtml = shown.map(function (pool) {
      var ev = pool.evaluated || pool;
      var accent = poolAccent(pool.provider || pool.poolId);
      var rawName = narrow
        ? (pool.shortLabel || pool.label)
        : (pool.provider === 'openai-credits' && pool.label === 'OpenAI API' ? 'OpenAI' : (pool.label || pool.shortLabel));
      var amount = (zh ? (ev.remainingTextZh || ev.remainingTextEn) : (ev.remainingTextEn || ev.remainingTextZh)) || '—';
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
        U.esc(tk('replica.more', { n: extra }, '+' + extra, '+' + extra)) + '</span></div>';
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

  function replicaStyle() {
    var s = QM.S && QM.S.settings;
    var opacity = s && s.opacity != null ? U.clamp(Number(s.opacity), 35, 100) / 100 : 1;
    return ' style="--replica-opacity:' + opacity.toFixed(2) + '"';
  }

  function bgLayerHtml(shape) {
    if (shape === 'ball' || shape === 'handle') return '';
    var s = QM.S && QM.S.settings;
    var uri = QM.S && QM.S.widgetBgDataUri;
    if (!s || s.backgroundOpacity == null || !uri || !DATA_IMG_RE.test(uri)) return '';
    var alpha = U.clamp(Number(s.backgroundOpacity), 0, 35) / 100;
    return '<div class="replica-bg-layer" aria-hidden="true" style="background-image:url(\'' +
      uri + '\');opacity:' + alpha.toFixed(2) + '"></div>';
  }

  function html(shape, rows, opts) {
    var list = rows || [];
    var pools = widgetCreditPools();
    var rStyle = replicaStyle();
    var o = opts || {};
    if (shape === 'ball') {
      var entries = orbEntries(list);
      var interactive = entries.length > 1 ? ' is-interactive' : '';
      return '<div class="replica' + interactive + '" data-shape="ball" data-orb-count="' +
        entries.length + '"' + rStyle + '>' + orbSvg(list, ORB_CANVAS, o.orbIndex) + '</div>';
    }
    if (!list.length && !pools.length) {
      return '<div class="replica" data-shape="' + shape + '"' + rStyle + '>' + bgLayerHtml(shape) +
        '<p class="note">' + U.esc(QM.t('replica.noData')) + '</p></div>';
    }
    if (shape === 'handle') {
      var dots = list.slice(0, 6).map(function (row) {
        return '<span class="handle-dot" data-state="' + U.esc(worstState(row)) + '" style="--acct:' +
          U.esc(row.color ? rowColor(row) : 'var(--accent)') + '" title="' +
          U.esc(row.label) + '"></span>';
      }).join('');
      return '<div class="replica" data-shape="handle"' + rStyle + ' role="img" aria-label="' +
        U.esc(list.map(function (r) { return r.label + ' ' + QM.t('state.' + worstState(r)); }).join(' · ')) +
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
    return '<div class="replica" data-shape="' + shape + '"' + rStyle + '>' +
      bgLayerHtml(shape) +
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

  function render(el, shape, opts) {
    if (!el) return;
    var rows = QM.widgetItems();
    el.innerHTML = html(shape, rows, opts);
    bindReadingSpans(el);
  }

  QM.preview = {
    SHAPES: SHAPES,
    DATA_IMG_RE: DATA_IMG_RE,
    MAX_WIDGET_CREDIT_POOLS: MAX_WIDGET_CREDIT_POOLS,
    ORB_CANVAS: ORB_CANVAS,
    render: render,
    html: html,
    orbSvg: orbSvg,
    orbEntries: orbEntries,
    rowColor: rowColor,
    worstState: worstState,
    creditPools: widgetCreditPools,
    poolAccent: poolAccent
  };
})();
