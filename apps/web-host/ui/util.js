/* QuotaMochi · 通用小工具（纯函数，Node 可直接 require 做单元测试） */
(function (root, factory) {
  'use strict';
  var api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  if (root) {
    var QM = (root.QM = root.QM || {});
    QM.util = api;
  }
})(typeof window !== 'undefined' ? window : null, function () {
  'use strict';

  var ESCAPES = { '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' };

  function esc(value) {
    if (value == null) return '';
    return String(value).replace(/[&<>"']/g, function (c) { return ESCAPES[c]; });
  }

  /** 极简标签拼接：属性为 false / null / undefined 时整个省略。 */
  function h(tag, attrs, html) {
    var out = '<' + tag;
    if (attrs) {
      for (var key in attrs) {
        var v = attrs[key];
        if (v === false || v == null) continue;
        if (v === true) { out += ' ' + key; continue; }
        out += ' ' + key + '="' + esc(v) + '"';
      }
    }
    return out + '>' + (html == null ? '' : html) + '</' + tag + '>';
  }

  function clamp(v, lo, hi) {
    if (v == null || !isFinite(v)) return lo;
    return Math.max(lo, Math.min(hi, v));
  }

  var seq = 0;
  function uid(prefix) {
    seq += 1;
    return (prefix || 'qm') + '-' + seq;
  }

  /** 稳定排序：null / undefined 排最后。 */
  function byKey(key, dir) {
    var sign = dir === 'desc' ? -1 : 1;
    return function (a, b) {
      var x = a[key], y = b[key];
      if (x == null && y == null) return 0;
      if (x == null) return 1;
      if (y == null) return -1;
      return x < y ? -1 * sign : x > y ? 1 * sign : 0;
    };
  }

  /** 把 {name} 占位符换成实参；缺参时保留原样，不编造。 */
  function fill(template, vars) {
    if (template == null) return '';
    if (!vars) return String(template);
    return String(template).replace(/\{(\w+)\}/g, function (whole, name) {
      return Object.prototype.hasOwnProperty.call(vars, name) && vars[name] != null
        ? String(vars[name]) : whole;
    });
  }

  function hexOk(value) {
    return typeof value === 'string' && /^#[0-9a-fA-F]{6}$/.test(value);
  }

  function toRgb(hex) {
    if (!hexOk(hex)) return null;
    return [
      parseInt(hex.substr(1, 2), 16),
      parseInt(hex.substr(3, 2), 16),
      parseInt(hex.substr(5, 2), 16)
    ];
  }

  function toHex(rgb) {
    function part(v) {
      var n = Math.max(0, Math.min(255, Math.round(v)));
      return (n < 16 ? '0' : '') + n.toString(16);
    }
    return '#' + part(rgb[0]) + part(rgb[1]) + part(rgb[2]);
  }

  /** WCAG 相对亮度与对比度（与宿主 quota_core::luminance 同公式、同 0.04045 分界）。 */
  function luminance(hex) {
    var rgb = toRgb(hex);
    if (!rgb) return 0;
    function channel(v) {
      var c = v / 255;
      return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
    }
    return 0.2126 * channel(rgb[0]) + 0.7152 * channel(rgb[1]) + 0.0722 * channel(rgb[2]);
  }

  function contrast(first, second) {
    var a = luminance(first), b = luminance(second);
    var hi = Math.max(a, b), lo = Math.min(a, b);
    return (hi + 0.05) / (lo + 0.05);
  }

  /** 宿主 Palette 的亮暗判定：亮度 ≥ 0.35 视为亮面。 */
  function isLight(hex) {
    return luminance(hex) >= 0.35;
  }

  return {
    esc: esc, h: h, clamp: clamp, uid: uid, byKey: byKey, fill: fill,
    hexOk: hexOk, toRgb: toRgb, toHex: toHex,
    luminance: luminance, contrast: contrast, isLight: isLight
  };
});
