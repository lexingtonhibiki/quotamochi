/* QuotaMochi · 账号页
 * 左：账号列表（按平台分组）+ 接入本机 / 演示切换。
 * 右：账号编辑器（连接向导或已选账号详情），由 account-editor.js 渲染。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var U = QM.util, F = QM.format;

  function statusText(entry) {
    if (!entry.enabled) return QM.t('acc.disabled');
    if (!entry.status) return QM.t('acc.never');
    if (entry.status === 'healthy') return QM.t('acc.connected');
    return F.accountReason(entry.status, QM.S.lang) || QM.t('acc.testFailed');
  }

  function statusTone(entry) {
    if (!entry.enabled) return 'muted';
    if (!entry.status || entry.status === 'healthy') return 'ok';
    return 'critical';
  }

  function listHtml() {
    var S = QM.S;
    var providers = S.providers || [];
    var accounts = S.accounts || [];
    var known = {};
    var blocks = providers.map(function (provider) {
      known[provider.id] = true;
      var entries = accounts.filter(function (a) { return a.account.provider === provider.id; });
      if (!entries.length) return '';
      return '<div class="list"><div class="list-row" style="cursor:default">' +
        '<span class="acct-dot" aria-hidden="true"></span>' +
        '<span><b>' + U.esc(provider.name) + '</b><span class="sub">' + U.esc(provider.code || provider.id) + '</span></span>' +
        '<span></span></div>' +
        entries.map(entryHtml).join('') + '</div>';
    }).join('');
    var extra = accounts.filter(function (a) { return !known[a.account.provider]; });
    if (extra.length) {
      blocks += '<div class="list">' + extra.map(entryHtml).join('') + '</div>';
    }
    return blocks || '<p class="note">' + U.esc(QM.t('ledger.empty')) + '</p>';
  }

  function entryHtml(entry) {
    var account = entry.account;
    var selected = QM.S.accountId === account.id;
    var color = null;
    var row = (QM.view || []).filter(function (r) { return r.accountId === account.id; })[0];
    if (row) color = QM.preview.rowColor(row);
    return '<button type="button" class="list-row' + (selected ? ' is-selected' : '') + '"' +
      ' data-account="' + U.esc(account.id) + '" aria-current="' + (selected ? 'true' : 'false') + '">' +
      '<span class="acct-dot" style="--acct:' + U.esc(color || 'var(--acct-stone)') + '"></span>' +
      '<span><b>' + U.esc(account.alias) + '</b>' +
      '<span class="sub">' + U.esc(statusText(entry)) +
      (entry.observedAt ? ' · ' + U.esc(F.clock(Date.parse(entry.observedAt))) : '') + '</span></span>' +
      '<span class="tag-row">' +
      (entry.editable ? '' : '<span class="chip">' + U.esc(QM.t('common.unknown')) + '</span>') +
      '<span class="chip chip-' + (statusTone(entry) === 'ok' ? 'ok' : statusTone(entry) === 'critical' ? 'crit' : 'demo') + '">' +
      U.esc(statusText(entry)) + '</span></span></button>';
  }

  function render(el) {
    var S = QM.S;
    el.innerHTML = '<div class="page-head"><h1 class="page-title">' + U.esc(QM.t('acc.title')) + '</h1></div>' +
      '<div class="accounts">' +
      '<div class="accounts-side">' +
      '<div class="card"><div class="editor-actions">' +
      '<button type="button" class="btn btn-primary btn-block" data-accounts="connect">' +
      U.esc(QM.t('acc.connect')) + '</button>' +
      '<button type="button" class="btn btn-block" data-accounts="discover">' +
      U.esc(QM.t('acc.discover')) + '</button>' +
      '<button type="button" class="btn btn-ghost btn-block" data-accounts="demo">' +
      U.esc(S.synthetic ? QM.t('acc.demoOff') : QM.t('acc.demoOn')) + '</button>' +
      '</div></div>' +
      '<section class="card" aria-label="' + U.esc(QM.t('acc.list')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(QM.t('acc.list')) + '</h2></div>' +
      listHtml() + '</section>' +
      '</div>' +
      '<section class="card" id="account-panel" aria-live="polite"></section>' +
      '</div>';
    var panel = el.querySelector('#account-panel');
    if (panel) QM.accountEditor.render(panel);
  }

  function wire(el) {
    el.addEventListener('click', function (event) {
      var action = event.target.closest('[data-accounts]');
      if (action) {
        var what = action.getAttribute('data-accounts');
        if (what === 'connect') {
          QM.S.accountId = null;
          QM.accountEditor.reset();
          QM.accountEditor.state.step = 1;
          QM.render();
        } else if (what === 'discover') {
          QM.api.send({ type: 'connectLocal' }).then(function (result) {
            var count = result && result.connected ? result.connected : 0;
            QM.toast({
              text: count
                ? QM.t('acc.discovered') + ' · ' + count
                : QM.t('acc.discoveredNone'),
              ms: 5000
            });
          }, function (error) {
            QM.toast({ text: error.message, kind: 'error' });
          });
        } else if (what === 'demo') {
          QM.accountEditor.reset();
          QM.api.command({ type: 'setDemo', enabled: !QM.S.synthetic });
        }
        return;
      }
      var row = event.target.closest('[data-account]');
      if (row) {
        QM.S.accountId = row.getAttribute('data-account');
        QM.accountEditor.reset();
        QM.render();
      }
    });

    /* 编辑器监听挂在稳定的页面节点上：面板本身每次重绘都会被替换。 */
    QM.accountEditor.wire(el);
  }

  QM.pageAccounts = { render: render, wire: wire };
  QM.pages.register('accounts', QM.pageAccounts);
})();
