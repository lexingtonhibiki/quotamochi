/* QuotaMochi · 账号页
 * 左：紧凑分组账号列表 + 底部「积分池与赠金」统一入口 + 接入本机 / 演示切换。
 * 右：账号编辑器、分组接入目录或已选积分池详情，由 account-editor.js 渲染。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var U = QM.util, F = QM.format;

  function C() { return QM.credits; }

  function statusText(entry) {
    if (!entry.enabled) return QM.t('acc.disabled');
    if (!entry.status) return QM.t('acc.never');
    if (entry.status === 'healthy') return QM.t('acc.connected');
    if (entry.status === 'stale_cache') return QM.tr('历史读数', 'Historical reading');
    return F.accountReason(entry.status, QM.S.lang) || QM.t('acc.testFailed');
  }

  function statusTone(entry) {
    if (!entry.enabled) return 'muted';
    if (!entry.status) return 'muted';
    if (entry.status === 'healthy') return 'ok';
    if (entry.status === 'stale_cache') return 'low';
    return 'critical';
  }

  function entryHtml(entry) {
    var account = entry.account;
    var selected = !QM.S.poolId && QM.S.accountId === account.id;
    var color = null;
    var row = (QM.view || []).filter(function (r) { return r.accountId === account.id; })[0];
    if (row) color = QM.preview.rowColor(row);

    /* 单一状态指示：副标题展示状态点与观测时间；右侧胶囊仅保留「演示」「已停用」等区分标记。 */
    var badge = '';
    if (!entry.editable || QM.S.synthetic) {
      badge = '<span class="chip chip-demo">' + U.esc(QM.t('acc.demoBadge')) + '</span>';
    } else if (!entry.enabled) {
      badge = '<span class="chip">' + U.esc(QM.t('acc.disabled')) + '</span>';
    }

    return '<button type="button" class="list-row' + (selected ? ' is-selected' : '') + '"' +
      ' data-account="' + U.esc(account.id) + '" aria-current="' + (selected ? 'true' : 'false') + '">' +
      '<span class="acct-dot" style="--acct:' + U.esc(color || 'var(--acct-stone)') + '"></span>' +
      '<span><b>' + U.esc(account.alias) + '</b>' +
      '<span class="sub"><span class="status-dot" data-tone="' + U.esc(statusTone(entry)) + '" aria-hidden="true"></span>' +
      U.esc(statusText(entry)) +
      (entry.observedAt ? ' · ' + U.esc(F.clock(Date.parse(entry.observedAt))) : '') + '</span></span>' +
      '<span class="tag-row">' + badge + '</span></button>';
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
      var display = C().providerDisplay(provider.id);
      return '<div class="list">' +
        '<div class="list-group-label"><span>' + U.esc(display.name) + '</span><span>' +
        U.esc(provider.code || display.code || provider.id) + '</span></div>' +
        entries.map(entryHtml).join('') + '</div>';
    }).join('');
    var extra = accounts.filter(function (a) { return !known[a.account.provider]; });
    if (extra.length) {
      blocks += '<div class="list">' + extra.map(entryHtml).join('') + '</div>';
    }
    return blocks || '<p class="note">' + U.esc(QM.t('ledger.empty')) + '</p>';
  }

  function sidebarPools() {
    var list = C().pools();
    var byId = Object.create(null);
    list.forEach(function (p) { byId[p.poolId] = p; });
    var out = [];

    out.push(byId['openai-credits'] || C().poolById('openai-credits'));

    var wbAi = byId['workbuddy-ai'];
    var wbCn = byId['workbuddy-cn'];
    var wbAiActive = wbAi && C().isActivePool(wbAi);
    var wbCnActive = wbCn && C().isActivePool(wbCn);
    if (wbAiActive && wbCnActive) {
      out.push(wbAi, wbCn);
    } else if (wbCnActive) {
      out.push(wbCn);
    } else if (wbAiActive) {
      out.push(wbAi);
    } else {
      out.push(C().poolById(C().defaultWorkbuddyPoolId()));
    }

    var trAi = byId['trae-ai-credits'];
    var trCn = byId['trae-cn-credits'];
    var trAiActive = trAi && C().isActivePool(trAi);
    var trCnActive = trCn && C().isActivePool(trCn);
    if (trAiActive && trCnActive) {
      out.push(trAi, trCn);
    } else if (trAiActive) {
      out.push(trAi);
    } else if (trCnActive) {
      out.push(trCn);
    } else {
      out.push(C().poolById(C().defaultTraePoolId()));
    }
    return out.filter(Boolean);
  }

  function poolRowStatus(pool) {
    var en = QM.S.lang === 'en';
    if (pool.pending) return { tone: 'low', text: QM.t('cp.fresh.pending') };
    if (pool.syncStatus === 'auth_required') return { tone: 'critical', text: QM.t('cp.fresh.authRequired') };
    if (!C().hasRecord(pool)) {
      return {
        tone: 'muted',
        text: pool.supportsWebSync
          ? (pool.enabled ? QM.t('cp.fresh.autoEvery') : QM.t('cp.fresh.notConnected'))
          : QM.t('cp.fresh.unrecorded')
      };
    }
    var amt = (en ? pool.remainingTextEn : pool.remainingTextZh) ||
      (pool.remainingMinor != null ? C().formatMinor(pool.remainingMinor, pool.scale, pool.unit, en) : QM.t('cp.remainingUnknown'));
    var tone = (pool.exhausted || pool.urgency === 'urgent' || pool.urgency === 'expired') ? 'critical'
      : (pool.urgency === 'soon' || pool.stale) ? 'low' : 'ok';
    return { tone: tone, text: amt };
  }

  function creditPoolsListHtml() {
    var list = sidebarPools();
    if (!list.length) return '';
    return '<section class="card" aria-label="' + U.esc(QM.t('acc.creditPoolsSection')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(QM.t('acc.creditPoolsSection')) + '</h2></div>' +
      '<div class="list">' +
      list.map(function (pool) {
        var selected = QM.S.poolId === pool.poolId && !QM.S.accountId;
        var st = poolRowStatus(pool);
        var accent = C().poolAccent(pool.provider || pool.poolId);
        var badge = QM.S.synthetic
          ? '<span class="chip chip-demo">' + U.esc(QM.t('acc.demoBadge')) + '</span>'
          : '<span class="chip">' + U.esc(QM.t('acc.creditPoolBadge')) + '</span>';
        return '<button type="button" class="list-row' + (selected ? ' is-selected' : '') + '"' +
          ' data-pool="' + U.esc(pool.poolId) + '" aria-current="' + (selected ? 'true' : 'false') + '">' +
          '<span class="acct-dot" style="--acct:' + U.esc(accent) + '"></span>' +
          '<span><b>' + U.esc(C().poolTitle(pool)) + '</b>' +
          '<span class="sub"><span class="status-dot" data-tone="' + U.esc(st.tone) + '" aria-hidden="true"></span>' +
          U.esc(st.text) + '</span></span>' +
          '<span class="tag-row">' + badge + '</span></button>';
      }).join('') +
      '</div></section>';
  }

  function render(el) {
    var S = QM.S;
    var side = el.querySelector('.accounts-side');
    var previous = el.querySelector('#account-panel');
    var owner = S.accountId ? 'acct:' + S.accountId : S.poolId ? 'pool:' + S.poolId : '';
    var leftTop = side ? side.scrollTop : 0;
    var rightTop = previous && previous.dataset.owner === owner ? previous.scrollTop : 0;

    el.innerHTML = '<div class="page-head"><h1 class="page-title">' + U.esc(QM.t('acc.title')) + '</h1></div>' +
      '<div class="accounts">' +
      '<div class="accounts-side">' +
      '<div class="card"><div class="editor-actions">' +
      '<button type="button" class="btn btn-primary btn-block" data-accounts="connect">' +
      U.esc(QM.t('acc.connect')) + '</button>' +
      '<button type="button" class="btn btn-block" data-accounts="discover"' +
      (S.operation && S.operation.pending ? ' disabled' : '') + '>' +
      U.esc(QM.t('acc.discover')) + '</button>' +
      '<button type="button" class="btn btn-ghost btn-block" data-accounts="demo">' +
      U.esc(S.synthetic ? QM.t('acc.demoOff') : QM.t('acc.demoOn')) + '</button>' +
      '</div></div>' +
      '<section class="card" aria-label="' + U.esc(QM.t('acc.list')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(QM.t('acc.list')) + '</h2></div>' +
      listHtml() + '</section>' +
      creditPoolsListHtml() +
      '</div>' +
      '<section class="card" id="account-panel" aria-live="polite"></section>' +
      '</div>';

    var panel = el.querySelector('#account-panel');
    QM.accountEditor.render(panel);
    panel.dataset.owner = owner;
    el.querySelector('.accounts-side').scrollTop = leftTop;
    panel.scrollTop = rightTop;
  }

  function wire(el) {
    el.addEventListener('click', function (event) {
      var action = event.target.closest('[data-accounts]');
      if (action) {
        var what = action.getAttribute('data-accounts');
        if (what === 'connect') {
          QM.S.accountId = null;
          QM.S.poolId = null;
          QM.accountEditor.reset();
          QM.accountEditor.state.step = 1;
          QM.render();
        } else if (what === 'discover') {
          QM.api.send({ type: 'connectLocal' }).then(function (result) {
            var count = result && result.connected ? result.connected : 0;
            var checking = !!(result && result.checkingAntigravity);
            /* count > 0 时绝不能被 checkingAntigravity 掩盖 */
            var text = count && checking
              ? QM.t('acc.discoveredWithAgy', { n: count })
              : count
              ? QM.t('acc.discovered') + ' · ' + count
              : checking
              ? QM.tr('正在验证本机 Antigravity 额度…', 'Checking local Antigravity usage…')
              : QM.t('acc.discoveredNone');
            QM.toast({ text: text, ms: 5000 });
          }, function (error) {
            QM.toast({ text: error.message, kind: 'error' });
          });
        } else if (what === 'demo') {
          QM.S.accountId = null;
          QM.S.poolId = null;
          QM.accountEditor.reset();
          QM.api.command({ type: 'setDemo', enabled: !QM.S.synthetic });
        }
        return;
      }

      var poolBtn = event.target.closest('[data-pool]');
      if (poolBtn) {
        QM.S.accountId = null;
        QM.S.poolId = poolBtn.getAttribute('data-pool');
        QM.accountEditor.reset();
        QM.render();
        return;
      }

      var row = event.target.closest('[data-account]');
      if (row) {
        QM.S.poolId = null;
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
