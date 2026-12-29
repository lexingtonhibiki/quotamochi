/* QuotaMochi · 趋势图（SVG）
 * 只画宿主给的历史点；没有历史时只画当前读数，不补线。
 * 预测线只来自宿主的 forecast 点或 exhaustAt，不自行外推。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var F = QM.format, U = QM.util;

  var PAD = { top: 24, right: 60, bottom: 24, left: 34 };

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

  function extent(series, now) {
    var lo = Infinity, hi = -Infinity;
    series.forEach(function (s) {
      (s.pts || []).forEach(function (p) {
        if (p[0] < lo) lo = p[0];
        if (p[0] > hi) hi = p[0];
      });
      (s.forecast || []).forEach(function (p) {
        if (p[0] < lo) lo = p[0];
        if (p[0] > hi) hi = p[0];
      });
      if (s.exhaustAt) { if (s.exhaustAt > hi) hi = s.exhaustAt; }
    });
    if (!isFinite(lo) || !isFinite(hi)) { lo = now - 3600000; hi = now; }
    if (hi <= lo) { hi = lo + 60000; }
    return [lo, hi];
  }

  function path(points, x, y) {
    var d = '';
    for (var i = 0; i < points.length; i++) {
      d += (i ? 'L' : 'M') + x(points[i][0]).toFixed(1) + ' ' + y(points[i][1]).toFixed(1);
    }
    return d;
  }

  /** 恢复跳变：相邻两点上升超过 5 个点。 */
  function resetMarks(pts) {
    var out = [];
    for (var i = 1; i < pts.length; i++) {
      if (pts[i][1] - pts[i - 1][1] > 5) out.push(pts[i][0]);
    }
    return out;
  }

  function spark(pts, color, width, height) {
    var w = width || 64, hgt = height || 16;
    if (!pts || pts.length < 2) {
      return '<svg class="spark" viewBox="0 0 ' + w + ' ' + hgt + '" aria-hidden="true"></svg>';
    }
    var lo = Infinity, hi = -Infinity;
    pts.forEach(function (p) { if (p[0] < lo) lo = p[0]; if (p[0] > hi) hi = p[0]; });
    var x = function (t) { return hi > lo ? (t - lo) / (hi - lo) * (w - 2) + 1 : w / 2; };
    var y = function (v) { return hgt - 1 - (U.clamp(v, 0, 100) / 100) * (hgt - 2); };
    return '<svg class="spark" viewBox="0 0 ' + w + ' ' + hgt + '" aria-hidden="true">' +
      '<path d="' + path(pts, x, y) + '" fill="none" stroke="' + U.esc(color || 'var(--ink-2)') +
      '" stroke-width="1.25" stroke-linejoin="round" stroke-linecap="round"/></svg>';
  }

  /**
   * opts = { series:[{id,label,color,pts,forecast,exhaustAt}], now, threshold, height, emptyText }
   */
  function render(el, opts) {
    if (!el) return;
    var series = (opts.series || []).filter(function (s) { return !QM.S.legendOff[s.id]; });
    var all = opts.series || [];
    var width = Math.max(240, el.clientWidth || 640);
    var height = opts.height || 220;
    var now = opts.now || Date.now();
    var x0 = PAD.left, x1 = width - PAD.right;
    var y0 = height - PAD.bottom, y1 = PAD.top;
    var dom = extent(series.length ? series : all, now);
    var x = function (t) { return x0 + (t - dom[0]) / nice(dom[1] - dom[0]) * (x1 - x0); };
    var y = function (v) { return y0 - (U.clamp(v, 0, 100) / 100) * (y0 - y1); };

    var svg = '<svg class="chart" viewBox="0 0 ' + width + ' ' + height + '" width="' + width +
      '" height="' + height + '" role="img" tabindex="0" aria-label="' +
      U.esc(QM.t('trend.title')) + '">';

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

    /* 预警阈值 */
    if (opts.threshold != null) {
      svg += '<line class="thresh" x1="' + x0 + '" x2="' + x1 + '" y1="' + y(opts.threshold).toFixed(1) +
        '" y2="' + y(opts.threshold).toFixed(1) + '"/>';
    }

    /* 现在 */
    if (now >= dom[0] && now <= dom[1]) {
      svg += '<line class="axis" x1="' + x(now).toFixed(1) + '" x2="' + x(now).toFixed(1) +
        '" y1="' + y1 + '" y2="' + y0 + '"/>';
      svg += '<text class="xtick" x="' + x(now).toFixed(1) + '" y="' + (y0 + 14) + '" text-anchor="middle">' +
        U.esc(QM.t('trend.now')) + '</text>';
    }

    var anyLine = false;
    var ends = [];
    series.forEach(function (s) {
      var pts = (s.pts || []).filter(function (p) { return p[1] != null && isFinite(p[1]); });
      var color = s.color || 'var(--accent)';
      if (pts.length >= 2) {
        anyLine = true;
        resetMarks(pts).forEach(function (t) {
          svg += '<line class="reset-mark" x1="' + x(t).toFixed(1) + '" x2="' + x(t).toFixed(1) +
            '" y1="' + y1 + '" y2="' + y0 + '"/>';
        });
        svg += '<path class="series" d="' + path(pts, x, y) + '" stroke="' + U.esc(color) + '"/>';
      }
      /* 预测：宿主 forecast 点优先；否则只连到宿主给的 exhaustAt。 */
      var fc = (s.forecast || []).filter(function (p) { return p[1] != null; });
      if (!fc.length && s.exhaustAt && pts.length) {
        fc = [pts[pts.length - 1], [s.exhaustAt, 0]];
      }
      if (fc.length >= 2) {
        svg += '<path class="series-proj" d="' + path(fc, x, y) + '" stroke="' + U.esc(color) + '"/>';
      }
      if (pts.length) {
        var last = pts[pts.length - 1];
        svg += '<circle class="dot" cx="' + x(last[0]).toFixed(1) + '" cy="' + y(last[1]).toFixed(1) +
          '" r="3" fill="' + U.esc(color) + '"/>';
        ends.push({ x: x(last[0]), y: y(last[1]), label: s.label, color: color });
      }
    });

    /* 右侧独立留白区胶囊标签：双向防重叠，绝不压住预测虚线。 */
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
      if (x1 - item.x <= 14 && Math.abs(item.ly - item.y) > 2) {
        svg += '<line class="leader" x1="' + (item.x + 3.5).toFixed(1) + '" y1="' + item.y.toFixed(1) +
          '" x2="' + lx.toFixed(1) + '" y2="' + item.ly.toFixed(1) + '"/>';
      }
      svg += '<g class="endtag">' +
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
    svg += '<rect class="hit" x="' + x0 + '" y="' + y1 + '" width="' + (x1 - x0) + '" height="' + (y0 - y1) + '"/>';
    svg += '</svg>';

    var legend = '';
    if (all.length > 1) {
      legend = '<div class="legend" role="group" aria-label="' + U.esc(QM.t('trend.legend')) + '">' +
        all.map(function (s) {
          var off = !!QM.S.legendOff[s.id];
          return '<button type="button" data-legend="' + U.esc(s.id) + '" aria-pressed="' + (off ? 'false' : 'true') + '">' +
            '<i style="background:' + U.esc(s.color || 'var(--accent)') + '"></i>' + U.esc(s.label) + '</button>';
        }).join('') + '</div>';
    }

    el.innerHTML = '<div class="chart-wrap">' + svg + '<div class="chart-tip" hidden></div></div>' + legend;
    wire(el, series, dom, x, y, x0, x1, width, height);
  }

  function wire(el, series, dom, x, y, x0, x1, width, height) {
    var svg = el.querySelector('svg.chart');
    var tip = el.querySelector('.chart-tip');
    var cross = el.querySelector('.cross');
    if (!svg || !tip || !cross) return;
    var cursor = dom[1];

    function show(t) {
      cursor = Math.max(dom[0], Math.min(dom[1], t));
      var px = x(cursor);
      cross.setAttribute('x1', px.toFixed(1));
      cross.setAttribute('x2', px.toFixed(1));
      cross.setAttribute('visibility', 'visible');
      var tol = (dom[1] - dom[0]) / 60;
      var rows = '';
      series.forEach(function (s) {
        var pts = (s.pts || []).filter(function (p) { return p[1] != null; });
        if (!pts.length) return;
        var best = null;
        for (var i = 0; i < pts.length; i++) {
          var d = Math.abs(pts[i][0] - cursor);
          if (!best || d < best.d) best = { d: d, p: pts[i] };
        }
        if (!best || best.d > tol) return;
        rows += '<div><span><i style="background:' + U.esc(s.color || 'var(--accent)') + '"></i>' +
          U.esc(s.label) + '</span><b class="num">' + U.esc(F.percentText(best.p[1])) + '%</b></div>';
      });
      if (!rows) { tip.hidden = true; return; }
      tip.innerHTML = '<div><span class="num">' + U.esc(F.clock(cursor)) + '</span></div>' + rows;
      tip.hidden = false;
      tip.style.left = Math.min(width - 140, Math.max(0, px - 60)) + 'px';
      tip.style.top = '8px';
    }

    function hide() {
      cross.setAttribute('visibility', 'hidden');
      tip.hidden = true;
    }

    svg.addEventListener('mousemove', function (event) {
      var rect = svg.getBoundingClientRect();
      var px = (event.clientX - rect.left) * (width / rect.width);
      if (px < x0 || px > x1) { hide(); return; }
      show(dom[0] + (px - x0) / (x1 - x0) * (dom[1] - dom[0]));
    });
    svg.addEventListener('mouseleave', hide);
    svg.addEventListener('blur', hide);
    svg.addEventListener('keydown', function (event) {
      var step = (dom[1] - dom[0]) / 40;
      if (event.key === 'ArrowLeft') { show(cursor - step); event.preventDefault(); }
      else if (event.key === 'ArrowRight') { show(cursor + step); event.preventDefault(); }
      else if (event.key === 'Home') { show(dom[0]); event.preventDefault(); }
      else if (event.key === 'End') { show(dom[1]); event.preventDefault(); }
      else if (event.key === 'Escape') hide();
    });

    var legend = el.querySelector('.legend');
    if (legend) {
      legend.addEventListener('click', function (event) {
        var btn = event.target.closest('[data-legend]');
        if (!btn) return;
        var id = btn.getAttribute('data-legend');
        QM.S.legendOff[id] = !QM.S.legendOff[id];
        QM.render('overview');
      });
    }
  }

  QM.chart = {
    render: render,
    spark: spark,
    fmtClock: function (ms) { return F.clock(ms); }
  };
})();
