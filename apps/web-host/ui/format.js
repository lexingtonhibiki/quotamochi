/* QuotaMochi · 格式与状态判定（总稿 §3.5、§4）
 * 纯函数：时间、百分比、币种、状态矩阵。与原生端 format.rs 用同一组夹具。
 * 浏览器里挂到 window.QM.format；node 里可直接 require 做单元测试。
 */
(function (root, factory) {
  'use strict';
  var api = factory();
  if (typeof module === 'object' && module.exports) module.exports = api;
  if (root) {
    var QM = (root.QM = root.QM || {});
    QM.format = api;
  }
})(typeof window !== 'undefined' ? window : null, function () {
  'use strict';

  var MIN = 60000;
  var HOUR = 3600000;
  var DAY = 86400000;
  var MINUS = '\u2212';

  function isZhLang(lang) {
    if (!lang) return true;
    var s = String(lang).trim().replace(/_/g, '-').toLowerCase();
    return s === 'zh' || s === 'zh-cn' || s === 'zh-tw' || s === 'zh-hk' ||
      s === 'zh-hans' || s === 'zh-hant';
  }

  function lookupT(key, lang, fallbackZh, fallbackEn) {
    if (typeof window !== 'undefined' && window.QM && (window.QM.i18n || window.QM.I18N)) {
      var QM = window.QM;
      var code = QM.normalizeLang
        ? QM.normalizeLang(lang != null ? lang : (QM.S && QM.S.lang))
        : (lang || 'zh-CN');
      var tbl = (QM.i18n && QM.i18n[code]) || (QM.I18N && QM.I18N[code]) ||
        (code === 'zh-CN' && QM.i18n ? QM.i18n.zh : null);
      if (tbl && tbl[key] != null) return tbl[key];
      var enTbl = (QM.i18n && QM.i18n.en) || (QM.I18N && QM.I18N.en);
      if (enTbl && enTbl[key] != null) return enTbl[key];
    }
    return isZhLang(lang) ? fallbackZh : fallbackEn;
  }

  /* ---------- 时间 ---------- */

  /** 固定格式：<1h → 43m，<24h → 1h23m，≥24h → 6d15h。不显示秒。 */
  function span(ms) {
    if (ms == null || !isFinite(ms)) return null;
    if (ms <= 0) return '0m';
    var min = Math.ceil(ms / MIN);
    if (ms < HOUR) return min + 'm';
    if (ms < DAY) {
      var h = Math.floor(min / 60);
      var m = min % 60;
      return h + 'h' + (m < 10 ? '0' : '') + m + 'm';
    }
    var d = Math.floor(min / 1440);
    var hh = Math.floor((min % 1440) / 60);
    return d + 'd' + hh + 'h';
  }

  /** 恢复时间：↻ 前缀；已到点使用 time.duePrefix（10 语种本地化）。 */
  function resetText(iso, now, lang) {
    if (!iso) return null;
    var at = Date.parse(iso);
    if (!isFinite(at)) return null;
    var left = at - now;
    if (left <= 0) return lookupT('time.duePrefix', lang, '到期', 'Due');
    return span(left);
  }

  /** 绝对时间：悬停或聚焦时显示（10 语种星期名来自 time.weekdaysShort）。 */
  function absolute(iso, lang) {
    if (!iso) return '';
    var at = Date.parse(iso);
    if (!isFinite(at)) return '';
    var d = new Date(at);
    var rawDays = lookupT(
      'time.weekdaysShort',
      lang,
      '周日,周一,周二,周三,周四,周五,周六',
      'Sun,Mon,Tue,Wed,Thu,Fri,Sat'
    );
    var days = String(rawDays).split(',');
    var dayName = days[d.getDay()] || String(d.getDay());
    var resetWord = lookupT('ledger.reset', lang, '恢复', 'Reset');
    return dayName + ' ' + clock(at) + ' ' + resetWord;
  }

  function clock(ms) {
    if (!isFinite(ms)) return '—';
    var d = new Date(ms);
    var h = d.getHours();
    var m = d.getMinutes();
    return (h < 10 ? '0' : '') + h + ':' + (m < 10 ? '0' : '') + m;
  }

  /** 距今多久（缓存 · 3m / 数据过期 · 18m）。 */
  function ago(ms, now) {
    if (ms == null || !isFinite(ms)) return '—';
    var left = now - ms;
    if (left < 0) left = 0;
    return span(left) || '0m';
  }

  /* ---------- 数值 ---------- */

  /** 百分比主值：与原生 ring::percent_text 同规则（0<pct<1 显示 <1）。 */
  function percentText(pct) {
    if (pct == null || !isFinite(pct)) return '—';
    if (pct > 0 && pct < 1) return '<1';
    return String(Math.round(Math.max(0, Math.min(100, pct))));
  }

  /** 下降量浮字：−2%（U+2212）。 */
  function deltaText(delta) {
    var v = Math.round(Math.abs(delta) * 10) / 10;
    var text = (v % 1 === 0 ? String(v) : v.toFixed(1)) + '%';
    return MINUS + text;
  }

  /** 余额：按 API 原样保留精度与币种符号；没有符号时用代码。 */
  function money(scalar) {
    if (!scalar) return '';
    if (scalar.text) return scalar.text;
    var value = scalar.value == null ? '' : String(scalar.value);
    var unit = scalar.unit || '';
    if (!unit) return value;
    if (unit === 'USD') return '$' + value;
    if (unit === 'CNY') return '¥' + value;
    return unit + ' ' + value;
  }

  /** 速率：3.2%/m */
  function rateText(rate) {
    if (rate == null || !isFinite(rate)) return '—';
    if (rate < 0.005) return '0%/m';
    return (rate < 10 ? rate.toFixed(1) : String(Math.round(rate))) + '%/m';
  }

  /* ---------- 状态矩阵（总稿 §4） ---------- */

  /*
   * 状态 id：
   *   ok / low / critical / exhausted      正常 / 低 / 危急 / 0% 耗尽
   *   cached / stale                       缓存（有效期内）/ 缓存过期
   *   pending / missing                    待刷新（首次）/ 未返回（本次缺失）
   *   none                                 无此窗口
   *   auth                                 账号错误或需授权
   * 每个状态都有字形或纹理冗余，不只靠颜色。
   *
   * 设计稿另有「受上级窗口限制」一态：宿主没有任何字段能确认「被哪个上级窗口限制」，
   * 仅凭「同级窗口为 0% 且本窗口接近 100%」推断会把相关性说成因果，故不实现（见交付说明）。
   */
  function windowState(input) {
    var w = input.window;
    var item = input.item;
    var now = input.now;
    var interval = input.intervalMs;
    if (!w) return 'none';
    var account = item.status;
    if (account === 'auth_expired' || account === 'adapter_error' || account === 'rate_limited') {
      return 'auth';
    }
    if (account === 'stale_cache') {
      var observed = item.observedAt ? Date.parse(item.observedAt) : null;
      var age = observed == null || !isFinite(observed) ? Infinity : now - observed;
      return age <= interval * 1.25 ? 'cached' : 'stale';
    }
    if (w.pct == null || !isFinite(w.pct)) {
      return item.observedAt ? 'missing' : 'pending';
    }
    if (w.pct <= 0) return 'exhausted';
    if (w.pct <= input.lowAt) return 'critical';
    if (w.pct <= input.watchAt) return 'low';
    return 'ok';
  }

  /* 元信息行文案；为空时也保留占位（行高不塌）。 */
  function metaOf(input) {
    var state = input.state;
    var lang = input.lang;
    var reset = input.resetText;
    var at = input.resetAt;
    switch (state) {
      case 'none':
        return {
          text: lookupT('ledger.windowNone', lang, '无 {w}', 'No {w}').replace('{w}', input.key || ''),
          tone: 'muted'
        };
      case 'pending':
        return { text: lookupT('state.pending', lang, '等待首次采样', 'Waiting for the first sample'), tone: 'muted' };
      case 'missing':
        return { text: lookupT('state.missing', lang, '本次未返回', 'Not returned this time'), tone: 'muted' };
      case 'cached':
        return { text: lookupT('state.cached', lang, '缓存', 'Cached') + ' · ' + input.agoText, tone: 'muted' };
      case 'stale':
        return { text: lookupT('state.stale', lang, '数据过期', 'Stale') + ' · ' + input.agoText, tone: 'muted' };
      case 'auth':
        return {
          text: input.reason || lookupT('state.auth', lang, '需要重新授权', 'Re-authorization needed'),
          tone: 'critical'
        };
      case 'exhausted':
        return {
          text: lookupT('state.exhausted', lang, '已用尽', 'Used up') + (reset ? ' · ↻' + reset : ''),
          tone: 'critical'
        };
      default:
        break;
    }
    if (!at && !reset) {
      return { text: lookupT('state.unknownReset', lang, '恢复时间未知', 'Reset time unknown'), tone: 'muted' };
    }
    if (input.forecastMin != null && input.resetMin != null && input.forecastMin < input.resetMin) {
      return {
        text: '≈' + span(input.forecastMin * MIN) + ' · ' +
          lookupT('ledger.forecastEarly', lang, '早于恢复', 'Before reset'),
        tone: 'low'
      };
    }
    return { text: '', tone: '' };
  }

  /** 账号错误原因（宿主只给 status，不给 problem 文本时不编造细节）。 */
  function accountReason(status, lang) {
    if (status === 'auth_expired') {
      return lookupT('acc.needAuth', lang, '登录失效', 'Sign-in expired');
    }
    if (status === 'adapter_error') {
      return lookupT('acc.testFailed', lang, '采集失败', 'Collection failed');
    }
    if (status === 'rate_limited') {
      var code = typeof window !== 'undefined' && window.QM && window.QM.normalizeLang
        ? window.QM.normalizeLang(lang) : (isZhLang(lang) ? 'zh-CN' : 'en');
      if (code === 'zh-CN') return '请求限流';
      if (code === 'zh-TW') return '請求限流';
      return 'Rate limited';
    }
    return '';
  }

  /**
   * 状态字形（冗余信号）。
   * 耗尽不写字形：值本身就是 0%，再加一个「0」会把一个读数读成两个（0 0%）。
   * 耗尽的冗余信号是斜纹底、危急色与「已用尽」元信息，与原生一致。
   */
  function glyphOf(state) {
    switch (state) {
      case 'low': return '▲';
      case 'critical': return '▲';
      case 'auth': return '!';
      default: return '';
    }
  }

  function isDegraded(state) {
    return state === 'cached' || state === 'stale' || state === 'missing' ||
      state === 'pending' || state === 'none' || state === 'auth';
  }

  return {
    MIN: MIN, HOUR: HOUR, DAY: DAY, MINUS: MINUS,
    span: span, resetText: resetText, absolute: absolute, clock: clock, ago: ago,
    percentText: percentText, deltaText: deltaText, money: money, rateText: rateText,
    windowState: windowState, metaOf: metaOf, accountReason: accountReason,
    glyphOf: glyphOf, isDegraded: isDegraded
  };
});
