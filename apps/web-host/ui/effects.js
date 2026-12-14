/* QuotaMochi · 消耗特效（独立 Canvas，不参与布局）
 * 硬约束：
 *   1. 只由真实样本驱动——没有新样本就没有冲击，缓存样本与重置跳变都不算消耗；
 *   2. 静息时不重绘——粒子池空且没有排队冲击时，rAF 完全停止；
 *      持续档位的余晖是静态信息，只在状态变化或尺寸变化时画一次，不占帧；
 *   3. 减少动态时不启动 rAF、不画粒子与浮字，只保留静态余晖线。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var U = QM.util, F = QM.format;

  var POOL = 96;
  var TIER_INDEX = { rest: 0, light: 1, fast: 2, extreme: 3 };
  var PARAMS = {
    light: { k: 1.5, cap: 3, float: 'drop1', ring: false, maxMs: 760 },
    fast: { k: 3, cap: 8, float: 'always', ring: false, maxMs: 900 },
    extreme: { k: 5, cap: 16, float: 'bold', ring: true, maxMs: 1150 }
  };
  var STAGGER_MS = 60;
  var FULL_IMPACTS = 4;

  var canvas = null;
  var ctx = null;
  var particles = [];
  var floats = [];
  var rings = [];
  var queue = [];
  var queueStart = 0;
  var raf = 0;
  var last = 0;
  var sustained = Object.create(null);
  var dpr = 1;

  function reduced() { return QM.S.motion === 'reduced'; }

  function ensure() {
    if (canvas) return true;
    canvas = document.getElementById('fx-canvas');
    if (!canvas) return false;
    ctx = canvas.getContext('2d');
    if (!ctx) return false;
    resize();
    window.addEventListener('resize', function () { resize(); paintStatic(); });
    return true;
  }

  function resize() {
    if (!canvas) return;
    dpr = Math.min(2, window.devicePixelRatio || 1);
    canvas.width = Math.round(window.innerWidth * dpr);
    canvas.height = Math.round(window.innerHeight * dpr);
  }

  function shape() {
    var map = { sparks: 'spark', embers: 'chip', pixels: 'pixel' };
    var base = map[QM.S.settings.particleStyle] || 'spark';
    /* 材质 mochi 把粒子改成液滴；其余沿用宿主 effectStyle。 */
    return QM.S.material === 'mochi' ? 'drop' : base;
  }

  function intensity() { return QM.S.settings.intensity / 100; }

  function palette(tier) {
    var colors = QM.S.settings.effectColors;
    var index = tier === 'extreme' ? 2 : tier === 'fast' ? 1 : 0;
    if (colors && colors[index]) return 'rgb(' + colors[index].join(',') + ')';
    return tier === 'extreme' ? 'var(--fx-halo)' : 'var(--fx-ember)';
  }

  function resolveColor(css) {
    if (css.charAt(0) !== 'v') return css;
    var name = css.slice(4, -1);
    var value = getComputedStyle(document.documentElement).getPropertyValue(name).trim();
    return value || '#9A4A12';
  }

  /** 找到一个窗口条的前沿位置；找不到就不画（不凭空落点）。 */
  function anchorOf(key) {
    var el = document.querySelector('[data-meter="' + key.replace(/"/g, '\\"') + '"]');
    if (!el) return null;
    var rect = el.getBoundingClientRect();
    if (!rect.width || !rect.height) return null;
    var pct = parseFloat(el.style.getPropertyValue('--pct')) || 0;
    return {
      x: rect.left + rect.width * (pct / 100),
      y: rect.top + rect.height / 2,
      h: rect.height,
      w: rect.width
    };
  }

  function spawn(a, tier, n) {
    var p = PARAMS[tier];
    if (!p) return;
    if (QM.S.settings.intensity <= 0) return;
    var count = Math.min(p.cap, Math.max(1, Math.round(n * intensity())));
    var kind = shape();
    var color = resolveColor(palette(tier));
    for (var i = 0; i < count && particles.length < POOL; i++) {
      var angle = (Math.random() - 0.5) * Math.PI * 0.9;
      var speed = (18 + Math.random() * 46) * (tier === 'extreme' ? 1.5 : tier === 'fast' ? 1.15 : 0.8);
      particles.push({
        x: a.x, y: a.y + (Math.random() - 0.5) * a.h,
        vx: -Math.abs(Math.cos(angle)) * speed,
        vy: Math.sin(angle) * speed - 6,
        life: 0, max: p.maxMs * (0.7 + Math.random() * 0.3),
        size: tier === 'extreme' ? 2.6 : tier === 'fast' ? 2.1 : 1.7,
        color: color, kind: kind
      });
    }
  }

  function addFloat(a, tier, delta) {
    var p = PARAMS[tier];
    if (!p || p.float === 'none') return;
    var text = p.float === 'drop1' ? F.deltaText(Math.max(0.1, Math.round(delta * 10) / 10))
      : F.deltaText(delta);
    floats.push({
      x: a.x, y: a.y - a.h, text: text,
      bold: p.float === 'bold', life: 0, max: 900,
      color: resolveColor(tier === 'extreme' ? 'var(--critical)' : 'var(--ink)')
    });
  }

  function addRing(a, tier) {
    if (!PARAMS[tier] || !PARAMS[tier].ring) return;
    rings.push({ x: a.x, y: a.y, life: 0, max: 620, r0: 3, r1: 16 });
  }

  /** 一次冲击：按行序错开 60ms，最多 4 条完整冲击。 */
  function impact(key, tier, delta, index) {
    if (reduced()) return;
    if (TIER_INDEX[tier] < TIER_INDEX.light) return;
    if (index >= FULL_IMPACTS) return;
    if (!queue.length) queueStart = 0;
    queue.push({ key: key, tier: tier, delta: delta, at: index * STAGGER_MS });
    kick();
  }

  function drain(now) {
    if (!queueStart) queueStart = now;
    var elapsed = now - queueStart;
    for (var i = queue.length - 1; i >= 0; i--) {
      if (queue[i].at > elapsed) continue;
      var q = queue[i];
      var a = anchorOf(q.key);
      if (a) {
        spawn(a, q.tier, PARAMS[q.tier].k);
        addFloat(a, q.tier, q.delta);
        addRing(a, q.tier);
      }
      queue.splice(i, 1);
    }
    if (!queue.length) queueStart = 0;
  }

  function animated() {
    return particles.length || floats.length || rings.length || queue.length;
  }

  function kick() {
    if (reduced()) return;
    if (raf) return;
    if (!animated()) return;
    if (!ensure()) return;
    last = 0;
    raf = window.requestAnimationFrame(frame);
  }

  function frame(ts) {
    raf = 0;
    if (reduced()) { clear(); paintStatic(); return; }
    if (!last) last = ts;
    var dt = Math.min(48, ts - last);
    last = ts;

    drain(ts);
    step(dt);
    paint();

    if (animated()) raf = window.requestAnimationFrame(frame);
    else paintStatic();   /* 动画结束后只留静态余晖，不再请求下一帧 */
  }

  function step(dt) {
    var gravity = QM.S.settings.gravity / 100;
    var spread = QM.S.settings.spread / 100;
    var i;
    for (i = particles.length - 1; i >= 0; i--) {
      var p = particles[i];
      p.life += dt;
      if (p.life >= p.max) { particles.splice(i, 1); continue; }
      p.vy += 60 * gravity * (dt / 1000);
      p.vx *= 1 - 0.6 * (dt / 1000);
      p.x += p.vx * spread * (dt / 1000);
      p.y += p.vy * (dt / 1000);
    }
    for (i = floats.length - 1; i >= 0; i--) {
      floats[i].life += dt;
      floats[i].y -= 14 * (dt / 1000);
      if (floats[i].life >= floats[i].max) floats.splice(i, 1);
    }
    for (i = rings.length - 1; i >= 0; i--) {
      rings[i].life += dt;
      if (rings[i].life >= rings[i].max) rings.splice(i, 1);
    }
  }

  function begin() {
    if (!ctx) return false;
    ctx.setTransform(dpr, 0, 0, dpr, 0, 0);
    ctx.clearRect(0, 0, window.innerWidth, window.innerHeight);
    return true;
  }

  /** 持续档位的余晖：暗面用叠加发光，亮面只画细线。这是静态信息，不占帧。 */
  function drawSustained() {
    var glow = getComputedStyle(document.documentElement).getPropertyValue('--fx-glow').trim() === '1';
    for (var key in sustained) {
      if (!sustained[key]) continue;
      var a = anchorOf(key);
      if (!a) continue;
      var tier = sustained[key].tier;
      ctx.globalAlpha = glow ? 0.5 : 0.35;
      ctx.strokeStyle = resolveColor(palette(tier));
      ctx.lineWidth = tier === 'extreme' ? 2 : 1.25;
      ctx.beginPath();
      ctx.moveTo(a.x, a.y - a.h / 2 - 1);
      ctx.lineTo(a.x, a.y + a.h / 2 + 1);
      ctx.stroke();
    }
    ctx.globalAlpha = 1;
  }

  function paintStatic() {
    if (!ensure()) return;
    if (!begin()) return;
    drawSustained();
  }

  function paint() {
    if (!ctx || !begin()) return;
    drawSustained();

    var i;
    for (i = 0; i < particles.length; i++) {
      var p = particles[i];
      var t = p.life / p.max;
      ctx.globalAlpha = (1 - t) * 0.9;
      ctx.fillStyle = p.color;
      ctx.strokeStyle = p.color;
      if (p.kind === 'spark') {
        ctx.lineWidth = p.size * 0.7;
        ctx.beginPath();
        ctx.moveTo(p.x, p.y);
        ctx.lineTo(p.x - p.vx * 0.02, p.y - p.vy * 0.02);
        ctx.stroke();
      } else if (p.kind === 'pixel') {
        ctx.fillRect(Math.round(p.x), Math.round(p.y), p.size, p.size);
      } else if (p.kind === 'drop') {
        ctx.beginPath();
        ctx.arc(p.x, p.y, p.size * (1 - t * 0.4), 0, Math.PI * 2);
        ctx.fill();
      } else {
        ctx.fillRect(p.x - p.size / 2, p.y - p.size / 2, p.size, p.size);
      }
    }

    for (i = 0; i < rings.length; i++) {
      var r = rings[i];
      var rt = r.life / r.max;
      ctx.globalAlpha = (1 - rt) * 0.6;
      ctx.strokeStyle = resolveColor('var(--fx-halo)');
      ctx.lineWidth = 1.25;
      ctx.beginPath();
      ctx.arc(r.x, r.y, r.r0 + (r.r1 - r.r0) * rt, 0, Math.PI * 2);
      ctx.stroke();
    }

    for (i = 0; i < floats.length; i++) {
      var f = floats[i];
      var ft = f.life / f.max;
      ctx.globalAlpha = ft < 0.15 ? ft / 0.15 : 1 - Math.max(0, (ft - 0.6) / 0.4);
      ctx.fillStyle = f.color;
      ctx.font = (f.bold ? '700 ' : '600 ') + '11px "Segoe UI Variable Text", "Segoe UI", system-ui, sans-serif';
      ctx.textAlign = 'right';
      ctx.fillText(f.text, f.x - 4, f.y);
    }
    ctx.globalAlpha = 1;
  }

  function clear() {
    particles.length = 0;
    floats.length = 0;
    rings.length = 0;
    queue.length = 0;
    queueStart = 0;
  }

  /** 每次宿主状态进入后调用一次；只有真实新样本才产生冲击。 */
  function onState() {
    sustained = Object.create(null);
    if (!QM.S.settings.burn) { clear(); paintStatic(); return; }
    var index = 0;
    var rows = QM.view || [];
    for (var i = 0; i < rows.length; i++) {
      for (var j = 0; j < rows[i].windows.length; j++) {
        var w = rows[i].windows[j];
        var info = QM.S.rates[w.rateKey];
        if (!info) continue;
        if (info.alive && TIER_INDEX[info.tier] >= TIER_INDEX.fast) {
          sustained[w.rateKey] = { tier: info.tier };
        }
        if (QM.S.settings.particleStyle !== 'trail' && !reduced() && info.impact && info.delta > 0) {
          impact(w.rateKey, info.tier, info.delta, index);
          index += 1;
        }
      }
    }
    /* 静态层立刻画一次；动画只在真有冲击排队时启动。 */
    paintStatic();
    if (queue.length) kick();
  }

  /** 试播：把合成样本送进同一条管线（不写任何状态）。 */
  var previewFrame = 0;
  function audition(kind) {
    cancelAnimationFrame(previewFrame);
    var stage = document.getElementById('replica-stage');
    var meter = stage && stage.querySelector('[data-meter][aria-valuenow]');
    var s = QM.S.settings;
    if (!meter || !s.burn || !s.intensity || reduced()) return;
    var reading = meter.parentNode.querySelector('[data-reading]');
    var gear = kind === 'extreme' || kind === 'zero' ? 2 : kind === 'fast' ? 1 : 0;
    var delta = [3, 9, 18][gear];
    var start = kind === 'zero' ? delta : 72;
    var end = kind === 'recover' ? 100 : start - delta;
    var gain = Math.sqrt(s.intensity / 100);
    var color = resolveColor(palette(['light','fast','extreme'][gear]));
    var fx = document.createElement('canvas');
    fx.style.cssText = 'position:absolute;left:0;top:-3px;width:100%;height:10px;pointer-events:none';
    meter.appendChild(fx);
    var c = fx.getContext('2d');
    var began = performance.now(), last = -50, shown;
    function frame(now) {
      if (!fx.isConnected || QM.S.page !== 'theme' || !QM.S.audition) return;
      previewFrame = requestAnimationFrame(frame);
      if (now-last < 32 || document.hidden) return;
      last = now;
      var sec = ((now-began) % 3000)/1000 - 0.45;
      var pct = sec < 0 ? start : end;
      if (shown !== pct) {
        shown = pct;
        meter.style.setProperty('--pct',pct);
        meter.setAttribute('aria-valuenow',pct);
        if (reading) reading.textContent = pct + '%';
      }
      var w = meter.clientWidth, d = window.devicePixelRatio || 1;
      if (fx.width !== Math.round(w*d) || fx.height !== Math.round(10*d)) {
        fx.width = Math.round(w*d); fx.height = Math.round(10*d);
      }
      c.setTransform(d,0,0,d,0,0); c.clearRect(0,0,w,10);
      if (sec<0) return;
      var x = w*pct/100;
      c.fillStyle = kind === 'recover' ? '#13ba92' : color;
      c.globalAlpha = Math.min(1,gain);
      if (kind !== 'recover') c.fillRect(x,3,w*delta/100*Math.pow(1-U.clamp((sec-.30)*1000/s.trail,0,1),2),4);
      var phase = (sec*(.68+gear*.25))%1;
      var pulse = Math.pow(Math.sin(Math.PI*phase),2);
      c.globalAlpha = .24*gain;
      c.beginPath(); c.arc(x,5,4+.45*pulse,0,Math.PI*2); c.fill();
      c.globalAlpha = Math.min(1,gain);
      c.fillRect(x-1,3,2,4);
      c.fillStyle = '#fff3cf'; c.globalAlpha = pulse;
      c.fillRect(x-(1-phase)*(12+gear*5)-4,4.3,4,1.4);
      if (s.particleStyle === 'trail' || kind === 'recover') return;
      var count = Math.min(18,Math.ceil(s.particles*(.18+.12*gear)*gain));
      for (var i=0;i<count;i++) {
        var t = (sec*1000/(s.trail*(.8+.4*((i*.37)%1)))+i/count)%1;
        var px=x+(8+6*gear)*gain*(.5+(i*.61)%1)*s.spread/100*t;
        var py=5+(-6+8*((i*.47)%1))*t+s.gravity*.04*t*t;
        c.fillStyle = t<.18 ? '#fff3cf' : color;
        c.globalAlpha = Math.min(1,gain)*(1-t*t);
        if (s.particleStyle==='embers') { c.beginPath(); c.arc(px,py,1.35-t,0,Math.PI*2); c.fill(); }
        else if (s.particleStyle==='pixels') c.fillRect(px,py,2,2);
        else c.fillRect(px,py,1+3.2*(1-t),1.15);
      }
    }
    previewFrame = requestAnimationFrame(frame);
  }

  /** 停止动画；真实状态驱动的静态余晖保留。 */
  function stop() {
    cancelAnimationFrame(previewFrame);
    clear();
    if (raf) { window.cancelAnimationFrame(raf); raf = 0; }
    paintStatic();
  }

  QM.effects = {
    onState: onState,
    audition: audition,
    stop: stop,
    repaint: paintStatic,
    active: function () { return !!raf; },
    pool: function () { return particles.length; },
    sustained: function () { return Object.keys(sustained).length; }
  };
})();
