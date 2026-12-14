/* QuotaMochi · 账号色派生（总稿 §3.3）
 * 宿主只保存一个 RGB（setAccountColor），这里按亮面 / 暗面各自派生一个可读色：
 *   亮面 L ∈ [0.45, 0.58]，暗面 L ∈ [0.72, 0.84]，C ≤ 0.17。
 * 纯函数，Node 可 require 做单元测试；与原生端共用同一组夹具（fixtures.js）。
 */
(function (root, factory) {
  'use strict';
  var api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  if (root) {
    var QM = (root.QM = root.QM || {});
    QM.color = api;
  }
})(typeof window !== 'undefined' ? window : null, function () {
  'use strict';

  var RANGE = {
    light: { lMin: 0.45, lMax: 0.58, cMax: 0.17 },
    dark: { lMin: 0.72, lMax: 0.84, cMax: 0.17 }
  };
  var AMBER = [60, 90];
  var VERMILION = [20, 40];
  var CHROMA_WARN = 0.1;

  function srgbToLinear(c) {
    return c <= 0.04045 ? c / 12.92 : Math.pow((c + 0.055) / 1.055, 2.4);
  }
  function linearToSrgb(c) {
    return c <= 0.0031308 ? 12.92 * c : 1.055 * Math.pow(c, 1 / 2.4) - 0.055;
  }

  function hexToRgb(hex) {
    if (typeof hex !== 'string' || !/^#[0-9a-fA-F]{6}$/.test(hex)) return null;
    return [
      parseInt(hex.substr(1, 2), 16) / 255,
      parseInt(hex.substr(3, 2), 16) / 255,
      parseInt(hex.substr(5, 2), 16) / 255
    ];
  }

  function rgbToHex(rgb) {
    function part(v) {
      var n = Math.round(Math.max(0, Math.min(1, v)) * 255);
      return (n < 16 ? '0' : '') + n.toString(16);
    }
    return '#' + part(rgb[0]) + part(rgb[1]) + part(rgb[2]);
  }

  /** sRGB → OKLCH。 */
  function toOklch(hex) {
    var rgb = hexToRgb(hex);
    if (!rgb) return null;
    var r = srgbToLinear(rgb[0]), g = srgbToLinear(rgb[1]), b = srgbToLinear(rgb[2]);
    var l = Math.cbrt(0.4122214708 * r + 0.5363325363 * g + 0.0514459929 * b);
    var m = Math.cbrt(0.2119034982 * r + 0.6806995451 * g + 0.1073969566 * b);
    var s = Math.cbrt(0.0883024619 * r + 0.2817188376 * g + 0.6299787005 * b);
    var L = 0.2104542553 * l + 0.793617785 * m - 0.0040720468 * s;
    var A = 1.9779984951 * l - 2.428592205 * m + 0.4505937099 * s;
    var B = 0.0259040371 * l + 0.7827717662 * m - 0.808675766 * s;
    var C = Math.sqrt(A * A + B * B);
    var H = Math.atan2(B, A) * 180 / Math.PI;
    if (H < 0) H += 360;
    return { l: L, c: C, h: H };
  }

  /** OKLCH → sRGB；超出色域时逐步降彩度，不改色相与亮度。 */
  function fromOklch(l, c, h) {
    var rad = h * Math.PI / 180;
    var chroma = c;
    for (var i = 0; i < 24; i++) {
      var A = chroma * Math.cos(rad), B = chroma * Math.sin(rad);
      var l_ = l + 0.3963377774 * A + 0.2158037573 * B;
      var m_ = l - 0.1055613458 * A - 0.0638541728 * B;
      var s_ = l - 0.0894841775 * A - 1.291485548 * B;
      var ll = l_ * l_ * l_, mm = m_ * m_ * m_, ss = s_ * s_ * s_;
      var r = 4.0767416621 * ll - 3.3077115913 * mm + 0.2309699292 * ss;
      var g = -1.2684380046 * ll + 2.6097574011 * mm - 0.3413193965 * ss;
      var b = -0.0041960863 * ll - 0.7034186147 * mm + 1.707614701 * ss;
      if (r >= -1e-4 && r <= 1 + 1e-4 && g >= -1e-4 && g <= 1 + 1e-4 && b >= -1e-4 && b <= 1 + 1e-4) {
        return rgbToHex([linearToSrgb(r), linearToSrgb(g), linearToSrgb(b)]);
      }
      chroma *= 0.9;
    }
    return rgbToHex([linearToSrgb(l), linearToSrgb(l), linearToSrgb(l)]);
  }

  /**
   * 把任意输入色收敛到某一外观的可用范围。
   * 目标 L 先夹到范围内；转成 8 位 sRGB 后再量一次，偏差超过 1e-4 就按差值回补，
   * 保证最终落地的十六进制色本身就在范围内（8 位取整会让 L 漂移约 5e-4）。
   */
  function derive(hex, mode) {
    var lch = toOklch(hex);
    if (!lch) return null;
    var range = RANGE[mode === 'dark' ? 'dark' : 'light'];
    var l = Math.max(range.lMin, Math.min(range.lMax, lch.l));
    var c = Math.min(range.cMax, lch.c);
    var out = fromOklch(l, c, lch.h);
    for (var i = 0; i < 8; i++) {
      var measured = toOklch(out);
      if (!measured) break;
      var drift = measured.l - l;
      if (Math.abs(drift) < 1e-4) break;
      if (measured.l < range.lMin && l >= range.lMax) break;
      if (measured.l > range.lMax && l <= range.lMin) break;
      l = Math.max(range.lMin, Math.min(range.lMax, l - drift));
      out = fromOklch(l, c, lch.h);
    }
    return out;
  }

  function derivePair(hex) {
    var lch = toOklch(hex);
    if (!lch) return null;
    return { light: derive(hex, 'light'), dark: derive(hex, 'dark'), hue: lch.h, chroma: lch.c };
  }

  function inRange(h, range) {
    return h >= range[0] && h <= range[1];
  }

  /** 与状态色接近：色相落在琥珀或朱红区间且 C > 0.10。 */
  function nearStatus(hex) {
    var lch = toOklch(hex);
    if (!lch) return false;
    if (lch.c <= CHROMA_WARN) return false;
    return inRange(lch.h, AMBER) || inRange(lch.h, VERMILION);
  }

  /** 条内文字可读性：填充色上用白字或墨字，取对比更高者。 */
  function onFill(fillHex) {
    var white = 4.5, ink = 4.5;
    var rgb = hexToRgb(fillHex);
    if (!rgb) return { hex: '#FFFFFF', ratio: 1 };
    function lum(v) { return srgbToLinear(v); }
    var L = 0.2126 * lum(rgb[0]) + 0.7152 * lum(rgb[1]) + 0.0722 * lum(rgb[2]);
    var onWhite = (1.05) / (L + 0.05);
    var onInk = (L + 0.05) / (0.0086 + 0.05);
    return onWhite >= onInk
      ? { hex: '#FFFFFF', ratio: onWhite }
      : { hex: '#17181B', ratio: onInk };
  }

  /** 账号色与条内文字的可读性判定（≥ 3:1 视为可读）。 */
  function readable(fillHex, textHex) {
    var rgb = hexToRgb(fillHex), txt = hexToRgb(textHex);
    if (!rgb || !txt) return { ratio: 1, ok: false };
    function lum(v) { return srgbToLinear(v); }
    var a = 0.2126 * lum(rgb[0]) + 0.7152 * lum(rgb[1]) + 0.0722 * lum(rgb[2]);
    var b = 0.2126 * lum(txt[0]) + 0.7152 * lum(txt[1]) + 0.0722 * lum(txt[2]);
    var hi = Math.max(a, b), lo = Math.min(a, b);
    var ratio = (hi + 0.05) / (lo + 0.05);
    return { ratio: ratio, ok: ratio >= 3 };
  }

  return {
    RANGE: RANGE,
    toOklch: toOklch, fromOklch: fromOklch,
    derive: derive, derivePair: derivePair,
    nearStatus: nearStatus, onFill: onFill, readable: readable,
    hexToRgb: hexToRgb, rgbToHex: rgbToHex
  };
});
