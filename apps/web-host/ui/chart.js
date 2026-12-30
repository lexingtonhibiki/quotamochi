/* QuotaMochi · 彩色自适应遥测趋势图（SVG）
 * 只画宿主给的历史点；没有历史时只画当前读数，不补线，绝不伪造数据。
 * 预测线只来自宿主的 forecast 点或 exhaustAt，不自行外推。
 * 特性：鲜明账号色（零单调灰线）、防越界 Catmull-Rom 平滑曲线、聚焦面积渐变、
 * 自适应活跃时间窗聚焦、毛玻璃十字准星悬停聚焦、防碰撞右侧胶囊与单行横滑图例。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var F = QM.format, U = QM.util;

  var PAD = { top: 24, right: 64, bottom: 24, left: 34 };
  var ZOOM_SPANS = {
    '1h': 3600000,
    '5h': 5 * 3600000,
    '24h': 24 * 3600000,
    '7d': 7 * 24 * 3600000,
    '1w': 7 * 24 * 3600000
  };
  var chartSeq = 0;

  function nice(n) { return Math.max(1, n); }

  function shortTag(text) {
    var s = String(text || '');
    return s.length > 6 ? s.slice(0, 5) + '…' : s;
  }

  function tagWidth(text) {
    var w = 0;
    for (var i = 0; i < text.length; i++) {
      w += text.charCodeAt(i) > 127 ? 10 : 6.2;
    }
    return Math.min(PAD.right - 8, Math.max(28, Math.ceil(w + 15)));
  }

  function hashStr(str) {
    var h = 2166136261;
    var s = String(str || '');
    for (var i = 0; i < s.length; i++) {
      h ^= s.charCodeAt(i);
      h = Math.imul(h, 16777619);
    }
    return h >>> 0;
  }

  function isMutedColor(col) {
    if (!col) return true;
    var c = String(col).trim().toLowerCase();
    return c === 'var(--acct-stone)' || c === 'var(--acct-ink)' ||
      c === '#4b5563' || c === '#aeb7c4' || c === '#23262b' || c === '#e6e8ec';
  }

  /** 为每条曲线解析鲜明、状态安全的身份色（绝不退回单调灰线）。 */
  function seriesColor(s, idx) {
    if (s && s.color && !isMutedColor(s.color)) return s.color;
    if (QM.accountColor) {
      var acct = null;
      var accounts = (QM.S && QM.S.accounts) || [];
      for (var i = 0; i < accounts.length; i++) {
        var a = accounts[i] && accounts[i].account;
        if (a && (a.id === s.accountId || a.id === s.id)) { acct = accounts[i]; break; }
      }
      if (acct) {
        var derived = QM.accountColor(acct);
        if (derived && !isMutedColor(derived)) return derived;
      } else if (s && (s.accountId || s.provider || s.id)) {
        var derived2 = QM.accountColor({ id: s.accountId || s.id, provider: s.provider || '' });
        if (derived2 && !isMutedColor(derived2)) return derived2;
      }
    }
    var pal = (QM.PALETTE || (QM.fixtures && QM.fixtures.palette) || []).filter(function (p) {
      return p && p.id !== 'stone' && p.id !== 'ink';
    });
    if (pal.length) {
      var mode = (QM.S && QM.S.mode === 'dark') ? 'dark' : 'light';
      var pick = pal[hashStr((s && (s.accountId || s.id || s.label)) || String(idx || 0)) % pal.length];
      return mode === 'dark' ? pick.dark : pick.light;
    }
    return 'var(--accent)';
  }

  /** 防越界 Catmull-Rom 三次贝塞尔路径（控制点严格钳制在 [yMin, yMax] 内，永不冲出 0%..100%）。 */
  function smoothPath(coords, yMin, yMax) {
    if (!coords || coords.length < 2) return '';
    if (coords.length === 2) {
      return 'M' + coords[0][0].toFixed(1) + ' ' + coords[0][1].toFixed(1) +
        ' L' + coords[1][0].toFixed(1) + ' ' + coords[1][1].toFixed(1);
    }
    var clampY = function (val) {
      if (yMin == null || yMax == null) return val;
      return Math.max(yMin, Math.min(yMax, val));
    };
    var d = 'M' + coords[0][0].toFixed(1) + ' ' + coords[0][1].toFixed(1);
    for (var i = 0; i < coords.length - 1; i++) {
      var p0 = coords[Math.max(0, i - 1)];
      var p1 = coords[i];
      var p2 = coords[i + 1];
      var p3 = coords[Math.min(coords.length - 1, i + 2)];
      /* 恢复跳变（垂直大幅上升）保持锐利折线，不做夸张平滑弧。 */
      if (p1[1] - p2[1] > 18) {
        d += ' L' + p2[0].toFixed(1) + ' ' + p2[1].toFixed(1);
        continue;
      }
      var segMin = Math.min(p1[1], p2[1]);
      var segMax = Math.max(p1[1], p2[1]);
      var cp1x = p1[0] + (p2[0] - p0[0]) / 6;
      var cp1y = clampY(Math.max(segMin, Math.min(segMax, p1[1] + (p2[1] - p0[1]) / 6)));
      var cp2x = p2[0] - (p3[0] - p1[0]) / 6;
      var cp2y = clampY(Math.max(segMin, Math.min(segMax, p2[1] - (p3[1] - p1[1]) / 6)));
      d += ' C' + cp1x.toFixed(1) + ' ' + cp1y.toFixed(1) + ', ' +
        cp2x.toFixed(1) + ' ' + cp2y.toFixed(1) + ', ' +
        p2[0].toFixed(1) + ' ' + p2[1].toFixed(1);
    }
    return d;
  }

  function linearPath(points, x, y) {
    var d = '';
    for (var i = 0; i < points.length; i++) {
      d += (i ? 'L' : 'M') + x(points[i][0]).toFixed(1) + ' ' + y(points[i][1]).toFixed(1);
    }
    return d;
  }

  /** 将真实点序列裁剪到可见时间域（若区间左端有先序锚点，仅沿真实线段插值入界，绝不凭空造点）。 */
  function clipPoints(pts, lo, hi) {
    if (!pts || !pts.length) return [];
    var out = [];
    for (var i = 0; i < pts.length; i++) {
      var p = pts[i];
      if (p[0] < lo) continue;
      if (!out.length && i > 0 && pts[i - 1][0] < lo && p[0] > lo) {
        var prev = pts[i - 1];
        var t = (lo - prev[0]) / nice(p[0] - prev[0]);
        out.push([lo, prev[1] + (p[1] - prev[1]) * t]);
      }
      if (p[0] <= hi) {
        out.push(p);
      } else {
        if (i > 0 && pts[i - 1][0] < hi) {
          var prev2 = pts[i - 1];
          var t2 = (hi - prev2[0]) / nice(p[0] - prev2[0]);
          out.push([hi, prev2[1] + (p[1] - prev2[1]) * t2]);
        }
        break;
      }
    }
    return out;
  }

  /** 计算时间域：支持固定缩放（1h/5h/24h/7d）与诚实自适应聚焦（压缩前段长平直线）。 */
  function computeDomain(series, now, zoom) {
    var lo = Infinity, hi = -Infinity;
    var firstMove = Infinity, lastReal = -Infinity;
    series.forEach(function (s) {
      var pts = (s.pts || []).filter(function (p) { return p[1] != null && isFinite(p[1]); });
      pts.forEach(function (p, i) {
        if (p[0] < lo) lo = p[0];
        if (p[0] > hi) hi = p[0];
        if (p[0] > lastReal) lastReal = p[0];
        if (i > 0 && Math.abs(p[1] - pts[i - 1][1]) >= 0.4 && pts[i - 1][0] < firstMove) {
          firstMove = pts[i - 1][0];
        }
      });
      (s.forecast || []).forEach(function (p) {
        if (p[0] < lo) lo = p[0];
        if (p[0] > hi) hi = p[0];
      });
      if (s.exhaustAt && s.exhaustAt > hi) hi = s.exhaustAt;
    });

    if (!isFinite(lo) || !isFinite(hi)) { lo = now - 3600000; hi = now; }
    if (zoom && ZOOM_SPANS[zoom]) {
      var span = ZOOM_SPANS[zoom];
      var zHi = Math.max(now, isFinite(hi) ? Math.min(hi, now + span * 0.45) : now);
      var zLo = now - span;
      if (zHi <= zLo) zHi = zLo + 60000;
      return [zLo, zHi];
    }

    /* 自适应聚焦（zoom === 'auto' 或未指定）：若真实消耗全集中在尾部 <22% 区间，
       收紧左界并保留 ~22% 前导平直上下文，避免活跃曲线被压扁在最右侧。 */
    var totalSpan = hi - lo;
    if (totalSpan > 600000 && isFinite(firstMove) && isFinite(lastReal) && lastReal > firstMove) {
      var activeSpan = Math.max(300000, hi - firstMove);
      if (activeSpan / totalSpan < 0.24) {
        lo = Math.max(lo, firstMove - activeSpan * 0.25);
      }
    }
    if (hi <= lo) hi = lo + 60000;
    return [lo, hi];
  }

  /** 恢复跳变：相邻两点上升超过 5 个点。 */
  function resetMarks(pts) {
    var out = [];
    for (var i = 1; i < pts.length; i++) {
      if (pts[i][1] - pts[i - 1][1] > 5) out.push(pts[i][0]);
    }
    return out;
  }

  /**
   * 微型火花折线（支持平滑贝塞尔、可选面积渐变、尾点、警戒线与对比曲线）。
   * 向后兼容旧签名 spark(pts, color, width, height)。
   */
  function spark(pts, color, width, height, opts) {
    var o = opts || {};
    var w = width || 64, hgt = height || 16;
    if (!pts || pts.length < 2) {
      return '<svg class="spark" viewBox="0 0 ' + w + ' ' + hgt + '" aria-hidden="true"></svg>';
    }
    var padX = o.dot ? 4 : 1;
    var padY = o.dot ? 4 : 1;
    var lo = Infinity, hi = -Infinity;
    pts.forEach(function (p) { if (p[0] < lo) lo = p[0]; if (p[0] > hi) hi = p[0]; });
    if (o.comparePts && o.comparePts.length >= 2) {
      o.comparePts.forEach(function (p) { if (p[0] < lo) lo = p[0]; if (p[0] > hi) hi = p[0]; });
    }
    var x = function (t) { return hi > lo ? padX + (t - lo) / (hi - lo) * (w - padX * 2) : w / 2; };
    var y = function (v) { return hgt - padY - (U.clamp(v, 0, 100) / 100) * (hgt - padY * 2); };
    var stroke = color || 'var(--ink-2)';
    var coords = pts.map(function (p) { return [x(p[0]), y(p[1])]; });
    var lineD = smoothPath(coords, padY, hgt - padY);
    var last = coords[coords.length - 1];
    var uid = 'qm-sp-' + (++chartSeq);
    var body = '';
    if (o.threshold != null) {
      var ty = y(o.threshold).toFixed(1);
      body += '<line x1="' + padX + '" x2="' + (w - padX) + '" y1="' + ty + '" y2="' + ty +
        '" stroke="var(--low)" stroke-width="1" stroke-dasharray="3 3" opacity="0.55"/>';
    }
    if (o.area) {
      var baseY = (hgt - padY).toFixed(1);
      body += '<defs><linearGradient id="' + uid + '" x1="0" y1="0" x2="0" y2="1">' +
        '<stop offset="0%" stop-color="' + U.esc(stroke) + '" stop-opacity="0.24"/>' +
        '<stop offset="100%" stop-color="' + U.esc(stroke) + '" stop-opacity="0.01"/>' +
        '</linearGradient></defs>' +
        '<path d="' + lineD + ' L' + last[0].toFixed(1) + ' ' + baseY + ' L' + coords[0][0].toFixed(1) + ' ' + baseY + ' Z" fill="url(#' + uid + ')"/>';
    }
    if (o.comparePts && o.comparePts.length >= 2) {
      var cCoords = o.comparePts.map(function (p) { return [x(p[0]), y(p[1])]; });
      var cCol = o.compareColor || 'var(--ok)';
      var cLast = cCoords[cCoords.length - 1];
      body += '<path d="' + smoothPath(cCoords, padY, hgt - padY) + '" fill="none" stroke="' +
        U.esc(cCol) + '" stroke-width="1.6" stroke-linecap="round" opacity="0.9"/>' +
        '<circle cx="' + cLast[0].toFixed(1) + '" cy="' + cLast[1].toFixed(1) +
        '" r="2.4" fill="' + U.esc(cCol) + '" stroke="var(--surface)" stroke-width="1.2"/>';
    }
    body += '<path d="' + lineD + '" fill="none" stroke="' + U.esc(stroke) +
      '" stroke-width="' + (o.strokeWidth || (o.area ? 1.85 : 1.35)) + '" stroke-linejoin="round" stroke-linecap="round"/>';
    if (o.dot) {
      body += '<circle cx="' + last[0].toFixed(1) + '" cy="' + last[1].toFixed(1) +
        '" r="2.8" fill="' + U.esc(stroke) + '" stroke="var(--surface)" stroke-width="1.3"/>';
    }
    return '<svg class="spark" viewBox="0 0 ' + w + ' ' + hgt + '" style="width:100%;height:' + hgt + 'px" aria-hidden="true">' + body + '</svg>';
  }

  /**
   * opts = {
   *   series: [{ id, accountId?, provider?, label, color?, pts, forecast?, exhaustAt? }],
   *   now, threshold, height, emptyText,
   *   zoom?: 'auto' | '1h' | '5h' | '24h' | '7d',
   *   showZoom?: boolean,
   *   focusedId?: string | null,
   *   onFocus?: function(id),
   *   onZoom?: function(zoom)
   * }
   */
  function render(el, opts) {
    if (!el) return;
    opts = opts || {};
    var cid = 'qm-ch-' + (++chartSeq);
    var allRaw = opts.series || [];
    var all = allRaw.map(function (s, idx) {
      return Object.assign({}, s, { _color: seriesColor(s, idx) });
    });
    var legendOff = (QM.S && QM.S.legendOff) || {};
    var series = all.filter(function (s) { return !legendOff[s.id]; });
    var width = Math.max(240, el.clientWidth || 560);
    var height = opts.height || 204;
    var now = opts.now || Date.now();
    var zoom = opts.zoom || (QM.S && QM.S.trendZoom) || 'auto';
    var activeId = opts.focusedId || (QM.S && QM.S.trendFocusId) || null;
    var x0 = PAD.left, x1 = width - PAD.right;
    var y0 = height - PAD.bottom, y1 = PAD.top;
    var dom = computeDomain(series.length ? series : all, now, zoom);
    var x = function (t) { return x0 + (t - dom[0]) / nice(dom[1] - dom[0]) * (x1 - x0); };
    var y = function (v) { return y0 - (U.clamp(v, 0, 100) / 100) * (y0 - y1); };

    var hasActive = !!(activeId && series.some(function (s) { return s.id === activeId; }));
    var defaultAreaId = hasActive ? activeId : (series.length === 1 ? series[0].id : null);

    var defs = '<defs>' + series.map(function (s, i) {
      return '<linearGradient id="' + cid + '-g-' + i + '" x1="0" y1="0" x2="0" y2="1">' +
        '<stop offset="0%" stop-color="' + U.esc(s._color) + '" stop-opacity="0.22"/>' +
        '<stop offset="100%" stop-color="' + U.esc(s._color) + '" stop-opacity="0.01"/>' +
        '</linearGradient>';
    }).join('') + '</defs>';

    var svg = '<svg class="chart" viewBox="0 0 ' + width + ' ' + height + '" width="' + width +
      '" height="' + height + '" role="img" tabindex="0" aria-label="' +
      U.esc(QM.t('trend.title')) + '">' + defs;

    /* 预测区淡色底（now 右侧） */
    if (now >= dom[0] && now < dom[1]) {
      var nowX = x(now);
      if (x1 - nowX > 1) {
        svg += '<rect class="future-zone" x="' + nowX.toFixed(1) + '" y="' + y1 +
          '" width="' + (x1 - nowX).toFixed(1) + '" height="' + (y0 - y1).toFixed(1) + '"/>';
      }
    }

    /* 网格与纵轴 */
    for (var g = 0; g <= 4; g++) {
      var v = g * 25;
      svg += '<line class="grid" x1="' + x0 + '" x2="' + x1 + '" y1="' + y(v).toFixed(1) + '" y2="' + y(v).toFixed(1) + '"/>';
      svg += '<text class="ytick" x="' + (x0 - 6) + '" y="' + (y(v) + 3).toFixed(1) + '" text-anchor="end">' + v + '</text>';
    }
    svg += '<text class="tlabel" x="' + x0 + '" y="11">' + U.esc(QM.t('trend.remaining')) + '</text>';

    /* 横轴起止时间刻度（不与 now 冲突） */
    var nowPx = (now >= dom[0] && now <= dom[1]) ? x(now) : -999;
    if (Math.abs(x0 - nowPx) > 36) {
      svg += '<text class="xtick" x="' + x0 + '" y="' + (y0 + 14) + '" text-anchor="start">' +
        U.esc(F.clock(dom[0])) + '</text>';
    }
    var midT = dom[0] + (dom[1] - dom[0]) * 0.5;
    var midPx = x(midT);
    if (Math.abs(midPx - nowPx) > 38 && (x1 - x0) > 220) {
      svg += '<text class="xtick" x="' + midPx.toFixed(1) + '" y="' + (y0 + 14) + '" text-anchor="middle">' +
        U.esc(F.clock(midT)) + '</text>';
    }

    /* 预警阈值 */
    if (opts.threshold != null) {
      svg += '<line class="thresh" x1="' + x0 + '" x2="' + x1 + '" y1="' + y(opts.threshold).toFixed(1) +
        '" y2="' + y(opts.threshold).toFixed(1) + '"/>';
    }

    /* 现在 */
    if (now >= dom[0] && now <= dom[1]) {
      svg += '<line class="axis" x1="' + nowPx.toFixed(1) + '" x2="' + nowPx.toFixed(1) +
        '" y1="' + y1 + '" y2="' + y0 + '"/>';
      svg += '<text class="xtick" x="' + nowPx.toFixed(1) + '" y="' + (y0 + 14) + '" text-anchor="middle">' +
        U.esc(QM.t('trend.now')) + '</text>';
    }

    /* 先绘制普通曲线，聚焦曲线置于顶层 */
    var ordered = series.map(function (s, i) { return { s: s, idx: i }; });
    ordered.sort(function (a, b) {
      return (a.s.id === activeId ? 1 : 0) - (b.s.id === activeId ? 1 : 0);
    });

    var anyLine = false;
    var ends = [];
    var prepared = [];

    ordered.forEach(function (entry) {
      var s = entry.s;
      var rawPts = (s.pts || []).filter(function (p) { return p[1] != null && isFinite(p[1]); });
      var pts = zoom && ZOOM_SPANS[zoom] ? clipPoints(rawPts, dom[0], dom[1]) : rawPts;
      var color = s._color;
      var isSpot = hasActive && s.id === activeId;
      var isDim = hasActive && s.id !== activeId;
      var showArea = defaultAreaId === s.id;
      var sid = U.esc(s.id);
      prepared.push({ s: s, pts: pts });

      if (pts.length >= 2) {
        anyLine = true;
        resetMarks(pts).forEach(function (t) {
          svg += '<line class="reset-mark" x1="' + x(t).toFixed(1) + '" x2="' + x(t).toFixed(1) +
            '" y1="' + y1 + '" y2="' + y0 + '"/>';
        });
        var coords = pts.map(function (p) { return [x(p[0]), y(p[1])]; });
        var curveD = smoothPath(coords, y1, y0);
        var firstC = coords[0];
        var lastC = coords[coords.length - 1];
        var areaD = curveD + ' L' + lastC[0].toFixed(1) + ' ' + y0.toFixed(1) +
          ' L' + firstC[0].toFixed(1) + ' ' + y0.toFixed(1) + ' Z';
        svg += '<path class="series-area' + (showArea ? ' is-spot' : '') + '" data-series-area="' + sid +
          '" d="' + areaD + '" fill="url(#' + cid + '-g-' + entry.idx + ')"/>';
        svg += '<path class="series' + (isSpot ? ' is-spot' : (isDim ? ' is-dim' : '')) + '" data-series-id="' + sid +
          '" d="' + curveD + '" stroke="' + U.esc(color) + '"/>';
      }

      /* 预测：宿主 forecast 点优先；否则只连到宿主给的 exhaustAt。 */
      var fc = (s.forecast || []).filter(function (p) { return p[1] != null; });
      if (!fc.length && s.exhaustAt && pts.length) {
        fc = [pts[pts.length - 1], [s.exhaustAt, 0]];
      }
      if (fc.length >= 2) {
        svg += '<path class="series-proj' + (isDim ? ' is-dim' : '') + '" data-series-proj="' + sid +
          '" d="' + linearPath(fc, x, y) + '" stroke="' + U.esc(color) + '"/>';
      }
      if (pts.length) {
        var last = pts[pts.length - 1];
        svg += '<circle class="dot' + (isDim ? ' is-dim' : '') + '" data-series-dot="' + sid +
          '" cx="' + x(last[0]).toFixed(1) + '" cy="' + y(last[1]).toFixed(1) +
          '" r="' + (isSpot ? '4' : '3') + '" fill="' + U.esc(color) + '"/>';
        ends.push({ id: s.id, x: x(last[0]), y: y(last[1]), val: last[1], label: s.label, color: color });
      }
    });

    /* 右侧独立留白区胶囊标签：优先保留聚焦与极值（多于 8 条时防堆积出界），双向防碰撞。 */
    if (ends.length > 8) {
      var byId = Object.create(null);
      var keep = [];
      var pickEnd = function (it) { if (it && !byId[it.id]) { byId[it.id] = true; keep.push(it); } };
      ends.forEach(function (ep) { if (ep.id === activeId || ep.val <= 30 || ep.val >= 99) pickEnd(ep); });
      ends.forEach(function (ep) { if (keep.length < 8) pickEnd(ep); });
      ends = keep;
    }
    var pillH = 14;
    var pillGap = 16;
    ends.sort(function (a, b) { return a.y - b.y; });
    for (var e = 0; e < ends.length; e++) {
      var ly = U.clamp(ends[e].y, y1 + pillH / 2, y0 - pillH / 2);
      if (e > 0 && ly - ends[e - 1].ly < pillGap) ly = ends[e - 1].ly + pillGap;
      ends[e].ly = ly;
    }
    if (ends.length && ends[ends.length - 1].ly > y0 - pillH / 2) {
      ends[ends.length - 1].ly = y0 - pillH / 2;
      for (var b = ends.length - 2; b >= 0; b--) {
        if (ends[b + 1].ly - ends[b].ly < pillGap) {
          ends[b].ly = Math.max(y1 + pillH / 2, ends[b + 1].ly - pillGap);
        }
      }
    }
    var lx = x1 + 6;
    for (var j = 0; j < ends.length; j++) {
      var item = ends[j];
      var tag = shortTag(item.label);
      var pw = tagWidth(tag);
      var py = item.ly - pillH / 2;
      var eSpot = hasActive && item.id === activeId;
      var eDim = hasActive && item.id !== activeId;
      if (x1 - item.x <= 14 && Math.abs(item.ly - item.y) > 2) {
        svg += '<line class="leader" x1="' + (item.x + 3.5).toFixed(1) + '" y1="' + item.y.toFixed(1) +
          '" x2="' + lx.toFixed(1) + '" y2="' + item.ly.toFixed(1) + '"/>';
      }
      svg += '<g class="endtag' + (eSpot ? ' is-spot' : (eDim ? ' is-dim' : '')) + '" data-endtag="' + U.esc(item.id) + '">' +
        '<rect class="endpill" x="' + lx.toFixed(1) + '" y="' + py.toFixed(1) +
        '" width="' + pw + '" height="' + pillH + '" rx="3"/>' +
        '<circle cx="' + (lx + 6).toFixed(1) + '" cy="' + item.ly.toFixed(1) +
        '" r="2.5" fill="' + U.esc(item.color) + '"/>' +
        '<text class="endlabel" x="' + (lx + 11.5).toFixed(1) + '" y="' + (item.ly + 3.2).toFixed(1) +
        '">' + U.esc(tag) + '</text></g>';
    }

    if (!anyLine) {
      svg += '<text class="tlabel" x="' + ((x0 + x1) / 2) + '" y="' + ((y0 + y1) / 2) + '" text-anchor="middle">' +
        U.esc(opts.emptyText || QM.t('trend.noHistory')) + '</text>';
    }

    svg += '<line class="cross" x1="0" x2="0" y1="' + y1 + '" y2="' + y0 + '" visibility="hidden"/>';
    svg += '<g class="cross-dots" visibility="hidden"></g>';
    svg += '<rect class="hit" x="' + x0 + '" y="' + y1 + '" width="' + (x1 - x0) + '" height="' + (y0 - y1) + '"/>';
    svg += '</svg>';

    var zoomBar = '';
    if (opts.showZoom) {
      var zooms = opts.zoomOptions || ['auto', '1h', '5h', '24h', '7d'];
      zoomBar = '<div class="chart-toolbar"><div class="seg" role="group">' +
        zooms.map(function (z) {
          var lbl = z === 'auto' ? QM.tr('自适应', 'Auto') : z;
          return '<button type="button" data-chart-zoom="' + U.esc(z) + '" aria-pressed="' +
            (zoom === z ? 'true' : 'false') + '">' + U.esc(lbl) + '</button>';
        }).join('') + '</div></div>';
    }

    var legend = '';
    if (all.length > 1) {
      var hiddenCount = all.filter(function (s) { return !!legendOff[s.id]; }).length;
      var restoreBtn = hiddenCount > 0
        ? '<button type="button" class="legend-restore" data-legend-restore="1">' +
          U.esc(QM.i18nHas && QM.i18nHas('ctx.restoreTrend') ? QM.t('ctx.restoreTrend') : QM.tr('全部恢复', 'Show all')) +
          '</button>'
        : '';
      legend = '<div class="legend-wrap"><div class="legend" role="group" aria-label="' + U.esc(QM.t('trend.legend')) + '">' +
        all.map(function (s) {
          var off = !!legendOff[s.id];
          var spot = !off && activeId === s.id;
          return '<button type="button" data-legend="' + U.esc(s.id) + '" aria-pressed="' + (off ? 'false' : 'true') + '"' +
            (spot ? ' class="is-spot"' : '') + ' style="--series-color:' + U.esc(s._color) + '">' +
            '<i style="background:' + U.esc(s._color) + '"></i>' + U.esc(s.label) + '</button>';
        }).join('') + restoreBtn + '</div><div class="legend-fade" aria-hidden="true"></div></div>';
    }

    el.innerHTML = zoomBar + '<div class="chart-wrap">' + svg + '<div class="chart-tip" hidden></div></div>' + legend;
    wire(el, opts, all, prepared, dom, x, y, x0, x1, width, height, zoom, activeId);
  }

  function toggleClass(node, cls, on) {
    if (node && node.classList && node.classList.toggle) node.classList.toggle(cls, !!on);
  }

  function applySpotlight(el, spotId, singleId) {
    if (!el || !el.querySelectorAll) return;
    var hasSpot = !!spotId;
    var nodes = el.querySelectorAll('[data-series-id]');
    for (var i = 0; i < nodes.length; i++) {
      var id = nodes[i].getAttribute('data-series-id');
      toggleClass(nodes[i], 'is-spot', hasSpot && id === spotId);
      toggleClass(nodes[i], 'is-dim', hasSpot && id !== spotId);
    }
    var areas = el.querySelectorAll('[data-series-area]');
    for (var a = 0; a < areas.length; a++) {
      var aid = areas[a].getAttribute('data-series-area');
      toggleClass(areas[a], 'is-spot', hasSpot ? aid === spotId : aid === singleId);
    }
    var projs = el.querySelectorAll('[data-series-proj]');
    for (var p = 0; p < projs.length; p++) {
      toggleClass(projs[p], 'is-dim', hasSpot && projs[p].getAttribute('data-series-proj') !== spotId);
    }
    var dots = el.querySelectorAll('[data-series-dot]');
    for (var d = 0; d < dots.length; d++) {
      var did = dots[d].getAttribute('data-series-dot');
      toggleClass(dots[d], 'is-dim', hasSpot && did !== spotId);
      dots[d].setAttribute('r', hasSpot && did === spotId ? '4' : '3');
    }
    var tags = el.querySelectorAll('[data-endtag]');
    for (var t = 0; t < tags.length; t++) {
      var tid = tags[t].getAttribute('data-endtag');
      toggleClass(tags[t], 'is-spot', hasSpot && tid === spotId);
      toggleClass(tags[t], 'is-dim', hasSpot && tid !== spotId);
    }
    var btns = el.querySelectorAll('[data-legend]');
    for (var b = 0; b < btns.length; b++) {
      var bid = btns[b].getAttribute('data-legend');
      toggleClass(btns[b], 'is-spot', hasSpot && bid === spotId && btns[b].getAttribute('aria-pressed') !== 'false');
    }
  }

  function wire(el, opts, all, prepared, dom, x, y, x0, x1, width, height, zoom, baseSpotId) {
    var svg = el.querySelector('svg.chart');
    var tip = el.querySelector('.chart-tip');
    var cross = el.querySelector('.cross');
    var crossDots = el.querySelector('.cross-dots');
    if (!svg || !tip || !cross) return;
    var cursor = dom[1];
    var singleId = prepared.length === 1 ? prepared[0].s.id : null;
    var currentSpot = baseSpotId;

    function show(t, clientRatio) {
      cursor = Math.max(dom[0], Math.min(dom[1], t));
      var px = x(cursor);
      cross.setAttribute('x1', px.toFixed(1));
      cross.setAttribute('x2', px.toFixed(1));
      cross.setAttribute('visibility', 'visible');

      var tol = (dom[1] - dom[0]) / 24;
      var hits = [];
      prepared.forEach(function (item) {
        var pts = item.pts;
        if (!pts || !pts.length) return;
        var best = null;
        for (var i = 0; i < pts.length; i++) {
          var d = Math.abs(pts[i][0] - cursor);
          if (!best || d < best.d) best = { d: d, p: pts[i] };
        }
        if (!best || best.d > tol) return;
        hits.push({ s: item.s, val: best.p[1], px: x(best.p[0]), py: y(best.p[1]) });
      });

      if (!hits.length) {
        if (crossDots) crossDots.setAttribute('visibility', 'hidden');
        tip.hidden = true;
        return;
      }

      if (crossDots) {
        crossDots.innerHTML = hits.map(function (h) {
          var isSpot = currentSpot === h.s.id;
          return '<circle cx="' + px.toFixed(1) + '" cy="' + h.py.toFixed(1) + '" r="' + (isSpot ? '4.2' : '3.2') +
            '" fill="' + U.esc(h.s._color) + '" stroke="var(--surface)" stroke-width="1.5"/>';
        }).join('');
        crossDots.setAttribute('visibility', 'visible');
      }

      hits.sort(function (a, b) { return b.val - a.val; });
      var shown = hits.slice(0, 8);
      var rows = shown.map(function (h) {
        var isSpot = currentSpot === h.s.id;
        return '<div class="chart-tip-row' + (isSpot ? ' is-spot' : '') + '"><span><i style="background:' +
          U.esc(h.s._color) + '"></i>' + U.esc(h.s.label) + '</span><b class="num">' +
          U.esc(F.percentText(h.val)) + '%</b></div>';
      }).join('');
      var more = hits.length > 8
        ? '<div class="chart-tip-more">+' + (hits.length - 8) + '</div>'
        : '';

      tip.innerHTML = '<div class="chart-tip-head"><span class="num">' + U.esc(F.clock(cursor)) + '</span>' +
        (zoom && zoom !== 'auto' ? '<small class="num">' + U.esc(zoom) + '</small>' : '') + '</div>' +
        rows + more;
      tip.hidden = false;
      var placeLeft = clientRatio != null ? clientRatio > 0.56 : px > (x0 + (x1 - x0) * 0.56);
      tip.style.left = (placeLeft ? Math.max(4, px - 172) : Math.min(width - 166, px + 12)) + 'px';
      tip.style.top = '8px';
    }

    function hide() {
      cross.setAttribute('visibility', 'hidden');
      if (crossDots) crossDots.setAttribute('visibility', 'hidden');
      tip.hidden = true;
    }

    svg.addEventListener('mousemove', function (event) {
      var rect = svg.getBoundingClientRect();
      if (!rect || !rect.width) return;
      var px = (event.clientX - rect.left) * (width / rect.width);
      if (px < x0 || px > x1) { hide(); return; }
      var ratio = (event.clientX - rect.left) / rect.width;
      show(dom[0] + (px - x0) / (x1 - x0) * (dom[1] - dom[0]), ratio);
    });
    svg.addEventListener('mouseleave', hide);
    svg.addEventListener('blur', hide);
    svg.addEventListener('click', function (event) {
      var tag = event.target && event.target.closest ? event.target.closest('[data-endtag]') : null;
      if (!tag) return;
      var id = tag.getAttribute('data-endtag');
      currentSpot = currentSpot === id ? null : id;
      if (QM.S) QM.S.trendFocusId = currentSpot;
      applySpotlight(el, currentSpot, singleId);
      if (typeof opts.onFocus === 'function') opts.onFocus(currentSpot);
    });
    svg.addEventListener('keydown', function (event) {
      var step = (dom[1] - dom[0]) / 40;
      if (event.key === 'ArrowLeft') { show(cursor - step); event.preventDefault(); }
      else if (event.key === 'ArrowRight') { show(cursor + step); event.preventDefault(); }
      else if (event.key === 'Home') { show(dom[0]); event.preventDefault(); }
      else if (event.key === 'End') { show(dom[1]); event.preventDefault(); }
      else if (event.key === 'Escape') hide();
    });

    var toolbar = el.querySelector('.chart-toolbar');
    if (toolbar) {
      toolbar.addEventListener('click', function (event) {
        var btn = event.target && event.target.closest ? event.target.closest('[data-chart-zoom]') : null;
        if (!btn) return;
        var nextZoom = btn.getAttribute('data-chart-zoom');
        if (QM.S) QM.S.trendZoom = nextZoom;
        var nextOpts = Object.assign({}, opts, { zoom: nextZoom });
        render(el, nextOpts);
        if (typeof opts.onZoom === 'function') opts.onZoom(nextZoom);
      });
    }

    var legend = el.querySelector('.legend');
    var legendFade = el.querySelector('.legend-fade');
    if (legend) {
      var syncFade = function () {
        if (!legendFade || !legendFade.style) return;
        var over = (legend.scrollWidth || 0) - (legend.scrollLeft || 0) - (legend.clientWidth || 0) > 2;
        legendFade.style.opacity = over ? '1' : '0';
      };
      syncFade();
      if (legend.addEventListener) legend.addEventListener('scroll', syncFade, { passive: true });
      legend.addEventListener('click', function (event) {
        var restore = event.target && event.target.closest ? event.target.closest('[data-legend-restore]') : null;
        if (restore) {
          if (QM.S) QM.S.legendOff = {};
          render(el, opts);
          return;
        }
        var btn = event.target && event.target.closest ? event.target.closest('[data-legend]') : null;
        if (!btn) return;
        var id = btn.getAttribute('data-legend');
        if (QM.S) QM.S.legendOff[id] = !QM.S.legendOff[id];
        render(el, opts);
        var nextBtn = el.querySelector('[data-legend="' + id.replace(/["\\]/g, '\\$&') + '"]');
        if (nextBtn) nextBtn.focus({ preventScroll: true });
      });
      legend.addEventListener('mouseover', function (event) {
        var btn = event.target && event.target.closest ? event.target.closest('[data-legend]') : null;
        if (!btn || btn.getAttribute('aria-pressed') === 'false') return;
        var id = btn.getAttribute('data-legend');
        currentSpot = id;
        applySpotlight(el, id, singleId);
      });
      legend.addEventListener('mouseleave', function () {
        currentSpot = baseSpotId;
        applySpotlight(el, baseSpotId, singleId);
      });
    }
  }

  QM.chart = {
    render: render,
    spark: spark,
    smoothPath: smoothPath,
    seriesColor: seriesColor,
    applySpotlight: applySpotlight,
    fmtClock: function (ms) { return F.clock(ms); }
  };
})();
