/* QuotaMochi · 账号页（图 1 高密度可扫侧边栏 + 鲜明账号色 + 搜索/5 种排序/快捷筛选 + FLIP 拖拽换序 + 一键悬浮窗切换）
 * 左：单行紧凑操作条 + 置顶搜索/排序/筛选工具栏 + 带滚动渐变的高密度账号列表 + 可折叠积分池列表。
 * 右：账号编辑器、分组接入目录或已选积分池详情，由 account-editor.js 渲染。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var U = QM.util, F = QM.format;

  var scrollObserver = null;
  var drag = null;
  var dragEndedAt = 0;
  var dragWired = false;
  var pageRoot = null;

  function C() { return QM.credits; }
  function t(key, vars) { return QM.t(key, vars); }

  function eyeSvg(state) {
    if (state === 'false') {
      return '<svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true" focusable="false">' +
        '<path d="M2 2l12 12M4.3 4.8C2.6 5.9 1.5 8 1.5 8s2.5 4 6.5 4c1.4 0 2.6-.4 3.6-1M7 4.1c.3-.1.7-.1 1-.1 4 0 6.5 4 6.5 4s-.7 1.2-2 2.2" fill="none" stroke="currentColor" stroke-width="1.35" stroke-linecap="round"/></svg>';
    }
    if (state === 'mixed') {
      return '<svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true" focusable="false">' +
        '<path d="M1.5 8s2.5-4 6.5-4 6.5 4 6.5 4-2.5 4-6.5 4-6.5-4-6.5-4Z" fill="none" stroke="currentColor" stroke-width="1.35"/>' +
        '<path d="M5.6 8h4.8" fill="none" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/></svg>';
    }
    return '<svg width="14" height="14" viewBox="0 0 16 16" aria-hidden="true" focusable="false">' +
      '<path d="M1.5 8s2.5-4 6.5-4 6.5 4 6.5 4-2.5 4-6.5 4-6.5-4-6.5-4Z" fill="none" stroke="currentColor" stroke-width="1.35"/>' +
      '<circle cx="8" cy="8" r="2" fill="currentColor"/></svg>';
  }

  function statusText(entry) {
    if (!entry.enabled) return t('acc.disabled');
    if (!entry.status) return t('acc.never');
    if (entry.status === 'healthy') return t('acc.connected');
    if (entry.status === 'stale_cache') return t('state.cached');
    return F.accountReason(entry.status, QM.S.lang) || t('acc.testFailed');
  }

  function statusTone(entry) {
    if (!entry.enabled) return 'muted';
    if (!entry.status) return 'muted';
    if (entry.status === 'healthy') return 'ok';
    if (entry.status === 'stale_cache') return 'low';
    return 'critical';
  }

  function buildAccountMeta() {
    var S = QM.S;
    var items = S.items || [];
    var views = QM.view || [];
    var displayRank = Object.create(null);
    var itemsByAcct = Object.create(null);
    var viewsByAcct = Object.create(null);

    for (var i = 0; i < items.length; i++) {
      var it = items[i];
      if (!it || !it.accountId) continue;
      if (displayRank[it.accountId] == null) displayRank[it.accountId] = i;
      if (!itemsByAcct[it.accountId]) itemsByAcct[it.accountId] = [];
      itemsByAcct[it.accountId].push(it);
    }
    for (var j = 0; j < views.length; j++) {
      var row = views[j];
      if (!row || !row.accountId) continue;
      if (!viewsByAcct[row.accountId]) viewsByAcct[row.accountId] = [];
      viewsByAcct[row.accountId].push(row);
    }

    return (S.accounts || []).map(function (entry, idx) {
      var acct = entry.account;
      var acctItems = itemsByAcct[acct.id] || [];
      var acctRows = viewsByAcct[acct.id] || [];
      var prov = C().providerDisplay(acct.provider);
      var color = QM.accountColor ? QM.accountColor(entry, acctRows) : 'var(--accent)';

      var totalItems = acctItems.length;
      var widgetOn = acctItems.filter(function (it) { return !!it.widget; }).length;
      var widgetState = totalItems === 0 ? 'none'
        : widgetOn === totalItems ? 'true'
        : widgetOn > 0 ? 'mixed' : 'false';

      var tightest = null;
      var balanceRow = null;
      var hasDegradedWindow = false;
      for (var r = 0; r < acctRows.length; r++) {
        var rw = acctRows[r];
        if (rw.scalar && !rw.windows.length && !balanceRow) balanceRow = rw;
        var wins = rw.windows || [];
        for (var w = 0; w < wins.length; w++) {
          var win = wins[w];
          if (win.state === 'exhausted' || win.state === 'critical' || win.state === 'auth' || win.state === 'stale') {
            hasDegradedWindow = true;
          }
          if (win.pct != null && isFinite(win.pct)) {
            if (!tightest || win.pct < tightest.pct) tightest = win;
          }
        }
      }

      var pctText = '—';
      var pctState = entry.enabled ? 'muted' : 'stale';
      var remainingSort = 2000;
      if (tightest) {
        pctText = F.percentText(tightest.pct) + '%';
        pctState = tightest.state || 'ok';
        remainingSort = tightest.pct;
      } else if (balanceRow && balanceRow.scalar) {
        pctText = balanceRow.scalar.text || F.money(balanceRow.scalar) || '—';
        pctState = 'balance';
        remainingSort = 1000;
      }

      var hasIssue = !entry.enabled ||
        (!!entry.status && entry.status !== 'healthy') ||
        hasDegradedWindow;

      var statusRank = !entry.enabled ? 3
        : (entry.status && entry.status !== 'healthy') || (tightest && (tightest.state === 'exhausted' || tightest.state === 'critical')) ? 0
        : entry.status === 'healthy' ? 1 : 2;

      var searchParts = [
        acct.alias, acct.name, acct.id, acct.provider, prov.name, prov.code
      ];
      acctRows.forEach(function (rw) {
        if (rw.short) searchParts.push(rw.short);
        if (rw.label) searchParts.push(rw.label);
      });
      var searchBlob = searchParts.filter(Boolean).join(' ').toLowerCase();

      return {
        entry: entry,
        account: acct,
        prov: prov,
        color: color,
        items: acctItems,
        rows: acctRows,
        displayRank: displayRank[acct.id] != null ? displayRank[acct.id] : 999999 + idx,
        widgetState: widgetState,
        hasItems: totalItems > 0,
        hasIssue: hasIssue,
        pctText: pctText,
        pctState: pctState,
        remainingSort: remainingSort,
        statusRank: statusRank,
        searchBlob: searchBlob
      };
    });
  }

  function filterCounts(allMeta) {
    var query = String(QM.S.accountFilter || '').trim().toLowerCase();
    var matched = query ? allMeta.filter(function (m) { return m.searchBlob.indexOf(query) >= 0; }) : allMeta;
    var widgetCount = 0;
    var issuesCount = 0;
    for (var i = 0; i < matched.length; i++) {
      if (matched[i].widgetState === 'true' || matched[i].widgetState === 'mixed') widgetCount++;
      if (matched[i].hasIssue) issuesCount++;
    }
    return {
      matched: matched,
      all: matched.length,
      widget: widgetCount,
      issues: issuesCount
    };
  }

  function widgetLabelFor(state) {
    if (state === 'true') return t('accounts.widgetToggleOff');
    if (state === 'mixed') return t('accounts.widgetToggleMixed');
    return t('accounts.widgetToggleOn');
  }

  function accountRowHtml(meta, opts) {
    opts = opts || {};
    var entry = meta.entry;
    var account = meta.account;
    var selected = !QM.S.poolId && QM.S.accountId === account.id;
    var canReorder = !!opts.canReorder;
    var isFirst = !!opts.isFirst;
    var isLast = !!opts.isLast;
    var timeBit = entry.observedAt ? F.clock(Date.parse(entry.observedAt)) : statusText(entry);
    var subText = (meta.prov.code || account.provider) + ' · ' +
      (entry.status && entry.status !== 'healthy' ? statusText(entry) : timeBit);
    var widgetTitle = widgetLabelFor(meta.widgetState);

    return '<div class="list-row' + (selected ? ' is-selected' : '') + '"' +
      ' role="button" tabindex="0"' +
      ' data-account="' + U.esc(account.id) + '"' +
      ' data-can-drag="' + (canReorder ? 'true' : 'false') + '"' +
      ' style="--row-accent:' + U.esc(meta.color) + ';--acct:' + U.esc(meta.color) + '"' +
      ' aria-current="' + (selected ? 'true' : 'false') + '">' +
      (canReorder
        ? '<span class="list-grip" title="' + U.esc(t('accounts.dragHint')) + '" aria-hidden="true">⋮⋮</span>'
        : '') +
      '<span class="acct-dot" aria-hidden="true"></span>' +
      '<span class="list-main">' +
      '<b title="' + U.esc(account.alias) + '">' + U.esc(account.alias) + '</b>' +
      '<span class="sub"><span class="status-dot" data-tone="' + U.esc(statusTone(entry)) + '" aria-hidden="true"></span>' +
      U.esc(subText) + '</span></span>' +
      '<span class="list-right">' +
      '<span class="list-pct" data-state="' + U.esc(meta.pctState) + '">' + U.esc(meta.pctText) + '</span>' +
      (canReorder
        ? '<span class="list-move-btns">' +
          '<button type="button" class="list-move-btn" data-account-move="up" data-account-id="' + U.esc(account.id) + '"' +
          (isFirst ? ' disabled' : '') + ' aria-label="' + U.esc(t('accounts.moveUp')) + '" title="' +
          U.esc(t('accounts.moveUp')) + '">↑</button>' +
          '<button type="button" class="list-move-btn" data-account-move="down" data-account-id="' + U.esc(account.id) + '"' +
          (isLast ? ' disabled' : '') + ' aria-label="' + U.esc(t('accounts.moveDown')) + '" title="' +
          U.esc(t('accounts.moveDown')) + '">↓</button>' +
          '</span>'
        : '') +
      (meta.hasItems
        ? '<button type="button" class="list-eye-btn" data-account-widget="' + U.esc(account.id) + '"' +
          ' aria-pressed="' + U.esc(meta.widgetState) + '"' +
          ' aria-label="' + U.esc(widgetTitle) + '" title="' + U.esc(widgetTitle) + '">' +
          eyeSvg(meta.widgetState) + '</button>'
        : '') +
      '</span></div>';
  }

  function renderAccountListBody() {
    var S = QM.S;
    var allMeta = buildAccountMeta();
    if (!allMeta.length) {
      return {
        html: '<div class="accounts-empty">' + U.esc(t('ledger.empty')) + '</div>',
        counts: { all: 0, widget: 0, issues: 0 },
        total: 0
      };
    }

    var fc = filterCounts(allMeta);
    var quick = S.accountQuickFilter || 'all';
    var filtered = fc.matched.filter(function (m) {
      if (quick === 'widget') return m.widgetState === 'true' || m.widgetState === 'mixed';
      if (quick === 'issues') return m.hasIssue;
      return true;
    });

    if (!filtered.length) {
      return {
        html: '<div class="accounts-empty">' + U.esc(t('accounts.noMatch')) + '</div>',
        counts: fc,
        total: allMeta.length
      };
    }

    var sortMode = S.accountSort || 'order';
    var hasFilter = !!String(S.accountFilter || '').trim() || quick !== 'all';

    if (sortMode === 'provider') {
      var providers = S.providers || [];
      var known = Object.create(null);
      var groups = [];
      providers.forEach(function (p) {
        known[p.id] = true;
        var members = filtered.filter(function (m) { return m.account.provider === p.id; });
        if (members.length) groups.push({ id: p.id, label: C().providerDisplay(p.id).name, members: members });
      });
      var extras = Object.create(null);
      filtered.forEach(function (m) {
        if (known[m.account.provider]) return;
        if (!extras[m.account.provider]) extras[m.account.provider] = [];
        extras[m.account.provider].push(m);
      });
      for (var pid in extras) {
        groups.push({ id: pid, label: C().providerDisplay(pid).name, members: extras[pid] });
      }
      var groupedHtml = groups.map(function (g) {
        var collapsed = !!(S.collapsedProviders && S.collapsedProviders[g.id]);
        g.members.sort(function (a, b) { return a.displayRank - b.displayRank; });
        return '<div class="list">' +
          '<button type="button" class="accounts-group-head" data-provider-toggle="' + U.esc(g.id) + '"' +
          ' aria-expanded="' + (collapsed ? 'false' : 'true') + '">' +
          '<span>' + U.esc(g.label) + '</span>' +
          '<span class="num">' + (collapsed ? '▸ ' : '▾ ') + g.members.length + '</span></button>' +
          (collapsed ? '' : g.members.map(function (m) { return accountRowHtml(m, { canReorder: false }); }).join('')) +
          '</div>';
      }).join('');
      return { html: groupedHtml, counts: fc, total: allMeta.length };
    }

    var sorted = filtered.slice();
    if (sortMode === 'remaining') {
      sorted.sort(function (a, b) {
        var d = a.remainingSort - b.remainingSort;
        return d !== 0 ? d : (a.displayRank - b.displayRank);
      });
    } else if (sortMode === 'status') {
      sorted.sort(function (a, b) {
        var d = a.statusRank - b.statusRank;
        if (d !== 0) return d;
        var r = a.remainingSort - b.remainingSort;
        return r !== 0 ? r : (a.displayRank - b.displayRank);
      });
    } else if (sortMode === 'name') {
      sorted.sort(function (a, b) {
        var na = String(a.account.alias || '');
        var nb = String(b.account.alias || '');
        try { return na.localeCompare(nb, S.lang || undefined, { sensitivity: 'base' }); }
        catch (_) { return na < nb ? -1 : na > nb ? 1 : 0; }
      });
    } else {
      sorted.sort(function (a, b) { return a.displayRank - b.displayRank; });
    }

    var canReorder = sortMode === 'order' && !hasFilter && sorted.length > 1;
    var rowsHtml = sorted.map(function (m, idx) {
      return accountRowHtml(m, {
        canReorder: canReorder,
        isFirst: idx === 0,
        isLast: idx === sorted.length - 1
      });
    }).join('');

    return { html: rowsHtml, counts: fc, total: allMeta.length };
  }

  function sidebarPools() {
    var list = C().pools();
    var byId = Object.create(null);
    list.forEach(function (p) { byId[p.poolId] = p; });
    var out = [];
    var seen = Object.create(null);
    function pushPool(p) {
      if (!p || seen[p.poolId]) return;
      seen[p.poolId] = true;
      out.push(p);
    }

    pushPool(byId['openai-credits'] || C().poolById('openai-credits'));

    var wbAi = byId['workbuddy-ai'];
    var wbCn = byId['workbuddy-cn'];
    var wbAiActive = wbAi && C().isActivePool(wbAi);
    var wbCnActive = wbCn && C().isActivePool(wbCn);
    if (wbAiActive && wbCnActive) {
      pushPool(wbAi);
      pushPool(wbCn);
    } else if (wbCnActive) {
      pushPool(wbCn);
    } else if (wbAiActive) {
      pushPool(wbAi);
    } else {
      pushPool(C().poolById(C().defaultWorkbuddyPoolId()));
    }

    var trAi = byId['trae-ai-credits'];
    var trCn = byId['trae-cn-credits'];
    var trAiActive = trAi && C().isActivePool(trAi);
    var trCnActive = trCn && C().isActivePool(trCn);
    if (trAiActive && trCnActive) {
      pushPool(trAi);
      pushPool(trCn);
    } else if (trAiActive) {
      pushPool(trAi);
    } else if (trCnActive) {
      pushPool(trCn);
    } else {
      pushPool(C().poolById(C().defaultTraePoolId()));
    }

    /* 同时展示通过 CLI / Harness 注册的所有自定义积分池 */
    list.forEach(function (p) {
      if (p && p.custom) pushPool(p);
    });
    return out;
  }

  function poolRowStatus(pool) {
    var zh = QM.isZh ? QM.isZh(QM.S.lang) : false;
    if (pool.pending) return { tone: 'low', text: t('cp.fresh.pending') };
    if (pool.syncStatus === 'auth_required') return { tone: 'critical', text: t('cp.fresh.authRequired') };
    if (!C().hasRecord(pool)) {
      return {
        tone: 'muted',
        text: pool.supportsWebSync
          ? (pool.enabled ? t('cp.fresh.autoEvery') : t('cp.fresh.notConnected'))
          : t('cp.fresh.unrecorded')
      };
    }
    var amt = (zh ? pool.remainingTextZh : pool.remainingTextEn) ||
      (pool.remainingMinor != null ? C().formatMinor(pool.remainingMinor, pool.scale, pool.unit, QM.S.lang) : t('cp.remainingUnknown'));
    var tone = (pool.exhausted || pool.urgency === 'urgent' || pool.urgency === 'expired') ? 'critical'
      : (pool.urgency === 'soon' || pool.stale) ? 'low' : 'ok';
    return { tone: tone, text: amt };
  }

  function creditPoolsListHtml() {
    var list = sidebarPools();
    if (!list.length) return '';
    var S = QM.S;
    var totalItems = (S.accounts || []).length + list.length;
    var collapsed = S.accountPoolsCollapsed != null
      ? !!S.accountPoolsCollapsed
      : (totalItems > 8 && !S.poolId);

    var bodyHtml = collapsed ? '' : (
      '<div class="list">' +
      list.map(function (pool) {
        var selected = S.poolId === pool.poolId && !S.accountId;
        var st = poolRowStatus(pool);
        var accent = C().poolAccent(pool.provider || pool.poolId);
        var badges = '';
        if (pool.custom) badges += '<span class="badge-custom">' + U.esc(t('credits.customBadge')) + '</span>';
        if (pool.hasHarness) badges += '<span class="badge-harness">' + U.esc(t('credits.harnessBadge')) + '</span>';
        if (!badges) {
          badges = S.synthetic
            ? '<span class="chip chip-demo">' + U.esc(t('acc.demoBadge')) + '</span>'
            : '<span class="chip">' + U.esc(t('acc.creditPoolBadge')) + '</span>';
        }
        return '<button type="button" class="list-row' + (selected ? ' is-selected' : '') + '"' +
          ' data-pool="' + U.esc(pool.poolId) + '"' +
          ' style="--row-accent:' + U.esc(accent) + ';--acct:' + U.esc(accent) + '"' +
          ' aria-current="' + (selected ? 'true' : 'false') + '">' +
          '<span class="acct-dot" aria-hidden="true"></span>' +
          '<span class="list-main"><b>' + U.esc(C().poolTitle(pool)) + '</b>' +
          '<span class="sub"><span class="status-dot" data-tone="' + U.esc(st.tone) + '" aria-hidden="true"></span>' +
          U.esc(st.text) + '</span></span>' +
          '<span class="tag-row">' + badges + '</span></button>';
      }).join('') +
      '</div><div class="cp-cli-hint">' + U.esc(t('credits.cliHint')) + '</div>'
    );

    return '<section class="card" aria-label="' + U.esc(t('acc.creditPoolsSection')) + '">' +
      '<div class="card-head">' +
      '<h2 class="card-title">' + U.esc(t('acc.creditPoolsSection')) + '</h2>' +
      '<span class="spacer"></span>' +
      '<button type="button" class="btn btn-ghost btn-sm" data-toggle-pools="1" aria-expanded="' +
      (collapsed ? 'false' : 'true') + '">' +
      '<span class="num">' + list.length + '</span> ' + (collapsed ? '▸' : '▾') + '</button></div>' +
      bodyHtml + '</section>';
  }

  /* ---------- 滚动渐变观测 ---------- */

  function updateScrollFades(scrollEl) {
    if (!scrollEl) return;
    var top = scrollEl.scrollTop > 2;
    var bottom = scrollEl.scrollTop + scrollEl.clientHeight < scrollEl.scrollHeight - 2;
    scrollEl.setAttribute('data-fade-top', top ? 'true' : 'false');
    scrollEl.setAttribute('data-fade-bottom', bottom ? 'true' : 'false');
  }

  function attachScrollFade(scrollEl, detailEl) {
    if (scrollObserver) {
      scrollObserver.disconnect();
      scrollObserver = null;
    }
    var targets = [scrollEl, detailEl].filter(Boolean);
    if (!targets.length) return;
    targets.forEach(function (node) {
      var onScroll = function () { updateScrollFades(node); };
      node.addEventListener('scroll', onScroll, { passive: true });
      updateScrollFades(node);
    });
    if (typeof ResizeObserver === 'function') {
      scrollObserver = new ResizeObserver(function () {
        targets.forEach(updateScrollFades);
      });
      targets.forEach(function (node) {
        scrollObserver.observe(node);
        var body = node.querySelector && node.querySelector('.accounts-list-body');
        if (body) scrollObserver.observe(body);
      });
    }
  }

  /* ---------- 仅更新列表主体（输入搜索/切筛选/切排序时 0 失焦、0 IME 中断） ---------- */

  function updateListOnly(el) {
    if (!el) return;
    var res = renderAccountListBody();
    var body = el.querySelector('.accounts-list-body');
    if (body) body.innerHTML = res.html;
    ['all', 'widget', 'issues'].forEach(function (key) {
      var badge = el.querySelector('[data-filter-count="' + key + '"]');
      if (badge) badge.textContent = String(res.counts[key] || 0);
      var chip = el.querySelector('[data-account-filter="' + key + '"]');
      if (chip) chip.setAttribute('aria-pressed', (QM.S.accountQuickFilter || 'all') === key ? 'true' : 'false');
    });
    updateScrollFades(el.querySelector('.accounts-scroll'));
  }

  /* ---------- 主渲染 ---------- */

  function render(el) {
    pageRoot = el;
    var S = QM.S;
    var side = el.querySelector('.accounts-side');
    var scrollBox = el.querySelector('.accounts-scroll');
    var previous = el.querySelector('#account-panel');
    var owner = S.accountId ? 'acct:' + S.accountId : S.poolId ? 'pool:' + S.poolId : '';
    var leftTop = side ? side.scrollTop : 0;
    var scrollTop = scrollBox ? scrollBox.scrollTop : 0;
    var rightTop = previous && previous.dataset.owner === owner ? previous.scrollTop : 0;

    var res = renderAccountListBody();
    var sortMode = S.accountSort || 'order';
    var quick = S.accountQuickFilter || 'all';
    var sortOptions = [
      ['order', t('accounts.sortOrder')],
      ['provider', t('accounts.sortProvider')],
      ['remaining', t('accounts.sortRemaining')],
      ['status', t('accounts.sortStatus')],
      ['name', t('accounts.sortName')]
    ].map(function (opt) {
      return '<option value="' + U.esc(opt[0]) + '"' + (opt[0] === sortMode ? ' selected' : '') + '>' +
        U.esc(opt[1]) + '</option>';
    }).join('');

    var filterChips = [
      ['all', t('accounts.filterAll'), res.counts.all],
      ['widget', t('accounts.filterWidget'), res.counts.widget],
      ['issues', t('accounts.filterIssues'), res.counts.issues]
    ].map(function (chip) {
      return '<button type="button" class="accounts-filter-chip" data-account-filter="' + U.esc(chip[0]) + '"' +
        ' aria-pressed="' + (quick === chip[0] ? 'true' : 'false') + '">' +
        '<span>' + U.esc(chip[1]) + '</span>' +
        '<span class="chip-count" data-filter-count="' + U.esc(chip[0]) + '">' + chip[2] + '</span></button>';
    }).join('');

    el.innerHTML = '<div class="page-head"><h1 class="page-title">' + U.esc(t('acc.title')) + '</h1></div>' +
      '<div class="accounts">' +
      '<div class="accounts-side">' +
      '<div class="card"><div class="accounts-actions">' +
      '<button type="button" class="btn btn-primary" data-accounts="connect" title="' + U.esc(t('acc.connect')) + '">' +
      U.esc(t('acc.connect')) + '</button>' +
      '<button type="button" class="btn" data-accounts="discover" title="' + U.esc(t('acc.discover')) + '"' +
      (S.operation && S.operation.pending ? ' disabled' : '') + '>' +
      U.esc(t('acc.discover')) + '</button>' +
      '<button type="button" class="btn btn-ghost" data-accounts="demo" title="' +
      U.esc(S.synthetic ? t('acc.demoOff') : t('acc.demoOn')) + '">' +
      U.esc(S.synthetic ? t('acc.demoOff') : t('acc.demoOn')) + '</button>' +
      '</div></div>' +
      '<section class="card accounts-card" aria-label="' + U.esc(t('acc.list')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('acc.list')) + '</h2>' +
      '<span class="spacer"></span><span class="chip num">' + res.total + '</span></div>' +
      '<div class="accounts-toolbar">' +
      '<div class="accounts-toolbar-row">' +
      '<input type="search" class="input accounts-search" data-account-search' +
      ' value="' + U.esc(S.accountFilter || '') + '"' +
      ' placeholder="' + U.esc(t('accounts.searchPlaceholder')) + '"' +
      ' aria-label="' + U.esc(t('accounts.searchPlaceholder')) + '">' +
      '<select class="input accounts-sort" data-account-sort' +
      ' aria-label="' + U.esc(t('accounts.sortLabel')) + '" title="' + U.esc(t('accounts.sortLabel')) + '">' +
      sortOptions + '</select>' +
      '</div>' +
      '<div class="accounts-filter-chips" role="group" aria-label="' + U.esc(t('acc.list')) + '">' +
      filterChips + '</div></div>' +
      '<div class="accounts-scroll" data-fade-top="false" data-fade-bottom="false">' +
      '<div class="accounts-list-body">' + res.html + '</div></div>' +
      '</section>' +
      creditPoolsListHtml() +
      '</div>' +
      '<section class="card accounts-detail-scroll" id="account-panel" data-fade-top="false" data-fade-bottom="false" aria-live="polite"></section>' +
      '</div>';

    var panel = el.querySelector('#account-panel');
    QM.accountEditor.render(panel);
    panel.dataset.owner = owner;
    var nextSide = el.querySelector('.accounts-side');
    if (nextSide) nextSide.scrollTop = leftTop;
    var nextScroll = el.querySelector('.accounts-scroll');
    if (nextScroll) nextScroll.scrollTop = scrollTop;
    panel.scrollTop = rightTop;
    attachScrollFade(nextScroll, panel);
  }

  /* ---------- 1-Click 悬浮窗可见性切换（支持多分组账号顺序 CAS 安全写入） ---------- */

  function toggleAccountWidget(accountId, btn) {
    var acctItems = (QM.S.items || []).filter(function (it) { return it && it.accountId === accountId; });
    if (!acctItems.length) return;
    var allOn = acctItems.every(function (it) { return !!it.widget; });
    var nextWidget = !allOn;
    var toChange = acctItems.filter(function (it) { return !!it.widget !== nextWidget; });
    if (!toChange.length) return;

    if (btn && btn.classList && QM.S.motion !== 'reduced') {
      btn.classList.remove('is-popping');
      void btn.offsetWidth;
      btn.classList.add('is-popping');
      setTimeout(function () { if (btn && btn.classList) btn.classList.remove('is-popping'); }, 220);
    }

    if (toChange.length === 1) {
      QM.api.setDisplay(toChange[0].id, 'widget', nextWidget).then(function (ok) {
        if (!ok) QM.toast({ text: t('toast.failed'), kind: 'error' });
      });
      return;
    }

    /* 多分组账号：每步写完同步拉取最新 revision，彻底杜绝 CAS revision 冲突。 */
    var chain = Promise.resolve(true);
    toChange.forEach(function (it, idx) {
      var isLast = idx === toChange.length - 1;
      chain = chain.then(function (ok) {
        if (!ok) return false;
        return QM.api.send({
          type: 'setDisplay',
          id: String(it.id),
          scope: 'widget',
          enabled: nextWidget,
          revision: QM.S.revision || 0
        }, isLast).then(function () {
          return isLast ? true : QM.api.fetchState().then(function () { return true; });
        }, function () {
          return false;
        });
      });
    });
    chain.then(function (ok) {
      if (!ok) QM.toast({ text: t('toast.failed'), kind: 'error' });
    });
  }

  /* ---------- 账号顺序移动（↑/↓、Alt+↑/↓、FLIP 拖拽） ---------- */

  function moveAccountStep(accountId, direction) {
    if (!pageRoot) return;
    var rows = accountRowsIn(pageRoot.querySelector('.accounts-list-body'));
    var ids = rows.map(function (r) { return r.getAttribute('data-account'); });
    var index = ids.indexOf(accountId);
    if (index < 0) return;
    var targetIndex = direction === 'up' ? index - 1 : index + 1;
    if (targetIndex < 0 || targetIndex >= ids.length) return;
    var anchorId = ids[targetIndex];
    QM.api.moveAccount(accountId, anchorId, direction === 'up').then(function (ok) {
      if (ok) {
        QM.toast({ text: t('accounts.reordered'), ms: 2000 });
      } else {
        QM.toast({
          text: t('toast.failed') + (QM.S.commandError ? ' · ' + QM.S.commandError : ''),
          kind: 'error'
        });
      }
    });
  }

  function accountRowsIn(list) {
    if (!list) return [];
    return Array.prototype.filter.call(list.children, function (node) {
      return node.classList && node.classList.contains('list-row') && node.hasAttribute('data-account');
    });
  }

  function orderOf(list) {
    return accountRowsIn(list).map(function (row) { return row.getAttribute('data-account'); });
  }

  function flipReorder(list, draggedRow, clientY) {
    var siblings = accountRowsIn(list).filter(function (r) { return r !== draggedRow; });
    if (!siblings.length) return;

    var targetIndex = siblings.length;
    for (var i = 0; i < siblings.length; i++) {
      var rect = siblings[i].getBoundingClientRect();
      if (clientY < rect.top + rect.height / 2) {
        targetIndex = i;
        break;
      }
    }

    var currentIdx = accountRowsIn(list).indexOf(draggedRow);
    if (currentIdx === targetIndex) return;

    /* FLIP First: 记录受影响兄弟行的旧位置 */
    var beforeTops = [];
    for (var b = 0; b < siblings.length; b++) {
      beforeTops.push(siblings[b].getBoundingClientRect().top);
    }

    var ref = targetIndex < siblings.length ? siblings[targetIndex] : null;
    list.insertBefore(draggedRow, ref);

    if (QM.S.motion === 'reduced') return;

    /* FLIP Invert + Play: 仅动画 GPU transform，零布局抖动 */
    var moved = [];
    for (var a = 0; a < siblings.length; a++) {
      var row = siblings[a];
      var dy = beforeTops[a] - row.getBoundingClientRect().top;
      if (Math.abs(dy) > 0.5) {
        row.classList.remove('is-flipping');
        row.style.transform = 'translateY(' + dy.toFixed(1) + 'px)';
        moved.push(row);
      }
    }
    if (!moved.length) return;
    void list.offsetHeight;
    for (var m = 0; m < moved.length; m++) {
      (function (node) {
        node.classList.add('is-flipping');
        node.style.transform = '';
        var cleanup = function () {
          node.classList.remove('is-flipping');
          node.removeEventListener('transitionend', cleanup);
        };
        node.addEventListener('transitionend', cleanup);
        setTimeout(cleanup, 240);
      })(moved[m]);
    }
  }

  function restoreDragOrder(d) {
    var byId = Object.create(null);
    accountRowsIn(d.list).forEach(function (row) {
      byId[row.getAttribute('data-account')] = row;
    });
    d.original.forEach(function (id) {
      if (byId[id]) d.list.appendChild(byId[id]);
    });
  }

  function endDrag(commit) {
    if (!drag) return;
    var d = drag;
    drag = null;
    if (!d.active) return;

    d.list.classList.remove('is-reordering');
    if (d.scroll) d.scroll.classList.remove('is-reordering');
    d.row.classList.remove('is-dragging');
    QM.S.dragging = false;
    dragEndedAt = Date.now();

    var nextOrder = orderOf(d.list);
    if (!commit || nextOrder.join('\n') === d.original.join('\n')) {
      restoreDragOrder(d);
      if (QM.S.renderPending) { QM.S.renderPending = false; QM.render(); }
      return;
    }

    var at = nextOrder.indexOf(d.id);
    var nextId = nextOrder[at + 1] || null;
    var prevId = nextOrder[at - 1] || null;
    var anchor = nextId || prevId;
    if (!anchor) { QM.render(); return; }

    QM.api.moveAccount(d.id, anchor, !!nextId).then(function (ok) {
      if (ok) {
        QM.toast({ text: t('accounts.reordered'), ms: 2000 });
      } else {
        restoreDragOrder(d);
        QM.toast({
          text: t('toast.failed') + (QM.S.commandError ? ' · ' + QM.S.commandError : ''),
          kind: 'error'
        });
        QM.render();
      }
    });
  }

  function onPointerDown(event) {
    if (event.button != null && event.button !== 0) return;
    if (event.target.closest('button, a, input, textarea, select')) return;
    var row = event.target.closest('.accounts-list-body .list-row[data-account]');
    if (!row || row.getAttribute('data-can-drag') !== 'true' || !row.parentNode) return;
    drag = {
      id: row.getAttribute('data-account'),
      row: row,
      list: row.parentNode,
      scroll: row.closest('.accounts-scroll'),
      startX: event.clientX,
      startY: event.clientY,
      original: orderOf(row.parentNode),
      active: false
    };
  }

  function onPointerMove(event) {
    if (!drag) return;
    if (!drag.active) {
      var dx = event.clientX - drag.startX;
      var dy = event.clientY - drag.startY;
      if (dx * dx + dy * dy < 36) return;
      drag.active = true;
      QM.S.dragging = true;
      drag.list.classList.add('is-reordering');
      if (drag.scroll) drag.scroll.classList.add('is-reordering');
      drag.row.classList.add('is-dragging');
      var sel = window.getSelection && window.getSelection();
      if (sel && sel.removeAllRanges) sel.removeAllRanges();
    }
    flipReorder(drag.list, drag.row, event.clientY);
  }

  function wireDrag(el) {
    el.addEventListener('pointerdown', onPointerDown);
    if (dragWired) return;
    dragWired = true;
    window.addEventListener('pointermove', onPointerMove);
    window.addEventListener('pointerup', function () { endDrag(true); });
    window.addEventListener('pointercancel', function () { endDrag(false); });
    document.addEventListener('keydown', function (event) {
      if (event.key === 'Escape' && drag) endDrag(false);
    });
  }

  /* ---------- 事件绑定 ---------- */

  function wire(el) {
    pageRoot = el;
    wireDrag(el);

    el.addEventListener('input', function (event) {
      var search = event.target && event.target.closest && event.target.closest('[data-account-search]');
      if (!search) return;
      QM.S.accountFilter = search.value;
      /* 仅更新 .accounts-list-body 与计数，绝不重建搜索框，100% 保留键盘焦点与中文/日文/韩文 IME 合成。 */
      updateListOnly(el);
    });

    el.addEventListener('change', function (event) {
      var sortSel = event.target && event.target.closest && event.target.closest('[data-account-sort]');
      if (!sortSel) return;
      if (QM.saveAccountSort) QM.saveAccountSort(sortSel.value);
      else QM.S.accountSort = sortSel.value;
      updateListOnly(el);
    });

    el.addEventListener('keydown', function (event) {
      var row = event.target && event.target.closest && event.target.closest('.accounts-list-body .list-row[data-account]');
      if (!row || event.target !== row) return;
      if (event.altKey && row.getAttribute('data-can-drag') === 'true') {
        if (event.key === 'ArrowUp') {
          event.preventDefault();
          moveAccountStep(row.getAttribute('data-account'), 'up');
          return;
        }
        if (event.key === 'ArrowDown') {
          event.preventDefault();
          moveAccountStep(row.getAttribute('data-account'), 'down');
          return;
        }
      }
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        QM.S.poolId = null;
        QM.S.accountId = row.getAttribute('data-account');
        QM.accountEditor.reset();
        QM.render();
      }
    });

    el.addEventListener('click', function (event) {
      if (Date.now() - dragEndedAt < 350) return;

      var widgetBtn = event.target.closest('[data-account-widget]');
      if (widgetBtn) {
        event.stopPropagation();
        toggleAccountWidget(widgetBtn.getAttribute('data-account-widget'), widgetBtn);
        return;
      }

      var moveBtn = event.target.closest('[data-account-move]');
      if (moveBtn) {
        event.stopPropagation();
        moveAccountStep(moveBtn.getAttribute('data-account-id'), moveBtn.getAttribute('data-account-move'));
        return;
      }

      var filterBtn = event.target.closest('[data-account-filter]');
      if (filterBtn) {
        QM.S.accountQuickFilter = filterBtn.getAttribute('data-account-filter') || 'all';
        updateListOnly(el);
        return;
      }

      var provToggle = event.target.closest('[data-provider-toggle]');
      if (provToggle) {
        var pid = provToggle.getAttribute('data-provider-toggle');
        QM.S.collapsedProviders = QM.S.collapsedProviders || Object.create(null);
        QM.S.collapsedProviders[pid] = !QM.S.collapsedProviders[pid];
        updateListOnly(el);
        return;
      }

      var poolsToggle = event.target.closest('[data-toggle-pools]');
      if (poolsToggle) {
        var expanded = poolsToggle.getAttribute('aria-expanded') === 'true';
        QM.S.accountPoolsCollapsed = expanded;
        QM.render();
        return;
      }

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
              ? t('acc.discoveredWithAgy', { n: count })
              : count
              ? t('acc.discovered') + ' · ' + count
              : checking
              ? QM.tr('正在验证本机 Antigravity 额度…', 'Checking local Antigravity usage…')
              : t('acc.discoveredNone');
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

  QM.pageAccounts = {
    render: render,
    wire: wire,
    updateListOnly: updateListOnly,
    updateScrollFades: updateScrollFades
  };
  QM.pages.register('accounts', QM.pageAccounts);
})();
