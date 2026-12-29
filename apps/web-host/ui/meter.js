/* QuotaMochi · 电量条（前沿 Edge）与窗口单元
 * 消耗从「前沿」被感知：填充长度是剩余额度，前沿竖线是当前边界，
 * 残影标出上一次采样到这一次之间的位移；颜色温度跟随速率档位。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var F = QM.format, U = QM.util;

  var TICKS = { telemetry: true, swiss: true };
  var CAPSULE = { mochi: true };
  var SHAPE_OF_STYLE = { sparks: 'spark', embers: 'chip', pixels: 'pixel' };

  /* 每次 ingest 只允许每个窗口播一次残影，避免无关重绘时重放。 */
  var ghostSeen = Object.create(null);

  function begin() { ghostSeen = Object.create(null); }

  function shapeOf(style) {
    return SHAPE_OF_STYLE[style] || 'spark';
  }

  /** 填充色：额度颜色（宿主 quotaColors），没有时退回强调色。 */
  function quotaColor(state) {
    var s = QM.S.settings;
    if (state === 'critical' || state === 'exhausted') {
      return s.urgentColor ? 'rgb(' + s.urgentColor.join(',') + ')' : 'var(--critical)';
    }
    if (state === 'low') {
      return s.watchColor ? 'rgb(' + s.watchColor.join(',') + ')' : 'var(--low)';
    }
    if (state === 'ok') {
      return s.healthyColor ? 'rgb(' + s.healthyColor.join(',') + ')' : 'var(--accent)';
    }
    return 'var(--ink-3)';
  }

  /** 前沿色：状态与速率档位取更严重的一档。 */
  function edgeColor(state, tier) {
    if (state === 'critical' || state === 'exhausted' || tier === 'extreme') return 'var(--critical)';
    if (state === 'low' || tier === 'fast') return 'var(--low)';
    return 'var(--ink)';
  }

  function onFill(fillCss) {
    /* 宿主颜色是 rgb(...) 形式时才能算对比；变量形式退回白字。 */
    var m = /^rgb\((\d+),\s*(\d+),\s*(\d+)\)$/.exec(fillCss || '');
    if (!m) return '#FFFFFF';
    var hex = U.toHex([Number(m[1]), Number(m[2]), Number(m[3])]);
    return QM.color.onFill(hex).hex;
  }

  /**
   * o = { pct, state, tier, color, ghostFrom, ghostTo, ghostDir, inside, dot, key }
   */
  function html(o) {
    var s = QM.S.settings;
    var material = QM.S.material;
    var pct = o.pct == null || !isFinite(o.pct) ? 0 : U.clamp(o.pct, 0, 100);
    var fill = o.color || quotaColor(o.state);
    var style = '--pct:' + pct.toFixed(2) + ';--meter-color:' + fill + ';' +
      '--meter-edge:' + edgeColor(o.state, o.tier) + ';--meter-on-fill:' + onFill(fill) + ';';
    var ghost = '';
    if (o.ghostFrom != null && o.ghostTo != null && o.ghostTo > o.ghostFrom && !ghostSeen[o.key]) {
      ghostSeen[o.key] = true;
      ghost = '<span class="meter-ghost" data-ghost-dir="' + (o.ghostDir || 'right') + '"></span>';
      style += '--ghost-from:' + o.ghostFrom.toFixed(2) + ';--ghost-to:' + o.ghostTo.toFixed(2) + ';';
    }
    var inside = '';
    if (o.inside) {
      inside = '<span class="meter-text is-outlined"><span class="t-fill">' + U.esc(o.inside) +
        '</span><span class="t-track">' + U.esc(o.inside) + '</span></span>';
    }
    var dot = o.dot ? '<span class="meter-dot" aria-hidden="true"></span>' : '';
    return '<span class="meter' + (o.inside ? ' meter-inside' : '') + '"' +
      ' data-state="' + U.esc(o.state || 'ok') + '"' +
      (TICKS[material] ? ' data-ticks="1"' : '') +
      (CAPSULE[material] ? ' data-capsule="1"' : '') +
      ' style="' + U.esc(style) + '"' +
      (o.key ? ' data-meter="' + U.esc(o.key) + '"' : '') +
      ' role="meter" aria-valuemin="0" aria-valuemax="100"' +
      (o.pct == null ? ' aria-valuetext="' + U.esc(QM.t('state.' + (o.state || 'none'))) + '"'
        : ' aria-valuenow="' + Math.round(pct) + '"') +
      '><span class="meter-track"><span class="meter-fill"></span></span>' + ghost +
      '<span class="meter-edge"></span>' + inside + dot + '</span>';
  }

  /** 窗口单元：值 + 恢复时间 + 条 + 元信息行。行高固定，元信息为空也占位。 */
  function cell(w, o) {
    o = o || {};
    var s = QM.S.settings;
    var valueText = w.remainingText || (w.pct == null ? '—' : F.percentText(w.pct) + '%');
    var parts = /^(.*?)(%| tokens| 次| credits| req)$/.exec(valueText);
    var main = parts ? parts[1] : valueText;
    var unit = parts ? parts[2] : '';
    var timeText = w.resetText || '—';
    var soon = w.resetMin != null && w.resetMin < 60;
    var ghostFrom = w._ghostFrom, ghostTo = w._ghostTo;
    var dot = w.predictMin != null && w.resetMin != null && w.predictMin < w.resetMin;

    return '<div class="wcell" data-key="' + U.esc(w.key) + '" data-state="' + U.esc(w.state) + '">' +
      '<div class="wcell-top">' +
      '<span class="wcell-value num" data-state="' + U.esc(w.state) + '">' +
      (w.glyph ? '<span class="glyph" aria-hidden="true">' + U.esc(w.glyph) + '</span>' : '') +
      U.esc(main) + (unit ? '<small>' + U.esc(unit.trim()) + '</small>' : '') + '</span>' +
      (s.countdown && o.showReset !== false
        ? '<span class="wcell-time num" data-unknown="' + (w.resetText ? 'false' : 'true') + '"' +
          (soon ? ' data-heavy="true"' : '') +
          (w.resetAbs ? ' title="' + U.esc(w.resetAbs) + '"' : '') + '>' +
          (w.resetText ? '↻' + U.esc(timeText) : U.esc(timeText)) + '</span>'
        : '<span class="wcell-time"></span>') +
      '</div>' +
      '<div class="wcell-meter">' + html({
        pct: w.pct, state: w.state, tier: w.tier, key: w.rateKey,
        ghostFrom: ghostFrom, ghostTo: ghostTo, ghostDir: w._ghostDir,
        inside: o.inside ? valueText : null, dot: dot
      }) + '</div>' +
      '<div class="wcell-meta" data-tone="' + U.esc((w.meta && w.meta.tone) || '') + '">' +
      U.esc((w.meta && w.meta.text) || '') + '</div>' +
      '</div>';
  }

  /** 余额等标量：只有数值，没有条，也没有恢复时间。 */
  function scalarCell(scalar) {
    var text = scalar.text || F.money(scalar) || '—';
    return '<div class="wcell wcell-balance" data-state="balance">' +
      '<div class="wcell-top"><span class="wcell-value num">' + U.esc(text) + '</span>' +
      '<span class="wcell-time"></span></div>' +
      '<div class="wcell-meta" data-tone="muted">' + U.esc(QM.t('state.balance')) + '</div></div>';
  }

  QM.meter = {
    begin: begin,
    html: html,
    cell: cell,
    scalarCell: scalarCell,
    quotaColor: quotaColor,
    edgeColor: edgeColor,
    shapeOf: shapeOf,
    TICKS: TICKS,
    CAPSULE: CAPSULE
  };
})();
