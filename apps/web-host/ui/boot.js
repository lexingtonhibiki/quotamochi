/* QuotaMochi · 启动
 * 宿主模式（WebView2 内）：只向 window.QuotaMochiHost 取真实状态，绝不加载 data.js。
 * 浏览器验证模式：动态载入 data.js 的 State 形夹具，走同一套协议与页面代码。
 */
(function () {
  'use strict';
  var QM = window.QM;
  if (!QM || !QM.api || !QM.pages) {
    document.getElementById('errbox').hidden = false;
    document.getElementById('errbox').textContent = 'QuotaMochi 界面模块未完整载入。';
    return;
  }

  function start() {
    if (!QM.api.connect()) return;
    QM.api.start(window.QuotaMochiHost ? window.QuotaMochiHost.startup : QM.fixtureTransport.startup);
    QM.pages.wire();
    QM.pages.show(QM.S.page);
    QM.api.fetchState();

    document.addEventListener('visibilitychange', function () {
      if (document.visibilityState === 'visible') QM.api.fetchState();
    });
    window.addEventListener('quotamochi:navigate', function (event) {
      var page = event && event.detail;
      if (QM.api.PAGES.indexOf(page) >= 0) QM.pages.show(page);
    });
  }

  if (window.QuotaMochiHost) {
    start();
    return;
  }

  var script = document.createElement('script');
  script.src = 'data.js';
  script.onload = start;
  script.onerror = function () {
    QM.showError('无法载入合成数据（data.js）。');
  };
  (document.head || document.documentElement).appendChild(script);
})();
