/* QuotaMochi · 多语言文案装载：QM.t(key, vars) / QM.normalizeLang(raw) / QM.LANGUAGES
 * 词表来自 10 个平铺 locale 文件（zh-CN, zh-TW, en, ja, ko, ru, de, fr, es, pt-BR）。
 * 回退链路严格为 target -> 'en'（绝不回退到中文），缺词时退回 key 本身，不编造译文。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  QM.i18n = QM.i18n || {};
  QM.I18N = QM.I18N || QM.i18n;

  var LANGUAGES = [
    { code: 'zh-CN', label: '简体中文' },
    { code: 'zh-TW', label: '繁體中文' },
    { code: 'en', label: 'English' },
    { code: 'ja', label: '日本語' },
    { code: 'ko', label: '한국어' },
    { code: 'ru', label: 'Русский' },
    { code: 'de', label: 'Deutsch' },
    { code: 'fr', label: 'Français' },
    { code: 'es', label: 'Español' },
    { code: 'pt-BR', label: 'Português (Brasil)' }
  ];

  var ALIAS = {
    'zh': 'zh-CN',
    'zh-cn': 'zh-CN',
    'zh-hans': 'zh-CN',
    'zh-sg': 'zh-CN',
    'zh-tw': 'zh-TW',
    'zh-hk': 'zh-TW',
    'zh-mo': 'zh-TW',
    'zh-hant': 'zh-TW',
    'en': 'en',
    'en-us': 'en',
    'en-gb': 'en',
    'ja': 'ja',
    'ja-jp': 'ja',
    'ko': 'ko',
    'ko-kr': 'ko',
    'ru': 'ru',
    'ru-ru': 'ru',
    'de': 'de',
    'de-de': 'de',
    'de-at': 'de',
    'de-ch': 'de',
    'fr': 'fr',
    'fr-fr': 'fr',
    'fr-ca': 'fr',
    'es': 'es',
    'es-es': 'es',
    'es-419': 'es',
    'es-mx': 'es',
    'pt': 'pt-BR',
    'pt-br': 'pt-BR',
    'pt-pt': 'pt-BR'
  };

  function normalizeLang(raw) {
    if (raw == null) return 'zh-CN';
    var cleaned = String(raw).trim().replace(/_/g, '-').toLowerCase();
    if (!cleaned) return 'zh-CN';
    if (ALIAS[cleaned]) return ALIAS[cleaned];
    var primary = cleaned.split('-')[0];
    if (ALIAS[primary]) return ALIAS[primary];
    return 'en';
  }

  function isZh(code) {
    var norm = normalizeLang(code == null ? current() : code);
    return norm === 'zh-CN' || norm === 'zh-TW';
  }

  function isZhCn(code) {
    return normalizeLang(code == null ? current() : code) === 'zh-CN';
  }

  function dictFor(code) {
    var norm = normalizeLang(code);
    return QM.i18n[norm] || (QM.I18N && QM.I18N[norm]) ||
      (norm === 'zh-CN' ? (QM.i18n.zh || (QM.I18N && QM.I18N.zh)) : null) || null;
  }

  function current() {
    var raw = (QM.S && QM.S.lang) || QM.lang;
    return normalizeLang(raw);
  }

  function applyLangAttr(code) {
    var norm = normalizeLang(code == null ? current() : code);
    if (typeof document !== 'undefined' && document.documentElement) {
      document.documentElement.lang = norm;
      document.documentElement.setAttribute('lang', norm);
      document.documentElement.setAttribute('data-lang', norm);
    }
    return norm;
  }

  function table() {
    return dictFor(current()) || dictFor('en') || {};
  }

  function t(key, vars) {
    var code = current();
    var primary = dictFor(code);
    var entry = primary ? primary[key] : null;
    if (entry == null && code !== 'en') {
      var enTable = dictFor('en');
      entry = enTable ? enTable[key] : null;
    }
    if (entry == null) return key;
    return QM.util ? QM.util.fill(entry, vars) : String(entry);
  }

  /** 行内双语退路：仅中文（简体/繁体）取 zh，其余 8 种语言一律取 en，绝不泄漏简体中文。 */
  function tr(zh, en) {
    return isZh(current()) ? zh : en;
  }

  function has(key) {
    var code = current();
    var primary = dictFor(code);
    if (primary && primary[key] != null) return true;
    var enTable = dictFor('en');
    return !!(enTable && enTable[key] != null);
  }

  QM.LANGUAGES = LANGUAGES;
  QM.normalizeLang = normalizeLang;
  QM.currentLang = current;
  QM.isZh = isZh;
  QM.isZhCn = isZhCn;
  QM.applyLangAttr = applyLangAttr;
  QM.t = t;
  QM.tr = tr;
  QM.i18nHas = has;
})();
