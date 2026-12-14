/* QuotaMochi · 文案装载：QM.t(key, vars) / QM.tr(zh, en)
 * 词表在 i18n-zh.js 与 i18n-en.js（平铺文件；build.rs 只内嵌 ui/ 下的普通文件）。
 * 缺词时退回 key 本身，不编造译文。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  QM.i18n = QM.i18n || {};

  /** 当前语言：宿主状态里存的是 QM.S.lang；QM.lang 只作为没有状态时的退路。 */
  function current() {
    var lang = (QM.S && QM.S.lang) || QM.lang;
    return lang === 'en' ? 'en' : 'zh';
  }

  function table() {
    return QM.i18n[current()] || QM.i18n.zh || {};
  }

  function t(key, vars) {
    var entry = table()[key];
    if (entry == null) {
      var other = (QM.i18n.zh || {})[key];
      if (other == null) return key;
      entry = other;
    }
    return QM.util.fill(entry, vars);
  }

  /** 行内双语：调用点自带中英两段，避免为一次性文案新增词条。 */
  function tr(zh, en) {
    return current() === 'en' ? en : zh;
  }

  /** 词条是否存在（用于「未实现」提示，不猜）。 */
  function has(key) {
    return table()[key] != null || (QM.i18n.zh || {})[key] != null;
  }

  QM.t = t;
  QM.tr = tr;
  QM.i18nHas = has;
})();
