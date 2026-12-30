/* QuotaMochi · 总览页（C1 非对称情报驾驶舱）+ 共用积分池卡片模块（QM.creditPoolsUi）
 * 上：三区非对称情报带（无缝双面 Hero：最紧/阻塞 | 人类友好「当前首选」+ 定位；中：消耗雷达；右：余光速览可横滑托盘）。
 * 下：可拖拽独立滚动双舱驾驶舱（左：带搜索/筛选/鲜明账号色的额度账本；右：彩色自适应趋势图 + 精简溢出菜单积分池与余额）。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var U = QM.util, F = QM.format;

  var UNIT_RE = /^(.*?)(%| tokens| 次| 积分| credits| req)$/;
  var lastBalance = Object.create(null);
  var pendingCharts = [];
  var ledgerObserver = null;
  var overviewElRef = null;

  function C() { return QM.credits; }
  function t(key, vars) { return QM.t(key, vars); }

  function accountEntryFor(accountId) {
    return (QM.S.accounts || []).filter(function (a) { return a.account && a.account.id === accountId; })[0] || null;
  }

  function rowColor(row) {
    if (!row) return 'var(--accent)';
    var entry = accountEntryFor(row.accountId);
    if (QM.accountColor) {
      return QM.accountColor(entry || { id: row.accountId || row.id, provider: '' }, [row]);
    }
    return QM.preview.rowColor(row);
  }

  function providerName(accountId) {
    var entry = accountEntryFor(accountId);
    if (!entry) return t('common.unknown');
    return C().providerDisplay(entry.account.provider).name;
  }

  function tierLabel(tier) { return t('focus.tier.' + (tier || 'rest')); }

  function splitReadingHtml(text) {
    var raw = String(text == null ? '—' : text);
    var parts = UNIT_RE.exec(raw);
    return parts
      ? U.esc(parts[1]) + '<small>' + U.esc(parts[2].trim()) + '</small>'
      : U.esc(raw);
  }

  function eyeSvg(visible) {
    return visible
      ? '<svg width="13" height="13" viewBox="0 0 16 16" aria-hidden="true" focusable="false">' +
        '<path d="M1.5 8s2.5-4 6.5-4 6.5 4 6.5 4-2.5 4-6.5 4-6.5-4-6.5-4Z" fill="none" stroke="currentColor" stroke-width="1.3"/>' +
        '<circle cx="8" cy="8" r="1.9" fill="none" stroke="currentColor" stroke-width="1.3"/></svg>'
      : '<svg width="13" height="13" viewBox="0 0 16 16" aria-hidden="true" focusable="false">' +
        '<path d="M2 2l12 12M4.3 4.8C2.6 5.9 1.5 8 1.5 8s2.5 4 6.5 4c1.4 0 2.6-.4 3.6-1M7 4.1c.3-.1.7-.1 1-.1 4 0 6.5 4 6.5 4s-.7 1.2-2 2.2" fill="none" stroke="currentColor" stroke-width="1.3" stroke-linecap="round"/></svg>';
  }

  /* ==========================================================================
   * 共用积分池卡片与表单渲染（总览页与账号页共用；Law E：1 主 CTA + 眼睛 + ··· 溢出菜单）
   * ========================================================================== */

  function poolFreshnessPill(pool) {
    var S = QM.S;
    if (pool.pending) {
      return '<span class="cp-pill" data-tone="stale"><span class="spin" aria-hidden="true"></span>' +
        U.esc(t('cp.fresh.pending')) + '</span>';
    }
    if (pool.syncStatus === 'auth_required') {
      return '<span class="cp-pill" data-tone="auth">' + U.esc(t('cp.fresh.authRequired')) + '</span>';
    }
    if (!C().hasRecord(pool)) {
      var label = pool.supportsWebSync
        ? (pool.enabled ? t('cp.fresh.autoEvery') : t('cp.fresh.notConnected'))
        : t('cp.fresh.unrecorded');
      return '<span class="cp-pill" data-tone="normal">' + U.esc(label) + '</span>';
    }
    var ago = pool.recordedAt ? F.ago(Date.parse(pool.recordedAt), S.now) : null;
    if (pool.freshness === 'stale_past_expiry') {
      return '<span class="cp-pill" data-tone="urgent">' + U.esc(t('cp.fresh.stalePastExpiry')) + '</span>';
    }
    if (pool.freshness === 'stale_offline') {
      return '<span class="cp-pill" data-tone="stale">' + U.esc(t('cp.fresh.staleOffline')) + '</span>';
    }
    if (pool.freshness === 'stale_age') {
      return '<span class="cp-pill" data-tone="stale">' +
        U.esc(ago ? t('cp.fresh.staleAge', { t: ago }) : t('cp.pill.stale')) + '</span>';
    }
    if (pool.freshness === 'fresh' && pool.automatic) {
      var text = ago ? t('cp.fresh.syncedAgo', { t: ago }) : t('cp.fresh.fresh');
      var tip = pool.enabled ? t('cp.fresh.autoEvery') : '';
      return '<span class="cp-pill" data-tone="ok"' + (tip ? ' title="' + U.esc(tip) + '"' : '') + '>' +
        U.esc(text) + '</span>';
    }
    return '<span class="cp-pill" data-tone="normal">' + U.esc(t('cp.fresh.manual')) + '</span>';
  }

  function poolExpiryCue(pool) {
    var hasRec = C().hasRecord(pool);
    if (!hasRec) {
      return {
        text: pool.supportsWebSync ? t('cp.note.webSyncHint') : t('cp.note.guidedHint'),
        pill: null
      };
    }
    if (pool.exhausted || pool.urgency === 'exhausted') {
      return {
        text: t('cp.expiry.exhausted'),
        pill: { tone: 'exhausted', text: t('cp.pill.exhausted') }
      };
    }
    if (pool.urgency === 'perpetual') {
      return {
        text: t('cp.expiry.perpetual'),
        pill: { tone: 'perpetual', text: t('cp.pill.perpetual') }
      };
    }
    var ne = pool.nearestExpiry;
    if (ne) {
      var amt = C().formatMinor(ne.expiringMinor, pool.scale, pool.unit, QM.S.lang);
      var dateStr = C().expiryDateText(ne.expiry);
      var days = ne.daysLeft;
      if (pool.urgency === 'expired' || (days != null && days < 0)) {
        return {
          text: t('cp.expiry.expired', { d: dateStr }),
          pill: { tone: 'expired', text: t('time.expired') }
        };
      }
      if (days != null && days <= 0) {
        return {
          text: t('cp.expiry.today', { a: amt, d: dateStr }),
          pill: { tone: 'urgent', text: t('time.expiresToday') }
        };
      }
      if (days === 1) {
        return {
          text: t('cp.expiry.tomorrow', { a: amt, d: dateStr }),
          pill: { tone: 'urgent', text: t('cp.pill.tomorrow') }
        };
      }
      if (days != null) {
        var tone = pool.urgency === 'urgent' ? 'urgent' : pool.urgency === 'soon' ? 'soon' : 'normal';
        var pillText = pool.urgency === 'urgent' ? t('cp.pill.urgent')
          : pool.urgency === 'soon' ? t('time.expiresInDays', { n: days })
          : null;
        return {
          text: t(ne.partial ? 'cp.expiry.nearestPartial' : 'cp.expiry.nearest', {
            a: amt, d: dateStr, n: days
          }),
          pill: pillText ? { tone: tone, text: pillText } : null
        };
      }
      return {
        text: t('cp.expiry.dateOnly', { a: amt, d: dateStr }),
        pill: null
      };
    }
    if (pool.urgency === 'expired') {
      return {
        text: t('time.expired'),
        pill: { tone: 'expired', text: t('time.expired') }
      };
    }
    return {
      text: t('cp.expiry.unknown'),
      pill: null
    };
  }

  function lotStatusTone(status) {
    switch (status) {
      case 'active': return 'ok';
      case 'expiring_soon': return 'soon';
      case 'expired': return 'expired';
      case 'exhausted': return 'exhausted';
      case 'perpetual': return 'perpetual';
      default: return 'normal';
    }
  }

  function lotTimelineHtml(pool, open) {
    var zh = QM.isZh ? QM.isZh(QM.S.lang) : false;
    var lots = pool.lots || [];
    var accent = C().poolAccent(pool.provider || pool.poolId);
    var rows = lots.length ? lots.map(function (lot) {
      var tone = lotStatusTone(lot.status);
      var statusKey = 'cp.lots.status.' + (lot.status || 'unknown');
      var statusLbl = QM.i18nHas && QM.i18nHas(statusKey) ? t(statusKey) : String(lot.status || '');
      var remText = (zh ? lot.remainingTextZh : lot.remainingTextEn) ||
        C().formatMinor(lot.remainingMinor, pool.scale, pool.unit, QM.S.lang);
      var totText = zh ? lot.totalTextZh : lot.totalTextEn;
      var srcText = C().sourceLabel(lot.source);
      var expText = C().expiryDateText(lot.expiry);
      var expTip = C().expiryTooltip(lot.expiry);
      var relText = '';
      if (lot.daysLeft != null) {
        if (lot.daysLeft < 0) relText = t('cp.lots.expiredDays', { n: Math.abs(lot.daysLeft) });
        else if (lot.daysLeft === 0) relText = t('time.expiresToday');
        else if (lot.daysLeft === 1) relText = t('cp.pill.tomorrow');
        else relText = t('cp.lots.daysLeft', { n: lot.daysLeft });
      }
      var hasPct = lot.pct != null && isFinite(lot.pct);
      return '<div class="cp-lot-row">' +
        '<div class="cp-lot-meta">' +
        '<span class="cp-pill" data-tone="' + U.esc(tone) + '">' + U.esc(statusLbl) + '</span>' +
        (srcText ? '<span class="chip">' + U.esc(srcText) + '</span>' : '') +
        (lot.scope ? '<span class="chip">' + U.esc(lot.scope) + '</span>' : '') +
        (expText
          ? '<span' + (expTip ? ' title="' + U.esc(expTip) + '"' : '') + '>' +
            U.esc(lot.expiry && (lot.expiry.kind === 'date' || lot.expiry.kind === 'at')
              ? t('cp.lots.expires', { d: expText })
              : expText) +
            (relText ? ' · ' + U.esc(relText) : '') + '</span>'
          : '') +
        '</div>' +
        '<div class="cp-lot-val num">' + U.esc(remText) +
        (totText ? '<span class="muted">' + U.esc(t('cp.lots.ofTotal', { t: totText })) + '</span>' : '') +
        '</div>' +
        (hasPct
          ? '<div class="cp-lot-bar" aria-hidden="true"><i style="--pct:' +
            U.clamp(lot.pct, 0, 100).toFixed(1) + ';--cp-accent:' + U.esc(accent) + '"></i></div>'
          : '') +
        '</div>';
    }).join('') : '<p class="note">' + U.esc(t('cp.lots.empty')) + '</p>';

    var deduction = C().deductionOrderText(pool);
    var observed = null;
    if (pool.recordedAt) {
      try { observed = new Date(pool.recordedAt).toLocaleString(QM.S.lang || 'en'); }
      catch (_) { observed = new Date(pool.recordedAt).toLocaleString('en-US'); }
    }
    var footParts = [];
    footParts.push('<span>' + U.esc(deduction
      ? t('cp.lots.deduction') + deduction
      : t('cp.lots.deductionUnknown')) + '</span>');
    if (observed) {
      footParts.push('<span>' + U.esc(t('cp.lots.observedAt') + observed) + '</span>');
    }
    footParts.push('<span>' + U.esc(t('cp.note.readonly')) + '</span>');

    return '<div class="cp-lots' + (open ? ' is-open' : '') + '" data-open="' + (open ? 'true' : 'false') + '">' +
      '<div class="cp-lots-inner"><div class="cp-lots-body">' + rows +
      (pool.lotSumMismatch
        ? '<p class="editor-message" data-kind="warn">' + U.esc(t('cp.lots.mismatch')) + '</p>'
        : '') +
      '<div class="cp-lots-foot">' + footParts.join('') + '</div>' +
      '</div></div></div>';
  }

  function defaultLotSource(poolId) {
    if (poolId === 'openai-credits') return 'grant';
    if (C().familyOf(poolId) === 'workbuddy') return 'plan_base';
    if (poolId === 'trae-ai-credits') return 'plan_base';
    if (poolId === 'trae-cn-credits') return 'membership';
    return 'manual';
  }

  function createDraft(pool) {
    var existingLots = (pool.lots || []).map(function (lot) {
      return {
        source: lot.source || defaultLotSource(pool.poolId),
        scope: lot.scope || '',
        remaining: C().formatMinorInput(lot.remainingMinor, pool.scale, pool.unit),
        total: lot.totalMinor != null ? C().formatMinorInput(lot.totalMinor, pool.scale, pool.unit) : '',
        expiresOn: lot.expiry && lot.expiry.kind === 'date' ? lot.expiry.date : ''
      };
    });
    var singleExpiry = '';
    var singleSource = defaultLotSource(pool.poolId);
    var draftLots = [];
    if (existingLots.length > 1) {
      draftLots = existingLots;
    } else if (existingLots.length === 1) {
      singleExpiry = existingLots[0].expiresOn || '';
      singleSource = existingLots[0].source || singleSource;
      if (existingLots[0].scope) draftLots = existingLots;
    } else if (pool.nearestExpiry && pool.nearestExpiry.expiry && pool.nearestExpiry.expiry.kind === 'date') {
      singleExpiry = pool.nearestExpiry.expiry.date;
    }
    return {
      remaining: C().formatMinorInput(pool.remainingMinor, pool.scale, pool.unit),
      total: C().formatMinorInput(pool.totalMinor, pool.scale, pool.unit),
      expiresOn: singleExpiry,
      lotSource: singleSource,
      lots: draftLots,
      error: ''
    };
  }

  function regionSwitcherHtml(pool, context) {
    var family = C().familyOf(pool);
    if (family === 'workbuddy') {
      return '<div class="cp-chips" role="group" aria-label="' + U.esc(t('cp.region.label')) + '">' +
        '<span class="note">' + U.esc(t('cp.region.label')) + '</span>' +
        '<button type="button" class="cp-chip" data-cp-region="workbuddy-ai" data-cp-from="' + U.esc(pool.poolId) +
        '" data-cp-ctx="' + U.esc(context || 'overview') + '"' +
        ' aria-pressed="' + (pool.poolId === 'workbuddy-ai' ? 'true' : 'false') + '">' +
        U.esc(t('cp.region.intl')) + '</button>' +
        '<button type="button" class="cp-chip" data-cp-region="workbuddy-cn" data-cp-from="' + U.esc(pool.poolId) +
        '" data-cp-ctx="' + U.esc(context || 'overview') + '"' +
        ' aria-pressed="' + (pool.poolId === 'workbuddy-cn' ? 'true' : 'false') + '">' +
        U.esc(t('cp.region.cn')) + '</button></div>';
    }
    if (family === 'trae') {
      return '<div class="cp-chips" role="group" aria-label="' + U.esc(t('cp.region.label')) + '">' +
        '<span class="note">' + U.esc(t('cp.region.label')) + '</span>' +
        '<button type="button" class="cp-chip" data-cp-region="trae-cn-credits" data-cp-from="' + U.esc(pool.poolId) +
        '" data-cp-ctx="' + U.esc(context || 'overview') + '"' +
        ' aria-pressed="' + (pool.poolId === 'trae-cn-credits' ? 'true' : 'false') + '">' +
        U.esc(t('cp.region.traeCn')) + '</button>' +
        '<button type="button" class="cp-chip" data-cp-region="trae-ai-credits" data-cp-from="' + U.esc(pool.poolId) +
        '" data-cp-ctx="' + U.esc(context || 'overview') + '"' +
        ' aria-pressed="' + (pool.poolId === 'trae-ai-credits' ? 'true' : 'false') + '">' +
        U.esc(t('cp.region.traeAi')) + '</button></div>';
    }
    return '';
  }

  function manualFormHtml(pool, draft, context) {
    var isUsd = String(pool.unit || '').toUpperCase() === 'USD';
    var isOpenai = pool.poolId === 'openai-credits';
    var remLabel = isOpenai ? t('cp.form.remainingUsd')
      : isUsd ? t('cp.form.remainingQuotaUsd')
      : t('cp.form.remainingCredits');
    var totLabel = isOpenai ? t('cp.form.totalUsd')
      : isUsd ? t('cp.form.totalQuotaUsd')
      : t('cp.form.totalCredits');
    var remPh = isOpenai ? '75.00' : isUsd ? '14.50' : '2400';
    var totPh = isOpenai ? '100.00' : isUsd ? '20.00' : '4000';
    var presets = C().planPresets(pool.poolId);
    var sources = C().sourceChoices(pool.poolId);
    var monthEnd = C().monthEndIso(QM.S.now);
    var plus31 = C().daysAheadIso(QM.S.now, 31);
    var isGuided = !pool.supportsWebSync;

    var quickChips = '';
    if (presets.length) {
      quickChips += '<div class="cp-chips">' +
        presets.map(function (item) {
          var active = String(draft.total || '').replace(/,/g, '') === item.total;
          return '<button type="button" class="cp-chip" data-cp-quick-total="' + U.esc(item.total) +
            '" data-pool-id="' + U.esc(pool.poolId) + '" aria-pressed="' + (active ? 'true' : 'false') + '">' +
            U.esc(item.label) + '</button>';
        }).join('') + '</div>' +
        '<p class="note">' + U.esc(t('cp.form.quickPlan')) + '</p>';
    }

    var expiryChips = '';
    if (isGuided) {
      expiryChips = '<div class="cp-chips">' +
        '<button type="button" class="cp-chip" data-cp-quick-expiry="' + U.esc(monthEnd) +
        '" data-pool-id="' + U.esc(pool.poolId) + '" aria-pressed="' + (draft.expiresOn === monthEnd ? 'true' : 'false') + '">' +
        U.esc(t('cp.form.monthEnd')) + ' (' + U.esc(monthEnd.slice(5)) + ')</button>' +
        (pool.poolId === 'trae-cn-credits'
          ? '<button type="button" class="cp-chip" data-cp-quick-expiry="' + U.esc(plus31) +
            '" data-pool-id="' + U.esc(pool.poolId) + '" aria-pressed="' + (draft.expiresOn === plus31 ? 'true' : 'false') + '">' +
            U.esc(t('cp.form.days31')) + ' (' + U.esc(plus31.slice(5)) + ')</button>'
          : '') +
        '</div>';
    }

    var lotsEditor = '';
    if (draft.lots && draft.lots.length) {
      lotsEditor = draft.lots.map(function (lot, idx) {
        var opts = sources.map(function (opt) {
          return '<option value="' + U.esc(opt[0]) + '"' + (opt[0] === lot.source ? ' selected' : '') + '>' +
            U.esc(opt[1]) + '</option>';
        }).join('');
        return '<div class="cp-lot-row" style="display:grid;grid-template-columns:1fr;gap:8px">' +
          '<div class="editor-grid">' +
          '<label class="editor-field"><span>' + U.esc(t('cp.form.lotSource')) + '</span>' +
          '<select class="input" data-cp-lot-field="source" data-cp-lot-idx="' + idx + '" data-pool-id="' + U.esc(pool.poolId) + '">' + opts + '</select></label>' +
          '<label class="editor-field"><span>' + U.esc(t('cp.form.lotRemaining')) + '</span>' +
          '<input class="input" type="text" inputmode="decimal" autocomplete="off" data-cp-lot-field="remaining" data-cp-lot-idx="' + idx +
          '" data-pool-id="' + U.esc(pool.poolId) + '" value="' + U.esc(lot.remaining) + '" placeholder="' + (pool.scale === 0 ? '500' : '10.00') + '"></label>' +
          '<label class="editor-field"><span>' + U.esc(t('cp.form.lotTotal')) + '</span>' +
          '<input class="input" type="text" inputmode="decimal" autocomplete="off" data-cp-lot-field="total" data-cp-lot-idx="' + idx +
          '" data-pool-id="' + U.esc(pool.poolId) + '" value="' + U.esc(lot.total) + '"></label>' +
          '<label class="editor-field"><span>' + U.esc(t('cp.form.lotExpiry')) + '</span>' +
          '<input class="input" type="date" data-cp-lot-field="expiresOn" data-cp-lot-idx="' + idx +
          '" data-pool-id="' + U.esc(pool.poolId) + '" value="' + U.esc(lot.expiresOn) + '"></label>' +
          '<label class="editor-field"><span>' + U.esc(t('cp.form.lotScope')) + '</span>' +
          '<input class="input" type="text" autocomplete="off" data-cp-lot-field="scope" data-cp-lot-idx="' + idx +
          '" data-pool-id="' + U.esc(pool.poolId) + '" value="' + U.esc(lot.scope) + '"></label>' +
          '</div>' +
          '<div class="cp-chips">' +
          '<button type="button" class="cp-chip" data-cp-lot-expiry="' + U.esc(monthEnd) + '" data-cp-lot-idx="' + idx +
          '" data-pool-id="' + U.esc(pool.poolId) + '">' + U.esc(t('cp.form.monthEnd')) + '</button>' +
          '<button type="button" class="btn btn-ghost btn-sm" data-cp-action="remove-lot" data-cp-lot-idx="' + idx +
          '" data-pool-id="' + U.esc(pool.poolId) + '">' + U.esc(t('cp.action.removeLot')) + '</button>' +
          '</div></div>';
      }).join('');
    }

    return '<form class="cp-form" data-cp-form="' + U.esc(pool.poolId) + '">' +
      (context === 'overview' ? regionSwitcherHtml(pool, context) : '') +
      quickChips +
      '<div class="editor-grid">' +
      '<label class="editor-field"><span>' + U.esc(remLabel) + '</span>' +
      '<input class="input" type="text" inputmode="decimal" autocomplete="off" data-cp-field="remaining" data-pool-id="' +
      U.esc(pool.poolId) + '" value="' + U.esc(draft.remaining) + '" placeholder="' + remPh + '"></label>' +
      '<label class="editor-field"><span>' + U.esc(totLabel) + '</span>' +
      '<input class="input" type="text" inputmode="decimal" autocomplete="off" data-cp-field="total" data-pool-id="' +
      U.esc(pool.poolId) + '" value="' + U.esc(draft.total) + '" placeholder="' + totPh + '"></label>' +
      (!draft.lots.length
        ? '<label class="editor-field"><span>' + U.esc(t('cp.form.expiresOn')) + '</span>' +
          '<input class="input" type="date" data-cp-field="expiresOn" data-pool-id="' + U.esc(pool.poolId) +
          '" value="' + U.esc(draft.expiresOn) + '"></label>'
        : '') +
      '</div>' +
      (!draft.lots.length ? expiryChips : '') +
      lotsEditor +
      (draft.error ? '<p class="editor-message" role="status" data-kind="error">' + U.esc(draft.error) + '</p>' : '') +
      '<div class="cp-actions">' +
      '<button type="submit" class="btn btn-primary btn-sm">' + U.esc(t('cp.action.saveRecord')) + '</button>' +
      '<button type="button" class="btn btn-sm" data-cp-action="add-lot" data-pool-id="' + U.esc(pool.poolId) + '">' +
      U.esc(t('cp.action.addLot')) + '</button>' +
      '<button type="button" class="btn btn-ghost btn-sm" data-cp-action="cancel-edit" data-pool-id="' + U.esc(pool.poolId) + '">' +
      U.esc(t('common.cancel')) + '</button>' +
      '</div></form>';
  }

  function overflowItem(action, poolId, label, danger) {
    return '<button type="button" class="cp-overflow-item' + (danger ? ' is-danger' : '') +
      '" role="menuitem" data-cp-action="' + U.esc(action) + '" data-pool-id="' + U.esc(poolId) + '">' +
      U.esc(label) + '</button>';
  }

  function poolActionsHtml(pool, draft, lotsOpen, context) {
    var hasRec = C().hasRecord(pool);
    var pid = pool.poolId;
    var menuOpen = QM.S.creditMenuOpen === pid;
    var popUpClass = context === 'overview' ? ' is-up' : '';
    var primary = '';
    var secondary = [];
    var danger = [];

    if (pool.supportsWebSync) {
      if (pool.pending) {
        /* 同步进行中：取消按钮必须保持可用（绝不可禁用！） */
        return '<div class="cp-actions">' +
          '<button type="button" class="btn btn-sm" data-cp-action="cancel" data-pool-id="' +
          U.esc(pid) + '">' + U.esc(t('cp.action.cancelSync')) + '</button>' +
          '<button type="button" class="btn btn-ghost btn-sm" data-cp-action="open" data-pool-id="' +
          U.esc(pid) + '">' + U.esc(t('cp.action.openOfficial')) + '</button>' +
          '</div>';
      }
      if (pool.syncStatus === 'auth_required') {
        primary = '<button type="button" class="btn btn-primary btn-sm" data-cp-action="signin" data-pool-id="' +
          U.esc(pid) + '">' + U.esc(t('cp.action.signInAgain')) + '</button>';
        if (pool.enabled) secondary.push(overflowItem('pause', pid, t('cp.action.stopSync')));
      } else if (pool.enabled) {
        primary = '<button type="button" class="btn btn-primary btn-sm" data-cp-action="sync" data-pool-id="' +
          U.esc(pid) + '">' + U.esc(t('cp.action.syncNow')) + '</button>';
        secondary.push(overflowItem('signin', pid, t('cp.action.signInAgain')));
        secondary.push(overflowItem('pause', pid, t('cp.action.stopSync')));
      } else {
        primary = '<button type="button" class="btn btn-primary btn-sm" data-cp-action="signin" data-pool-id="' +
          U.esc(pid) + '">' + U.esc(t('cp.action.signInSync')) + '</button>';
        if (pool.automatic) secondary.push(overflowItem('resume', pid, t('cp.action.resumeSync')));
      }
      if (!draft && !pool.enabled) {
        secondary.push(overflowItem('edit', pid, t('cp.action.record')));
      }
      secondary.push(overflowItem('open', pid, t('cp.action.openOfficial')));
      if (hasRec || (pool.lots && pool.lots.length)) {
        secondary.push(overflowItem('lots', pid,
          pool.lots.length ? t('cp.lots.toggle', { n: pool.lots.length }) : t('cp.lots.toggleEmpty')));
      }
      if (pool.enabled || hasRec || pool.syncStatus === 'auth_required') {
        danger.push(overflowItem('disconnect', pid, t('cp.action.disconnect'), true));
      }
    } else {
      var guidedUsd = String(pool.unit || '').toUpperCase() === 'USD';
      if (!draft) {
        primary = '<button type="button" class="btn btn-primary btn-sm" data-cp-action="edit" data-pool-id="' +
          U.esc(pid) + '">' + U.esc(t(guidedUsd ? 'cp.action.recordUsage' : 'cp.action.recordCredits')) + '</button>';
      }
      secondary.push(overflowItem('open', pid, t(guidedUsd ? 'cp.action.openUsagePage' : 'cp.action.openCreditsPage')));
      if (hasRec || (pool.lots && pool.lots.length)) {
        secondary.push(overflowItem('lots', pid,
          pool.lots.length ? t('cp.lots.toggle', { n: pool.lots.length }) : t('cp.lots.toggleEmpty')));
        danger.push(overflowItem('clear', pid, t('cp.action.clearRecord'), true));
      }
    }

    var eyeBtn = '<button type="button" class="btn btn-ghost btn-sm" data-cp-action="widget" data-pool-id="' +
      U.esc(pid) + '" aria-pressed="' + (pool.widget ? 'true' : 'false') + '" title="' +
      U.esc(pool.widget ? t('cp.action.hideWidget') : t('cp.action.showWidget')) + '">' +
      eyeSvg(pool.widget) + '</button>';

    var lotsQuick = (hasRec || (pool.lots && pool.lots.length))
      ? '<button type="button" class="btn btn-ghost btn-sm" data-cp-action="lots" data-pool-id="' +
        U.esc(pid) + '" aria-expanded="' + (lotsOpen ? 'true' : 'false') + '">' +
        U.esc(pool.lots.length ? t('cp.lots.toggle', { n: pool.lots.length }) : t('cp.lots.toggleEmpty')) +
        '</button>'
      : '';

    var overflowHtml = '';
    if (secondary.length || danger.length) {
      overflowHtml = '<span class="cp-overflow-wrap">' +
        '<button type="button" class="btn btn-ghost btn-sm" data-cp-more="' + U.esc(pid) + '"' +
        ' aria-haspopup="menu" aria-expanded="' + (menuOpen ? 'true' : 'false') + '"' +
        ' aria-label="' + U.esc(t('cp.action.more')) + '" title="' + U.esc(t('cp.action.more')) + '">···</button>' +
        '<div class="cp-overflow-pop' + popUpClass + (menuOpen ? ' is-open' : '') + '" role="menu">' +
        secondary.join('') +
        (secondary.length && danger.length ? '<div class="cp-overflow-sep" role="separator"></div>' : '') +
        danger.join('') +
        '</div></span>';
    }

    return '<div class="cp-actions">' + primary + lotsQuick +
      '<span class="spacer"></span>' + eyeBtn + overflowHtml + '</div>';
  }

  function renderPoolCard(pool, opts) {
    opts = opts || {};
    var zh = QM.isZh ? QM.isZh(QM.S.lang) : false;
    var accent = C().poolAccent(pool.provider || pool.poolId);
    var hasRec = C().hasRecord(pool);
    var draft = QM.S.poolDrafts[pool.poolId] || null;
    var lotsOpen = opts.defaultLotsOpen
      ? (QM.S.expandedPools[pool.poolId] !== false)
      : !!QM.S.expandedPools[pool.poolId];

    var rawAmt = hasRec
      ? ((zh ? pool.remainingTextZh : pool.remainingTextEn) ||
        (pool.remainingMinor != null ? C().formatMinor(pool.remainingMinor, pool.scale, pool.unit, QM.S.lang) : t('cp.remainingUnknown')))
      : '—';
    var amtState = !hasRec ? 'stale'
      : (pool.exhausted || pool.urgency === 'exhausted') ? 'exhausted'
      : pool.urgency === 'expired' ? 'expired'
      : pool.urgency === 'urgent' ? 'urgent'
      : pool.stale ? 'stale' : '';

    var cue = poolExpiryCue(pool);
    var showBar = pool.pct != null && isFinite(pool.pct);
    var urgencyAttr = (pool.urgency === 'soon' || pool.urgency === 'urgent' ||
      pool.urgency === 'expired' || pool.urgency === 'exhausted')
      ? ' data-urgency="' + U.esc(pool.urgency) + '"' : '';
    var syncAttr = pool.syncStatus === 'auth_required' ? ' data-sync="auth_required"' : '';

    return '<article class="cp-card" id="' + (opts.context === 'accounts' ? 'acc-cp-' : 'cp-card-') +
      U.esc(pool.poolId) + '"' + urgencyAttr + syncAttr + '>' +
      '<div class="cp-head">' +
      '<div class="cp-identity">' +
      '<span class="cp-dot" style="--cp-accent:' + U.esc(accent) + '" aria-hidden="true"></span>' +
      '<b>' + U.esc(C().poolTitle(pool)) + '</b>' +
      (pool.organization ? '<span class="cp-org" title="' + U.esc(pool.organization) + '">' + U.esc(pool.organization) + '</span>' : '') +
      (pool.custom ? '<span class="badge-custom">' + U.esc(t('credits.customBadge')) + '</span>' : '') +
      (pool.hasHarness ? '<span class="badge-harness">' + U.esc(t('credits.harnessBadge')) + '</span>' : '') +
      poolFreshnessPill(pool) +
      '</div>' +
      '<div class="cp-amount num"' + (amtState ? ' data-state="' + amtState + '"' : '') + '>' +
      (hasRec && pool.remainingMinor != null ? splitReadingHtml(rawAmt) : U.esc(rawAmt)) +
      '</div></div>' +
      (showBar
        ? '<div class="cp-meter" aria-hidden="true"><i style="--pct:' +
          U.clamp(pool.pct, 0, 100).toFixed(1) + ';--cp-accent:' + U.esc(accent) + '"></i></div>'
        : '') +
      '<div class="cp-expiry-row"><span>' + U.esc(cue.text) + '</span>' +
      (cue.pill ? '<span class="cp-pill" data-tone="' + U.esc(cue.pill.tone) + '">' + U.esc(cue.pill.text) + '</span>' : '') +
      '</div>' +
      (pool.pending ? '<p class="note">' + U.esc(t('cp.note.syncPending')) + '</p>' : '') +
      (!pool.pending && pool.error
        ? '<p class="editor-message" role="status" data-kind="warn">' + U.esc(pool.error) + '</p>'
        : '') +
      poolActionsHtml(pool, draft, lotsOpen, opts.context || 'overview') +
      (draft ? manualFormHtml(pool, draft, opts.context || 'overview') : '') +
      ((hasRec || (pool.lots && pool.lots.length)) ? lotTimelineHtml(pool, lotsOpen) : '') +
      '</article>';
  }

  function renderPoolDetail(pool) {
    if (!pool) return '';
    return '<div class="editor-form">' +
      '<div><h2>' + U.esc(C().poolTitle(pool)) + '</h2>' +
      '<p class="note">' + U.esc(t('cp.note.readonly')) + '</p></div>' +
      regionSwitcherHtml(pool, 'accounts') +
      (QM.S.synthetic ? '<p class="editor-message" data-kind="warn">' + U.esc(t('cp.note.demoLocked')) + '</p>' : '') +
      '<div class="cp-list">' +
      renderPoolCard(pool, { context: 'accounts', defaultLotsOpen: true }) +
      '</div></div>';
  }

  function submitManualPool(poolId) {
    var pool = C().poolById(poolId);
    var draft = QM.S.poolDrafts[poolId];
    if (!pool || !draft) return;
    draft.error = '';

    var remRaw = String(draft.remaining || '').trim();
    var totRaw = String(draft.total || '').trim();
    var remMinor = null;
    var totMinor = null;

    if (remRaw) {
      remMinor = C().parseMinor(remRaw, pool.scale);
      if (remMinor == null) { draft.error = t('cp.form.invalidAmount'); QM.render(); return; }
    }
    if (totRaw) {
      totMinor = C().parseMinor(totRaw, pool.scale);
      if (totMinor == null) { draft.error = t('cp.form.invalidAmount'); QM.render(); return; }
    }
    if (remMinor != null && totMinor != null && remMinor > totMinor) {
      draft.error = t('cp.form.remainingGtTotal');
      QM.render();
      return;
    }

    var lotsPayload = [];
    if (draft.lots && draft.lots.length) {
      for (var i = 0; i < draft.lots.length; i++) {
        var row = draft.lots[i];
        var lRemRaw = String(row.remaining || '').trim();
        var lTotRaw = String(row.total || '').trim();
        var lExp = String(row.expiresOn || '').trim();
        var lScope = String(row.scope || '').trim();
        if (!lRemRaw && !lTotRaw && !lExp && !lScope) continue;
        var lRem = C().parseMinor(lRemRaw, pool.scale);
        if (lRem == null) { draft.error = t('cp.form.invalidAmount'); QM.render(); return; }
        var lTot = null;
        if (lTotRaw) {
          lTot = C().parseMinor(lTotRaw, pool.scale);
          if (lTot == null) { draft.error = t('cp.form.invalidAmount'); QM.render(); return; }
          if (lRem > lTot) { draft.error = t('cp.form.remainingGtTotal'); QM.render(); return; }
        }
        if (lExp && !C().validIsoDate(lExp)) {
          draft.error = t('cp.form.invalidDate');
          QM.render();
          return;
        }
        var item = { remainingMinor: lRem };
        if (row.source) item.source = row.source;
        if (lScope) item.scope = lScope;
        if (lTot != null) item.totalMinor = lTot;
        if (lExp) item.expiresOn = lExp;
        lotsPayload.push(item);
      }
    } else if (draft.expiresOn && String(draft.expiresOn).trim()) {
      var exp = String(draft.expiresOn).trim();
      if (!C().validIsoDate(exp)) {
        draft.error = t('cp.form.invalidDate');
        QM.render();
        return;
      }
      if (remMinor != null) {
        var single = {
          remainingMinor: remMinor,
          source: draft.lotSource || defaultLotSource(pool.poolId),
          expiresOn: exp
        };
        if (totMinor != null) single.totalMinor = totMinor;
        lotsPayload.push(single);
      }
    }

    if (remMinor == null && !lotsPayload.length) {
      draft.error = t('cp.form.needValue');
      QM.render();
      return;
    }

    QM.api.saveManualCreditPool({
      poolId: pool.poolId,
      totalMinor: totMinor,
      remainingMinor: remMinor,
      lots: lotsPayload,
      clear: false
    }).then(function (ok) {
      if (!ok) {
        draft.error = QM.S.commandError || t('toast.failed');
        QM.render();
        return;
      }
      delete QM.S.poolDrafts[pool.poolId];
      if (lotsPayload.length) QM.S.expandedPools[pool.poolId] = true;
      QM.toast({ text: t('toast.saved'), ms: 2500 });
      QM.render();
    });
  }

  var docCreditMenuWired = false;

  function closeCreditMenuDom() {
    QM.S.creditMenuOpen = null;
    if (typeof document === 'undefined' || !document.querySelectorAll) return;
    var pops = document.querySelectorAll('.cp-overflow-pop.is-open');
    for (var i = 0; i < pops.length; i++) pops[i].classList.remove('is-open');
    var btns = document.querySelectorAll('[data-cp-more][aria-expanded="true"]');
    for (var j = 0; j < btns.length; j++) btns[j].setAttribute('aria-expanded', 'false');
  }

  function wirePoolEvents(root) {
    if (!docCreditMenuWired && typeof document !== 'undefined' && document.addEventListener) {
      docCreditMenuWired = true;
      document.addEventListener('click', function (event) {
        if (!QM.S.creditMenuOpen) return;
        var target = event && event.target;
        if (!target || !target.closest || !target.closest('.cp-overflow-wrap')) {
          closeCreditMenuDom();
        }
      }, true);
      document.addEventListener('keydown', function (event) {
        if (event && event.key === 'Escape' && QM.S.creditMenuOpen) closeCreditMenuDom();
      });
    }

    root.addEventListener('input', function (event) {
      var target = event.target;
      var poolId = target && target.getAttribute ? target.getAttribute('data-pool-id') : null;
      if (!poolId) return;
      var draft = QM.S.poolDrafts[poolId];
      if (!draft) return;
      var field = target.getAttribute('data-cp-field');
      if (field) {
        draft[field] = target.value;
        draft.error = '';
        return;
      }
      var lotField = target.getAttribute('data-cp-lot-field');
      if (lotField) {
        var idx = Number(target.getAttribute('data-cp-lot-idx'));
        if (draft.lots && draft.lots[idx]) {
          draft.lots[idx][lotField] = target.value;
          draft.error = '';
        }
      }
    });

    root.addEventListener('change', function (event) {
      var target = event.target;
      var poolId = target && target.getAttribute ? target.getAttribute('data-pool-id') : null;
      var lotField = target && target.getAttribute ? target.getAttribute('data-cp-lot-field') : null;
      if (!poolId || !lotField) return;
      var draft = QM.S.poolDrafts[poolId];
      var idx = Number(target.getAttribute('data-cp-lot-idx'));
      if (draft && draft.lots && draft.lots[idx]) {
        draft.lots[idx][lotField] = target.value;
      }
    });

    root.addEventListener('submit', function (event) {
      var form = event.target;
      if (!form || !form.matches || !form.matches('[data-cp-form]')) return;
      event.preventDefault();
      submitManualPool(form.getAttribute('data-cp-form'));
    });

    root.addEventListener('click', function (event) {
      var moreBtn = event.target.closest && event.target.closest('[data-cp-more]');
      if (moreBtn) {
        event.stopPropagation();
        if (QM.ctxMenu && QM.ctxMenu.close) QM.ctxMenu.close();
        var morePid = moreBtn.getAttribute('data-cp-more');
        QM.S.creditMenuOpen = QM.S.creditMenuOpen === morePid ? null : morePid;
        QM.render();
        return;
      }

      if (QM.S.creditMenuOpen && (!event.target.closest || !event.target.closest('.cp-overflow-wrap'))) {
        closeCreditMenuDom();
      }

      var quickAdd = event.target.closest && event.target.closest('[data-cp-quickadd]');
      if (quickAdd) {
        var addId = quickAdd.getAttribute('data-cp-quickadd');
        var addPool = C().poolById(addId);
        QM.S.pinnedPools[addId] = true;
        if (addPool && !addPool.supportsWebSync) {
          QM.S.poolDrafts[addId] = QM.S.poolDrafts[addId] || createDraft(addPool);
        }
        QM.render();
        return;
      }

      var regionBtn = event.target.closest && event.target.closest('[data-cp-region]');
      if (regionBtn) {
        var nextId = regionBtn.getAttribute('data-cp-region');
        var prevId = regionBtn.getAttribute('data-cp-from');
        var ctx = regionBtn.getAttribute('data-cp-ctx');
        if (nextId && nextId !== prevId) {
          var prevPool = C().poolById(prevId);
          var nextPool = C().poolById(nextId);
          if (QM.S.poolDrafts[prevId]) {
            var sameUnitScale = prevPool && nextPool &&
              String(prevPool.unit || '').toUpperCase() === String(nextPool.unit || '').toUpperCase() &&
              Number(prevPool.scale) === Number(nextPool.scale);
            QM.S.poolDrafts[nextId] = sameUnitScale
              ? QM.S.poolDrafts[prevId]
              : createDraft(nextPool);
            delete QM.S.poolDrafts[prevId];
          }
          if (QM.S.pinnedPools[prevId]) {
            QM.S.pinnedPools[nextId] = true;
            delete QM.S.pinnedPools[prevId];
          }
          if (ctx === 'accounts') QM.S.poolId = nextId;
          QM.render();
        }
        return;
      }

      var qTotal = event.target.closest && event.target.closest('[data-cp-quick-total]');
      if (qTotal) {
        var pid = qTotal.getAttribute('data-pool-id');
        var val = qTotal.getAttribute('data-cp-quick-total');
        var d = QM.S.poolDrafts[pid];
        if (d) {
          d.total = val;
          d.error = '';
          QM.render();
        }
        return;
      }

      var qExp = event.target.closest && event.target.closest('[data-cp-quick-expiry]');
      if (qExp) {
        var pid2 = qExp.getAttribute('data-pool-id');
        var dateVal = qExp.getAttribute('data-cp-quick-expiry');
        var d2 = QM.S.poolDrafts[pid2];
        if (d2) {
          d2.expiresOn = dateVal;
          d2.error = '';
          QM.render();
        }
        return;
      }

      var qLotExp = event.target.closest && event.target.closest('[data-cp-lot-expiry]');
      if (qLotExp) {
        var pid3 = qLotExp.getAttribute('data-pool-id');
        var idx3 = Number(qLotExp.getAttribute('data-cp-lot-idx'));
        var d3 = QM.S.poolDrafts[pid3];
        if (d3 && d3.lots && d3.lots[idx3]) {
          d3.lots[idx3].expiresOn = qLotExp.getAttribute('data-cp-lot-expiry');
          d3.error = '';
          QM.render();
        }
        return;
      }

      var actBtn = event.target.closest && event.target.closest('[data-cp-action]');
      if (!actBtn) return;
      var action = actBtn.getAttribute('data-cp-action');
      var poolId = actBtn.getAttribute('data-pool-id');
      var pool = C().poolById(poolId);
      if (!pool) return;
      QM.S.creditMenuOpen = null;

      if (action === 'lots') {
        var inAccounts = !!actBtn.closest('#account-panel');
        var currentlyOpen = inAccounts
          ? (QM.S.expandedPools[poolId] !== false)
          : !!QM.S.expandedPools[poolId];
        QM.S.expandedPools[poolId] = !currentlyOpen;
        QM.render();
        return;
      }
      if (action === 'edit') {
        QM.S.poolDrafts[poolId] = createDraft(pool);
        QM.render();
        return;
      }
      if (action === 'cancel-edit') {
        delete QM.S.poolDrafts[poolId];
        if (!C().hasRecord(pool) && !pool.enabled) delete QM.S.pinnedPools[poolId];
        QM.render();
        return;
      }
      if (action === 'add-lot') {
        var draft = QM.S.poolDrafts[poolId] || createDraft(pool);
        QM.S.poolDrafts[poolId] = draft;
        if (!draft.lots.length && (draft.remaining || draft.expiresOn)) {
          draft.lots.push({
            source: draft.lotSource || defaultLotSource(poolId),
            scope: '',
            remaining: draft.remaining || '',
            total: draft.total || '',
            expiresOn: draft.expiresOn || ''
          });
          draft.expiresOn = '';
        }
        draft.lots.push({
          source: C().familyOf(poolId) === 'workbuddy' ? 'checkin'
            : poolId === 'trae-ai-credits' ? 'plan_bonus'
            : poolId === 'trae-cn-credits' ? 'reward' : defaultLotSource(poolId),
          scope: '',
          remaining: '',
          total: '',
          expiresOn: ''
        });
        QM.render();
        return;
      }
      if (action === 'remove-lot') {
        var draftR = QM.S.poolDrafts[poolId];
        var idxR = Number(actBtn.getAttribute('data-cp-lot-idx'));
        if (draftR && draftR.lots) {
          draftR.lots.splice(idxR, 1);
          QM.render();
        }
        return;
      }
      if (action === 'open') {
        QM.api.openProviderHelp(pool.poolId).then(function (ok) {
          if (!ok) QM.toast({ text: QM.S.commandError || t('toast.failed'), kind: 'error' });
        });
        return;
      }
      if (action === 'sync' || action === 'signin') {
        QM.api.syncCreditPool(pool.poolId, action === 'signin').then(function (ok) {
          if (!ok) QM.toast({ text: QM.S.commandError || t('toast.failed'), kind: 'error' });
        });
        return;
      }
      if (action === 'cancel') {
        QM.api.cancelCreditPoolSync(pool.poolId).then(function (ok) {
          if (ok) QM.toast({ text: t('cp.toast.cancelled'), ms: 2500 });
          else QM.toast({ text: QM.S.commandError || t('toast.failed'), kind: 'error' });
        });
        return;
      }
      if (action === 'pause' || action === 'resume') {
        var nextEnabled = action === 'resume';
        QM.api.configureCreditPool(pool.poolId, nextEnabled, pool.widget).then(function (ok) {
          if (ok) {
            if (nextEnabled) delete QM.S.poolDrafts[pool.poolId];
            QM.toast({ text: t(nextEnabled ? 'cp.toast.resumed' : 'cp.toast.paused'), ms: 2500 });
          } else {
            QM.toast({ text: QM.S.commandError || t('toast.failed'), kind: 'error' });
          }
        });
        return;
      }
      if (action === 'widget') {
        QM.api.configureCreditPool(pool.poolId, pool.enabled, !pool.widget).then(function (ok) {
          if (!ok) QM.toast({ text: QM.S.commandError || t('toast.failed'), kind: 'error' });
        });
        return;
      }
      if (action === 'disconnect') {
        QM.confirm({
          title: t('cp.confirm.disconnectTitle'),
          text: t('cp.confirm.disconnectText', { name: C().poolTitle(pool) }),
          confirm: t('cp.confirm.disconnectYes'),
          cancel: t('common.cancel')
        }).then(function (confirmed) {
          if (!confirmed) return;
          QM.api.disconnectCreditPool(pool.poolId, true).then(function (ok) {
            if (!ok) {
              QM.toast({ text: QM.S.commandError || t('toast.failed'), kind: 'error' });
              return;
            }
            delete QM.S.poolDrafts[pool.poolId];
            delete QM.S.pinnedPools[pool.poolId];
            QM.toast({ text: t('cp.toast.disconnected'), ms: 3000 });
          });
        });
        return;
      }
      if (action === 'clear') {
        QM.confirm({
          title: t('cp.confirm.clearTitle'),
          text: t('cp.confirm.clearText', { name: C().poolTitle(pool) }),
          confirm: t('cp.confirm.clearYes'),
          cancel: t('common.cancel')
        }).then(function (confirmed) {
          if (!confirmed) return;
          QM.api.saveManualCreditPool({ poolId: pool.poolId, clear: true }).then(function (ok) {
            if (!ok) {
              QM.toast({ text: QM.S.commandError || t('toast.failed'), kind: 'error' });
              return;
            }
            delete QM.S.poolDrafts[pool.poolId];
            delete QM.S.pinnedPools[pool.poolId];
            QM.toast({ text: t('cp.toast.cleared'), ms: 3000 });
          });
        });
      }
    });
  }

  QM.creditPoolsUi = {
    renderCard: renderPoolCard,
    renderDetail: renderPoolDetail,
    createDraft: createDraft,
    wire: wirePoolEvents
  };

  /* ==========================================================================
   * C1 非对称三区情报带（无缝双面 Hero | 消耗监测雷达 | 余光速览托盘）
   * ========================================================================== */

  function cyclicalRows() {
    return QM.visibleItems().filter(function (row) {
      return !(row.scalar && !row.windows.length);
    });
  }

  function balanceRows() {
    return QM.visibleItems().filter(function (row) {
      return !!(row.scalar && !row.windows.length);
    });
  }

  function rowWorstPct(row) {
    var worst = null;
    (row.windows || []).forEach(function (w) {
      if (w.pct != null && isFinite(w.pct)) {
        if (worst == null || w.pct < worst) worst = w.pct;
      }
    });
    return worst;
  }

  function rowIsExhausted(row) {
    return (row.windows || []).some(function (w) {
      return w.state === 'exhausted' || (w.pct != null && isFinite(w.pct) && w.pct <= 0);
    });
  }

  function rowIsTight(row) {
    var s = QM.S.settings;
    var pct = rowWorstPct(row);
    if (rowIsExhausted(row)) return true;
    if (row.status && row.status !== 'healthy') return true;
    if (pct != null && pct <= Math.max(40, (s.watch || 30) + 10)) return true;
    return (row.windows || []).some(function (w) {
      return w.state === 'critical' || w.state === 'low' || w.state === 'limited' || w.state === 'auth';
    });
  }

  function rowIsReady(row) {
    if (rowIsExhausted(row)) return false;
    if (row.status && row.status !== 'healthy') return false;
    var pct = rowWorstPct(row);
    return pct != null && pct >= 60;
  }

  function pickBestAvailable(rows, blocker) {
    var avail = rows.filter(function (row) {
      if (rowIsExhausted(row)) return false;
      if (row.status === 'auth_expired' || row.status === 'adapter_error' || row.status === 'rate_limited') return false;
      return rowWorstPct(row) != null;
    });
    if (!avail.length) return blocker || rows[0] || null;
    /* 优先选择双窗充裕（健康）的账号；健康账号间若重置临近则优先消耗，否则按剩余比例更高排序。 */
    var sorted = avail.slice().sort(function (a, b) {
      var ha = (!a.status || a.status === 'healthy') ? 1 : 0;
      var hb = (!b.status || b.status === 'healthy') ? 1 : 0;
      if (ha !== hb) return hb - ha;
      var pa = rowWorstPct(a) || 0;
      var pb = rowWorstPct(b) || 0;
      var ra = pa >= 60 ? 1 : 0;
      var rb = pb >= 60 ? 1 : 0;
      if (ra !== rb) return rb - ra;
      if (ra === 1 && rb === 1) {
        var rma = a.binding && a.binding.resetMin != null ? a.binding.resetMin : 999999;
        var rmb = b.binding && b.binding.resetMin != null ? b.binding.resetMin : 999999;
        if (Math.abs(rma - rmb) > 60) return rma - rmb;
      }
      return pb - pa;
    });
    var diff = sorted.filter(function (r) { return !blocker || r.id !== blocker.id; })[0];
    return diff || sorted[0];
  }

  function pickFastestBurn(rows) {
    var burning = rows.filter(function (row) {
      var w = row.binding;
      return !rowIsExhausted(row) && w && w.rate != null && w.rate > 0;
    });
    if (!burning.length) return null;
    burning.sort(function (a, b) { return b.binding.rate - a.binding.rate; });
    return burning[0];
  }

  function alertCreditPool() {
    var candidates = C().pools().filter(function (pool) {
      if (!C().isActivePool(pool)) return false;
      return pool.syncStatus === 'auth_required' ||
        pool.urgency === 'urgent' || pool.urgency === 'expired' || pool.urgency === 'soon';
    });
    if (!candidates.length) return null;
    var rank = function (p) {
      if (p.syncStatus === 'auth_required') return 0;
      if (p.urgency === 'expired') return 1;
      if (p.urgency === 'urgent') return 2;
      return 3;
    };
    candidates.sort(function (a, b) {
      var d = rank(a) - rank(b);
      if (d !== 0) return d;
      var da = a.nearestExpiry && a.nearestExpiry.daysLeft != null ? a.nearestExpiry.daysLeft : 9999;
      var db = b.nearestExpiry && b.nearestExpiry.daysLeft != null ? b.nearestExpiry.daysLeft : 9999;
      return da - db;
    });
    return candidates[0];
  }

  function c1HeroHtml(rows, cpAlert) {
    var withBinding = rows.filter(function (r) { return !!r.binding; });
    if (!withBinding.length && !cpAlert) return '';
    if (!withBinding.length && cpAlert) {
      var zh0 = QM.isZh ? QM.isZh(QM.S.lang) : false;
      var auth0 = cpAlert.syncStatus === 'auth_required';
      var amt0 = (zh0 ? cpAlert.remainingTextZh : cpAlert.remainingTextEn) ||
        (cpAlert.remainingMinor != null ? C().formatMinor(cpAlert.remainingMinor, cpAlert.scale, cpAlert.unit, QM.S.lang) : '—');
      return '<div class="c1-hero" data-focus-pool="' + U.esc(cpAlert.poolId) + '">' +
        '<div class="c1-hero-plane c1-hero-crit' + (auth0 ? ' is-warn' : '') + '" data-cp-focus="' + (auth0 ? 'signin' : 'inspect') + '" data-pool-id="' + U.esc(cpAlert.poolId) + '">' +
        '<div class="c1-hero-top"><span class="c1-hero-kicker" data-tone="' + (auth0 ? 'low' : 'critical') + '"><i></i>' +
        U.esc(t(auth0 ? 'focus.creditAuth' : 'focus.creditExpiry')) + '</span></div>' +
        '<div class="c1-hero-mid"><div class="c1-hero-name"><b>' + U.esc(C().poolTitle(cpAlert)) + '</b><span>' +
        U.esc(poolExpiryCue(cpAlert).text) + '</span></div>' +
        '<div class="c1-hero-num num" data-tone="' + (auth0 ? 'low' : 'critical') + '">' + splitReadingHtml(amt0) + '</div></div>' +
        '<div class="c1-hero-foot"><button type="button" class="btn btn-sm' + (auth0 ? ' btn-primary' : '') +
        '" data-cp-focus="' + (auth0 ? 'signin' : 'inspect') + '" data-pool-id="' + U.esc(cpAlert.poolId) + '">' +
        U.esc(t(auth0 ? 'focus.creditSignin' : 'focus.creditInspect')) + '</button></div></div>' +
        '<div class="c1-hero-plane c1-hero-ok"><div class="c1-hero-top"><span class="c1-hero-kicker" data-tone="ok"><i></i>' +
        U.esc(t('c1.bestChoice')) + '</span></div><p class="note">' + U.esc(t('ledger.empty')) + '</p>' +
        '<div class="c1-hero-foot"><button type="button" class="btn btn-primary btn-sm" data-goto-accounts="1">' +
        U.esc(t('ledger.emptyAction')) + '</button></div></div></div>';
    }

    var blocker = withBinding.slice().sort(function (a, b) { return a.risk - b.risk; })[0];
    var bw = blocker.binding;
    var best = pickBestAvailable(withBinding, blocker);
    var bestW = best && best.binding;

    var bExhausted = bw.state === 'exhausted' || bw.state === 'critical';
    var bWarn = !bExhausted && (bw.state === 'low' || bw.state === 'limited' || bw.state === 'auth' || bw.state === 'stale');
    var bTone = bExhausted ? 'critical' : bWarn ? 'low' : 'ok';
    var bKicker = bExhausted ? t('c1.blocker') : bWarn ? t('c1.tightest') : t('c1.allHealthy');
    var bMod = bExhausted ? '' : bWarn ? ' is-warn' : ' is-calm';
    var bVal = bw.remainingText || (bw.pct == null ? '—' : F.percentText(bw.pct) + '%');
    var bStatus = bw.state === 'exhausted' ? t('state.exhausted')
      : bw.state === 'critical' ? t('state.critical')
      : bw.state === 'low' ? t('state.low')
      : t('state.ok');

    var rightPlane = '';
    if (withBinding.length === 1 && cpAlert) {
      /* 单一订阅项且存在临期 / 需登录积分池时，右半平面直接配对提醒积分池，绝不留空！ */
      var zhP = QM.isZh ? QM.isZh(QM.S.lang) : false;
      var authP = cpAlert.syncStatus === 'auth_required';
      var amtP = (zhP ? cpAlert.remainingTextZh : cpAlert.remainingTextEn) ||
        (cpAlert.remainingMinor != null ? C().formatMinor(cpAlert.remainingMinor, cpAlert.scale, cpAlert.unit, QM.S.lang) : '—');
      rightPlane = '<div class="c1-hero-plane c1-hero-ok" data-focus-pool="' + U.esc(cpAlert.poolId) + '">' +
        '<div class="c1-hero-top">' +
        '<span class="c1-hero-kicker" data-tone="' + (authP ? 'low' : 'critical') + '"><i></i>' +
        U.esc(t(authP ? 'focus.creditAuth' : 'focus.creditExpiry')) + '</span>' +
        '<span class="num" style="font-weight:700;color:var(--' + (authP ? 'low' : 'critical') + ')">' + U.esc(amtP) + '</span>' +
        '</div>' +
        '<div class="c1-hero-mid"><div class="c1-hero-name"><b>' + U.esc(C().poolTitle(cpAlert)) + '</b>' +
        '<span>' + U.esc(poolExpiryCue(cpAlert).text) + '</span></div></div>' +
        '<div class="c1-hero-foot">' +
        '<button type="button" class="btn btn-sm' + (authP ? ' btn-primary' : '') +
        '" data-cp-focus="' + (authP ? 'signin' : 'inspect') + '" data-pool-id="' + U.esc(cpAlert.poolId) + '">' +
        U.esc(t(authP ? 'focus.creditSignin' : 'focus.creditInspect')) + '</button>' +
        '</div></div>';
    } else if (best && bestW) {
      var bestVal = bestW.remainingText || (bestW.pct == null ? '—' : F.percentText(bestW.pct) + '%');
      var bestSoon = bestW.resetMin != null && bestW.resetMin <= 360;
      var bestSub = t(bestSoon ? 'c1.bestSubSoon' : 'c1.bestSubReady');
      var bPts = (blocker.series[bw.key] && blocker.series[bw.key].pts) || [];
      var okPts = (best.series[bestW.key] && best.series[bestW.key].pts) || [];
      var compareSpark = QM.chart.spark(bPts, bExhausted ? 'var(--critical)' : rowColor(blocker), 176, 30, {
        area: false, dot: true, comparePts: okPts, compareColor: 'var(--ok)'
      });
      rightPlane = '<div class="c1-hero-plane c1-hero-ok" data-ctx-row="' + U.esc(best.id) + '">' +
        '<div class="c1-hero-top">' +
        '<span class="c1-hero-kicker" data-tone="ok"><i></i>' + U.esc(t('c1.bestChoice')) + '</span>' +
        '<span class="num" style="font-weight:700;color:var(--ok)">' + U.esc(bestVal) + '</span>' +
        '</div>' +
        '<div class="c1-hero-mid"><div class="c1-hero-name" data-c1-locate="' + U.esc(best.id) + '" style="cursor:pointer">' +
        '<b>' + U.esc(best.label) + '</b><span>' + U.esc(bestSub) + '</span></div></div>' +
        '<div class="c1-hero-spark">' + compareSpark + '</div>' +
        '<div class="c1-hero-foot">' +
        '<button type="button" class="btn btn-primary btn-sm" data-c1-locate="' + U.esc(best.id) + '">' +
        U.esc(t('c1.locateRow')) + '</button>' +
        '<span class="num">' + U.esc(bestW.resetText ? '↻ ' + bestW.resetText : '') + '</span>' +
        '</div></div>';
    }

    return '<div class="c1-hero">' +
      '<div class="c1-hero-plane c1-hero-crit' + bMod + '" data-c1-locate="' + U.esc(blocker.id) + '" data-ctx-row="' + U.esc(blocker.id) + '">' +
      '<div class="c1-hero-top">' +
      '<span class="c1-hero-kicker" data-tone="' + bTone + '"><i></i>' + U.esc(bKicker) + '</span>' +
      '<span class="chip num">' + U.esc(bw.label || bw.key) + '</span>' +
      '</div>' +
      '<div class="c1-hero-mid">' +
      '<div class="c1-hero-name"><b>' + U.esc(blocker.label) + '</b><span>' + U.esc(providerName(blocker.accountId)) + '</span></div>' +
      '<div class="c1-hero-num num" data-tone="' + bTone + '">' + splitReadingHtml(bVal) + '</div>' +
      '</div>' +
      QM.meter.html({ pct: bw.pct, state: bw.state, tier: bw.tier, key: 'hero:' + bw.rateKey, color: rowColor(blocker) }) +
      '<div class="c1-hero-foot">' +
      '<span>' + U.esc(bStatus) + '</span>' +
      '<span class="num">' + U.esc(bw.resetText ? '↻ ' + bw.resetText : t('state.unknownReset')) + '</span>' +
      '</div></div>' +
      rightPlane +
      '</div>';
  }

  function c1WatchHtml(rows) {
    var watcher = pickFastestBurn(rows);
    if (!watcher) {
      var next = rows.filter(function (r) { return r.binding && r.binding.resetText; })
        .sort(function (a, b) { return (a.binding.resetMin || 999999) - (b.binding.resetMin || 999999); })[0];
      return '<div class="c1-watch is-calm">' +
        '<div class="c1-hero-top"><span class="c1-hero-kicker" data-tone="ok"><i></i>' +
        U.esc(t('c1.watchTitle')) + '</span><span class="chip chip-ok">' + U.esc(t('focus.calm')) + '</span></div>' +
        '<div class="c1-hero-mid"><div class="c1-hero-name"><b>' + U.esc(t('c1.watchCalm')) + '</b>' +
        '<span>' + U.esc(next ? U.fill(t('focus.nextReset'), { a: next.label, w: next.binding.key, t: next.binding.resetText }) : '') + '</span></div></div>' +
        '<div class="c1-hero-foot"><span>' + U.esc(t('focus.tier.rest')) + '</span></div></div>';
    }
    var w = watcher.binding;
    var color = rowColor(watcher);
    var focused = QM.S.expanded === watcher.id;
    var val = w.remainingText || (w.pct == null ? '—' : F.percentText(w.pct) + '%');
    var pts = (watcher.series[w.key] && watcher.series[w.key].pts) || [];
    var spark = QM.chart.spark(pts, color, 204, 38, { area: true, dot: true, threshold: QM.S.settings.watch });
    var eta = (w.predictMin != null && w.resetMin != null && w.predictMin < w.resetMin)
      ? ('≈' + F.span(w.predictMin * 60000) + ' · ' + t('ledger.forecastEarly'))
      : tierLabel(w.tier);

    return '<div class="c1-watch' + (focused ? ' is-focused' : '') + '" data-c1-locate="' + U.esc(watcher.id) +
      '" data-ctx-row="' + U.esc(watcher.id) + '" style="--card-accent:' + U.esc(color) + '">' +
      '<div class="c1-hero-top">' +
      '<span class="c1-hero-kicker" data-tone="low"><i></i>' + U.esc(t('c1.watchTitle')) + '</span>' +
      '<span class="chip chip-low num">' + U.esc(w.rateText) + '</span>' +
      '</div>' +
      '<div class="c1-hero-mid">' +
      '<div class="c1-hero-name"><b>' + U.esc(watcher.label) + ' · ' + U.esc(w.label || w.key) + '</b>' +
      '<span>' + U.esc(providerName(watcher.accountId)) + '</span></div>' +
      '<div class="c1-watch-num num">' + splitReadingHtml(val) + '</div>' +
      '</div>' +
      '<div class="c1-watch-spark">' + spark + '</div>' +
      '<div class="c1-hero-foot">' +
      '<span>' + U.esc(eta) + '</span>' +
      '<span class="num">' + U.esc(w.resetText ? '↻ ' + w.resetText : '') + '</span>' +
      '</div></div>';
  }

  function c1GlanceHtml(rows, pools, balances) {
    var zh = QM.isZh ? QM.isZh(QM.S.lang) : false;
    var tiles = [];

    /* 1. 活跃积分池（优先展示临期 / 需登录） */
    pools.forEach(function (pool) {
      var amt = C().hasRecord(pool)
        ? ((zh ? pool.remainingTextZh : pool.remainingTextEn) ||
          (pool.remainingMinor != null ? C().formatMinor(pool.remainingMinor, pool.scale, pool.unit, QM.S.lang) : '—'))
        : '—';
      var tone = (pool.syncStatus === 'auth_required' || pool.urgency === 'urgent' || pool.urgency === 'expired' || pool.exhausted)
        ? 'var(--critical)'
        : pool.urgency === 'soon' ? 'var(--low)' : 'var(--ink)';
      tiles.push({
        kind: 'pool',
        id: pool.poolId,
        focusPoolAttr: (pool.syncStatus === 'auth_required' || pool.urgency === 'urgent' || pool.urgency === 'soon') ? pool.poolId : null,
        accent: C().poolAccent(pool.provider || pool.poolId),
        tag: pool.custom ? t('credits.customBadge') : t('acc.creditPoolBadge'),
        title: C().poolTitle(pool),
        val: amt,
        valColor: tone,
        sub: poolExpiryCue(pool).text
      });
    });

    /* 2. 订阅账号余光速览（含 1m 月度窗或即将重置窗口） */
    rows.forEach(function (row) {
      var w = row.binding;
      if (!w) return;
      var val = w.remainingText || (w.pct == null ? '—' : F.percentText(w.pct) + '%');
      var valCol = (w.state === 'exhausted' || w.state === 'critical') ? 'var(--critical)'
        : w.state === 'low' ? 'var(--low)' : 'var(--ink)';
      tiles.push({
        kind: 'row',
        id: row.id,
        accent: rowColor(row),
        tag: (w.label || w.key) + (row.hasMonthly ? ' · 1m' : ''),
        title: row.short || row.label,
        val: val,
        valColor: valCol,
        sub: w.resetText ? '↻ ' + w.resetText : providerName(row.accountId)
      });
    });

    /* 3. 账户现金余额（如 DeepSeek） */
    balances.forEach(function (row) {
      var text = row.scalar.text || F.money(row.scalar) || '—';
      tiles.push({
        kind: 'balance',
        id: row.id,
        accent: rowColor(row),
        tag: t('ledger.balance'),
        title: row.short || row.label,
        val: text,
        valColor: 'var(--ink)',
        sub: providerName(row.accountId)
      });
    });

    var tilesHtml = tiles.map(function (tile) {
      var active = tile.kind === 'row' && QM.S.expanded === tile.id;
      var attrs = tile.kind === 'pool'
        ? 'data-cp-focus="inspect" data-pool-id="' + U.esc(tile.id) + '"' +
          (tile.focusPoolAttr ? ' data-focus-pool="' + U.esc(tile.focusPoolAttr) + '"' : '')
        : tile.kind === 'row'
        ? 'data-c1-locate="' + U.esc(tile.id) + '" data-ctx-row="' + U.esc(tile.id) + '"'
        : 'data-goto-account="' + U.esc(tile.id) + '"';
      return '<div class="c1-whisper-tile' + (active ? ' is-active' : '') + '" ' + attrs +
        ' style="--card-accent:' + U.esc(tile.accent) + '">' +
        '<div class="c1-whisper-tag"><span class="c1-whisper-dot" aria-hidden="true"></span><span>' + U.esc(tile.tag) + '</span></div>' +
        '<div class="c1-whisper-main"><b>' + U.esc(tile.title) + '</b>' +
        '<span class="c1-whisper-val num" style="color:' + U.esc(tile.valColor) + '">' + U.esc(tile.val) + '</span></div>' +
        '<div class="c1-whisper-sub">' + U.esc(tile.sub) + '</div></div>';
    }).join('');

    return '<div class="c1-glance-tray">' +
      '<div class="c1-glance-head"><b>' + U.esc(t('c1.glanceTitle')) + '</b><span class="num">' + tiles.length + '</span></div>' +
      '<div class="deck-wrap" data-fade-left="false" data-fade-right="' + (tiles.length > 2 ? 'true' : 'false') + '">' +
      '<div class="deck-fade-l" aria-hidden="true"></div>' +
      '<div class="c1-glance-rail deck-scroll" id="c1-glance-rail">' +
      (tilesHtml || '<p class="note">' + U.esc(t('ledger.empty')) + '</p>') +
      '</div>' +
      '<div class="deck-fade-r" aria-hidden="true"></div>' +
      '</div></div>';
  }

  /* ==========================================================================
   * 额度账本（可搜索 / 筛选 + 独立滚动 + 右键快捷菜单）
   * ========================================================================== */

  var COLUMNS = ['5h', '1w', '1m'];

  function filterLedgerRows(rows) {
    var mode = QM.S.overviewFilter || 'all';
    var q = String(QM.S.overviewSearch || '').trim().toLowerCase();
    return rows.filter(function (row) {
      if (mode === 'tight' && !rowIsTight(row)) return false;
      if (mode === 'ready' && !rowIsReady(row)) return false;
      if (q) {
        var entry = accountEntryFor(row.accountId);
        var prov = entry ? C().providerDisplay(entry.account.provider) : { name: '', code: '' };
        var hay = [row.label, row.short, row.accountId, prov.name, prov.code].filter(Boolean).join(' ').toLowerCase();
        if (hay.indexOf(q) < 0) return false;
      }
      return true;
    });
  }

  function ledgerFilterCounts(rows) {
    var q = String(QM.S.overviewSearch || '').trim().toLowerCase();
    var searched = q ? rows.filter(function (row) {
      var entry = accountEntryFor(row.accountId);
      var prov = entry ? C().providerDisplay(entry.account.provider) : { name: '', code: '' };
      var hay = [row.label, row.short, row.accountId, prov.name, prov.code].filter(Boolean).join(' ').toLowerCase();
      return hay.indexOf(q) >= 0;
    }) : rows;
    var tight = 0, ready = 0;
    searched.forEach(function (r) {
      if (rowIsTight(r)) tight++;
      if (rowIsReady(r)) ready++;
    });
    return { all: searched.length, tight: tight, ready: ready };
  }

  function emptyCell() { return '<div class="wcell" aria-hidden="true"></div>'; }

  function cellFor(row, key) {
    var w = row.windows.filter(function (x) { return x.key === key; })[0];
    return w ? QM.meter.cell(w) : emptyCell();
  }

  function rowHtml(row) {
    var S = QM.S;
    var expanded = S.expanded === row.id;
    var color = rowColor(row);
    var cells = cellFor(row, COLUMNS[0]) + cellFor(row, COLUMNS[1]) +
      (S.monthly ? cellFor(row, COLUMNS[2]) : emptyCell());

    var binding = row.binding;
    var rateHtml = '<div class="ledger-rate">' +
      '<div class="rate-label num" data-tier="' + U.esc(binding ? binding.tier : 'rest') + '">' +
      U.esc(binding && binding.rate != null ? binding.rateText : '—') + '</div>' +
      QM.chart.spark(binding && row.series[binding.key] ? row.series[binding.key].pts : [], color) +
      '</div>';

    var head = '<div class="ledger-row' + (expanded ? ' is-focused' : '') + '" role="button" tabindex="0"' +
      ' data-row="' + U.esc(row.id) + '" data-ctx-row="' + U.esc(row.id) + '"' +
      ' aria-expanded="' + (expanded ? 'true' : 'false') + '"' +
      ' aria-label="' + U.esc(row.label) + '">' +
      '<span class="ledger-spine" style="--acct:' + U.esc(color) + '"></span>' +
      '<div class="ledger-name"><b>' + U.esc(row.label) + '</b>' +
      '<span>' + U.esc(row.kind === 'group' ? t('ledger.group') : row.reason || providerName(row.accountId)) + '</span></div>' +
      cells + rateHtml +
      '<span class="ledger-chev" aria-hidden="true">›</span></div>';

    return head + (expanded ? detailHtml(row) : '');
  }

  function fact(label, value, tone) {
    return '<div class="fact"><span>' + U.esc(label) + '</span><b' +
      (tone ? ' data-tone="' + U.esc(tone) + '"' : '') + '>' + U.esc(value) + '</b></div>';
  }

  function detailHtml(row) {
    var S = QM.S;
    var w = row.binding;
    var color = rowColor(row);
    var facts = '';
    if (w) {
      facts += fact(t('ledger.value'), w.remainingText || (w.pct == null ? '—' : F.percentText(w.pct) + '%'),
        w.state === 'critical' || w.state === 'exhausted' ? 'critical' : w.state === 'low' ? 'low' : null);
      facts += fact(t('ledger.reset'), w.resetText ? '↻' + w.resetText : t('common.unknown'),
        w.resetText ? null : 'muted');
      facts += fact(t('ledger.resetAbs'), w.resetAbs || t('common.unknown'), w.resetAbs ? null : 'muted');
      facts += fact(t('ledger.rateTier'),
        (w.rate != null ? w.rateText : t('common.unknown')) + ' · ' + tierLabel(w.tier),
        w.tier === 'extreme' ? 'critical' : w.tier === 'fast' ? 'low' : null);
      var forecast;
      if (w.predictMin == null) forecast = t('ledger.forecastNone');
      else {
        forecast = '≈' + F.span(w.predictMin * 60000) + ' · ' +
          (w.resetMin != null && w.predictMin < w.resetMin ? t('ledger.forecastEarly') : t('ledger.forecastLate'));
      }
      facts += fact(t('ledger.forecast'), forecast);
    }
    var observed = row.observedAt ? Date.parse(row.observedAt) : null;
    facts += fact(t('ledger.sampledAt'), observed ? F.clock(observed) : t('common.unknown'),
      observed ? null : 'muted');
    facts += fact(t('ledger.source'), providerName(row.accountId));
    var cache = row.status === 'stale_cache'
      ? (w && w.state === 'cached' ? t('ledger.cacheFresh') : t('ledger.cacheStale'))
      : t('ledger.cacheNone');
    facts += fact(t('ledger.cache'), cache);

    var chartId = 'detail-chart-' + U.uid('x');
    pendingCharts.push({
      id: chartId,
      opts: {
        series: row.windows.map(function (win) {
          return {
            id: row.id + ':' + win.key,
            accountId: row.accountId,
            label: win.label || win.key,
            color: color,
            pts: (row.series[win.key] && row.series[win.key].pts) || [],
            forecast: (row.series[win.key] && row.series[win.key].forecast) || null,
            exhaustAt: (row.series[win.key] && row.series[win.key].exhaustAt) || null
          };
        }),
        now: S.now,
        threshold: S.settings.watch,
        height: 168,
        emptyText: t('trend.noHistory')
      }
    });

    var soloed = QM.isTrendSolo && QM.isTrendSolo(row.id);
    return '<div class="detail-wrap is-open"><div class="detail-inner"><div class="detail">' +
      '<div><h4>' + U.esc(t('ledger.facts')) + '</h4><div class="facts">' + facts + '</div>' +
      '<div class="detail-actions">' +
      '<button type="button" class="btn btn-sm" data-solo-trend="' + U.esc(row.id) + '">' +
      U.esc(t(soloed ? 'ctx.restoreTrend' : 'ctx.soloTrend')) + '</button>' +
      '<button type="button" class="btn btn-sm" data-display-toggle="' + U.esc(row.id) + '">' +
      U.esc(row.widget ? t('ledger.hideInWidget') : t('ledger.showInWidget')) + '</button>' +
      '<button type="button" class="btn btn-sm" data-goto-account="' + U.esc(row.accountId) + '">' +
      U.esc(t('ledger.gotoAccount')) + '</button>' +
      '</div></div>' +
      '<div><h4>' + U.esc(t('ledger.trend')) + '</h4><div id="' + chartId + '"></div></div>' +
      '</div></div></div>';
  }

  function ledgerBodyHtml() {
    var S = QM.S;
    var allRows = cyclicalRows();
    if (!allRows.length) {
      var hasOthers = balanceRows().length > 0 || C().pools().some(C().isActivePool);
      return '<div class="empty"><b>' + U.esc(hasOthers
        ? QM.tr('暂无周期性订阅额度', 'No cyclical subscription quotas yet')
        : t('ledger.empty')) + '</b>' +
        (hasOthers ? '<p class="note">' + U.esc(QM.tr(
          '账户余额与积分池已归入右侧「积分池与余额」卡片。',
          'Account balances and credit pools are grouped in Credit pools & balances on the right.')) + '</p>' : '') +
        '<button type="button" class="btn btn-primary" data-goto-accounts="1">' +
        U.esc(t('ledger.emptyAction')) + '</button></div>';
    }
    var filtered = filterLedgerRows(allRows);
    if (!filtered.length) {
      return '<div class="accounts-empty">' + U.esc(t('accounts.noMatch')) + '</div>';
    }
    var head = '<div class="ledger-head" role="row">' +
      '<span></span><span>' + U.esc(t('ledger.account')) + '</span>' +
      '<span>5h</span><span>1w</span>' +
      (S.monthly ? '<span>1m</span>' : '<span></span>') +
      '<span>' + U.esc(t('ledger.rate')) + '</span><span></span></div>';
    return '<div class="ledger" data-monthly="' + (S.monthly ? 'on' : 'off') + '">' + head +
      filtered.map(rowHtml).join('') + '</div>';
  }

  /* ==========================================================================
   * 彩色自适应趋势卡（右侧顶部）
   * ========================================================================== */

  function trendConfig() {
    var S = QM.S;
    var keys = ['5h', '1w'];
    var rows = cyclicalRows();
    var available = keys.filter(function (key) {
      return rows.some(function (row) {
        return row.windows.some(function (w) { return w.key === key; });
      });
    });
    if (available.indexOf(S.trendWindow) < 0) S.trendWindow = available[0] || '5h';

    var series = rows.filter(function (row) {
      return row.windows.some(function (w) { return w.key === S.trendWindow; });
    }).map(function (row) {
      var src = row.series[S.trendWindow] || {};
      var entry = accountEntryFor(row.accountId);
      return {
        id: row.id,
        accountId: row.accountId,
        provider: entry ? entry.account.provider : '',
        label: row.short || row.label,
        color: rowColor(row),
        pts: src.pts || [],
        forecast: src.forecast || null,
        exhaustAt: src.exhaustAt || null
      };
    });

    return {
      available: available,
      opts: {
        series: series,
        now: S.now,
        threshold: S.settings.watch,
        height: 204,
        zoom: S.trendZoom || 'auto',
        showZoom: true,
        focusedId: S.expanded || S.focusId || null,
        onZoom: function (z) { S.trendZoom = z; },
        emptyText: t('trend.empty')
      }
    };
  }

  function trendHtml() {
    var S = QM.S;
    var cfg = trendConfig();
    var seg = '<div class="seg" role="group" aria-label="' + U.esc(t('trend.window')) + '">' +
      cfg.available.map(function (key) {
        return '<button type="button" data-trend-window="' + key + '" aria-pressed="' +
          (S.trendWindow === key ? 'true' : 'false') + '">' + key + '</button>';
      }).join('') + '</div>';

    var chartId = 'trend-chart';
    pendingCharts.push({ id: chartId, opts: cfg.opts });

    return '<div class="card-head"><h2 class="card-title">' + U.esc(t('trend.title')) + '</h2>' +
      '<span class="spacer"></span>' + seg + '</div>' +
      '<div id="' + chartId + '"></div>';
  }

  /* ==========================================================================
   * 统一「积分池与余额」卡片（右侧，位于趋势下方）
   * ========================================================================== */

  function overviewPools() {
    return C().pools().filter(C().isActivePool);
  }

  function quickAddPools(active) {
    if (QM.S.synthetic) return [];
    var seen = Object.create(null);
    active.forEach(function (p) { seen[C().familyOf(p)] = true; });
    var out = [];
    if (!seen['openai-credits']) out.push({ poolId: 'openai-credits', label: 'OpenAI API' });
    if (!seen.workbuddy) out.push({ poolId: C().defaultWorkbuddyPoolId(), label: 'WorkBuddy' });
    if (!seen.trae) out.push({ poolId: C().defaultTraePoolId(), label: 'Trae' });
    return out;
  }

  function creditPoolsCardHtml() {
    var active = overviewPools();
    var addable = quickAddPools(active);
    var balances = balanceRows();

    var poolsBody = active.length
      ? '<div class="cp-list">' + active.map(function (p) {
        return renderPoolCard(p, { context: 'overview', defaultLotsOpen: false });
      }).join('') + '</div>'
      : '<p class="note">' + U.esc(t('cp.empty')) + '</p>';

    var addHtml = addable.length
      ? '<div class="cp-add-row">' +
        '<span class="note">' + U.esc(t('cp.addPool')) + '</span>' +
        addable.map(function (item) {
          return '<button type="button" class="cp-chip" data-cp-quickadd="' + U.esc(item.poolId) + '">＋ ' +
            U.esc(item.label) + '</button>';
        }).join('') + '</div>'
      : '';

    var balancesHtml = '';
    if (balances.length) {
      var rowsHtml = balances.map(function (row) {
        var text = row.scalar.text || F.money(row.scalar) || '—';
        var changed = lastBalance[row.id] != null && lastBalance[row.id] !== text;
        lastBalance[row.id] = text;
        return '<div class="cp-balance-row' + (changed ? ' is-flash' : '') + '" data-ctx-row="' + U.esc(row.id) + '">' +
          '<div class="cp-identity">' +
          '<span class="cp-dot" style="--cp-accent:' + U.esc(rowColor(row)) + '" aria-hidden="true"></span>' +
          '<b>' + U.esc(row.label) + '</b></div>' +
          '<b class="num">' + U.esc(text) + '</b></div>';
      }).join('');
      balancesHtml = '<div class="cp-section-label">' + U.esc(t('cp.balancesSection')) + '</div>' +
        '<div class="cp-balances">' + rowsHtml + '</div>' +
        '<p class="note">' + U.esc(t('ledger.balanceNote')) + '</p>';
    }

    return '<section class="card" aria-label="' + U.esc(t('cp.title')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(t('cp.title')) + '</h2></div>' +
      '<div class="cp-list">' + poolsBody + addHtml + balancesHtml +
      '<div class="cp-cli-hint">' + U.esc(t('credits.cliHint')) + '</div>' +
      '</div></section>';
  }

  /* ==========================================================================
   * 滚动渐变与横滑惯性托盘（0.0% 静止 CPU）
   * ========================================================================== */

  function updateVertFades(scrollEl) {
    if (!scrollEl) return;
    var top = scrollEl.scrollTop > 2;
    var bottom = scrollEl.scrollTop + scrollEl.clientHeight < scrollEl.scrollHeight - 2;
    scrollEl.setAttribute('data-fade-top', top ? 'true' : 'false');
    scrollEl.setAttribute('data-fade-bottom', bottom ? 'true' : 'false');
  }

  function updateDeckFades(rail) {
    if (!rail || !rail.parentNode) return;
    var wrap = rail.parentNode;
    var left = rail.scrollLeft > 2;
    var right = rail.scrollLeft + rail.clientWidth < rail.scrollWidth - 2;
    wrap.setAttribute('data-fade-left', left ? 'true' : 'false');
    wrap.setAttribute('data-fade-right', right ? 'true' : 'false');
  }

  function bindDeckScroll(rail) {
    if (!rail) return;
    var onScroll = function () { updateDeckFades(rail); };
    rail.addEventListener('scroll', onScroll, { passive: true });
    rail.addEventListener('wheel', function (event) {
      if (Math.abs(event.deltaY) > Math.abs(event.deltaX) && rail.scrollWidth > rail.clientWidth + 2) {
        event.preventDefault();
        rail.scrollLeft += event.deltaY;
        updateDeckFades(rail);
      }
    }, { passive: false });

    var down = false, startX = 0, startLeft = 0, moved = false;
    rail.addEventListener('pointerdown', function (event) {
      if (event.button != null && event.button !== 0) return;
      down = true;
      moved = false;
      startX = event.clientX;
      startLeft = rail.scrollLeft;
    });
    rail.addEventListener('pointermove', function (event) {
      if (!down) return;
      var dx = event.clientX - startX;
      if (!moved && Math.abs(dx) > 5) {
        moved = true;
        rail.classList.add('is-dragging');
      }
      if (moved) {
        rail.scrollLeft = startLeft - dx;
        updateDeckFades(rail);
      }
    });
    var endDeck = function () {
      if (!down) return;
      down = false;
      rail.classList.remove('is-dragging');
      if (moved) dragEndedAt = Date.now();
    };
    rail.addEventListener('pointerup', endDeck);
    rail.addEventListener('pointercancel', endDeck);
    rail.addEventListener('mouseleave', endDeck);
    updateDeckFades(rail);
  }

  function flushPendingCharts() {
    pendingCharts.forEach(function (item) {
      var host = document.getElementById(item.id);
      if (host) QM.chart.render(host, item.opts);
    });
    pendingCharts = [];
  }

  function updateLedgerOnly(el) {
    if (!el) return;
    pendingCharts = [];
    var rows = cyclicalRows();
    var counts = ledgerFilterCounts(rows);
    var body = el.querySelector('.c1-ledger-body');
    if (body) body.innerHTML = ledgerBodyHtml();
    ['all', 'tight', 'ready'].forEach(function (k) {
      var btn = el.querySelector('[data-c1-filter="' + k + '"]');
      if (btn) btn.setAttribute('aria-pressed', (QM.S.overviewFilter || 'all') === k ? 'true' : 'false');
      var cnt = el.querySelector('[data-c1-count="' + k + '"]');
      if (cnt) cnt.textContent = String(counts[k] || 0);
    });
    flushPendingCharts();
    updateVertFades(el.querySelector('.c1-ledger-scroll'));
  }

  /* ==========================================================================
   * 总览页主渲染（C1 非对称情报驾驶舱）
   * ========================================================================== */

  function render(el) {
    overviewElRef = el;
    var S = QM.S;
    var y = el.scrollTop;
    var oldLedgerScroll = el.querySelector('.c1-ledger-scroll');
    var oldRightScroll = el.querySelector('.c1-split-right');
    var ledgerY = oldLedgerScroll ? oldLedgerScroll.scrollTop : 0;
    var rightY = oldRightScroll ? oldRightScroll.scrollTop : 0;

    pendingCharts = [];
    var rows = cyclicalRows();
    var pools = overviewPools();
    var balances = balanceRows();
    var cpAlert = alertCreditPool();
    var monthly = QM.anyMonthly() || rows.some(function (r) { return r.hasMonthly; });
    var counts = ledgerFilterCounts(rows);
    var curFilter = S.overviewFilter || 'all';
    var splitPct = U.clamp(Math.round(Number(S.splitPct) || 54), 32, 68);

    var filterSeg = '<div class="seg" role="group" aria-label="' + U.esc(t('ledger.title')) + '">' +
      [
        ['all', t('c1.filterAll'), counts.all],
        ['tight', t('c1.filterTight'), counts.tight],
        ['ready', t('c1.filterReady'), counts.ready]
      ].map(function (f) {
        return '<button type="button" data-c1-filter="' + f[0] + '" aria-pressed="' +
          (curFilter === f[0] ? 'true' : 'false') + '">' + U.esc(f[1]) +
          ' <span class="num" data-c1-count="' + f[0] + '">' + f[2] + '</span></button>';
      }).join('') + '</div>';

    el.innerHTML = '<div class="page-head">' +
      '<h1 class="page-title">' + U.esc(t('tab.overview')) + '</h1>' +
      '<span class="page-sub">' + U.esc(t('sample.pill')) + ' · ' + U.esc(F.clock(S.now)) + '</span>' +
      '<span class="spacer"></span>' +
      '<button type="button" class="btn btn-ghost btn-sm" data-goto-agent="1">' +
      U.esc(t('c1.agentShortcut')) + ' ↗</button>' +
      '</div>' +
      '<div class="c1-cockpit">' +
      '<section class="c1-band" aria-label="' + U.esc(t('tab.overview')) + '">' +
      c1HeroHtml(rows, cpAlert) +
      c1WatchHtml(rows) +
      c1GlanceHtml(rows, pools, balances) +
      '</section>' +
      '<div class="c1-split-dock" id="c1-split-dock" style="--c1-split:' + splitPct + '%">' +
      '<div class="c1-split-left">' +
      '<section class="card c1-ledger-card" aria-label="' + U.esc(t('ledger.title')) + '">' +
      '<div class="c1-ledger-head">' +
      '<h2 class="card-title">' + U.esc(t('ledger.title')) + '</h2>' +
      '<div class="c1-ledger-controls">' +
      filterSeg +
      '<input type="search" class="input c1-ledger-search" data-c1-search value="' +
      U.esc(S.overviewSearch || '') + '" placeholder="' + U.esc(t('c1.searchPlaceholder')) + '"' +
      ' aria-label="' + U.esc(t('c1.searchPlaceholder')) + '">' +
      (monthly
        ? '<label style="display:inline-flex;align-items:center;gap:6px;white-space:nowrap;cursor:pointer">' +
          '<button type="button" class="switch" role="switch" data-toggle="monthly" aria-checked="' +
          (S.monthly ? 'true' : 'false') + '" aria-label="' + U.esc(t('ledger.monthly')) + '"></button>' +
          '<span class="note">' + U.esc(t('ledger.monthly')) + '</span></label>'
        : '') +
      '<label style="display:inline-flex;align-items:center;gap:6px;white-space:nowrap;cursor:pointer">' +
      '<button type="button" class="switch" role="switch" data-toggle="onlyWidget" aria-checked="' +
      (S.onlyWidget ? 'true' : 'false') + '" aria-label="' + U.esc(t('ledger.onlyWidget')) + '"></button>' +
      '<span class="note">' + U.esc(t('ledger.onlyWidget')) + '</span></label>' +
      '</div></div>' +
      '<div class="c1-ledger-scroll" data-fade-top="false" data-fade-bottom="false">' +
      '<div class="c1-ledger-body">' + ledgerBodyHtml() + '</div></div>' +
      '</section></div>' +
      '<div class="split-handle" id="c1-split-handle" role="separator" aria-orientation="vertical" aria-label="Split"></div>' +
      '<div class="c1-split-right overview-right">' +
      '<section class="card" aria-label="' + U.esc(t('trend.title')) + '">' + trendHtml() + '</section>' +
      creditPoolsCardHtml() +
      '</div></div></div>';

    flushPendingCharts();

    var nextLedgerScroll = el.querySelector('.c1-ledger-scroll');
    var nextRightScroll = el.querySelector('.c1-split-right');
    var glanceRail = el.querySelector('#c1-glance-rail');
    if (nextLedgerScroll) {
      nextLedgerScroll.scrollTop = ledgerY;
      nextLedgerScroll.addEventListener('scroll', function () { updateVertFades(nextLedgerScroll); }, { passive: true });
      updateVertFades(nextLedgerScroll);
    }
    if (nextRightScroll) nextRightScroll.scrollTop = rightY;
    if (glanceRail) bindDeckScroll(glanceRail);

    if (ledgerObserver) { ledgerObserver.disconnect(); ledgerObserver = null; }
    if (typeof ResizeObserver === 'function' && (nextLedgerScroll || glanceRail)) {
      ledgerObserver = new ResizeObserver(function () {
        if (nextLedgerScroll) updateVertFades(nextLedgerScroll);
        if (glanceRail) updateDeckFades(glanceRail);
      });
      if (nextLedgerScroll) ledgerObserver.observe(nextLedgerScroll);
      if (glanceRail) ledgerObserver.observe(glanceRail);
    }
    el.scrollTop = y;
  }

  function reflow() {
    if (QM.S.page !== 'overview') return;
    var el = document.getElementById('page-overview');
    if (el && !el.hidden) {
      var host = document.getElementById('trend-chart');
      if (host && QM.chart && QM.chart.render) {
        QM.chart.render(host, trendConfig().opts);
      } else {
        render(el);
      }
    }
  }

  function toggleRow(id) {
    QM.S.expanded = QM.S.expanded === id ? null : id;
    QM.render();
    var again = document.querySelector('[data-row="' + id.replace(/"/g, '\\"') + '"]');
    if (again) again.focus({ preventScroll: true });
  }

  function locateRow(id) {
    if (!id) return;
    QM.S.overviewFilter = 'all';
    QM.S.overviewSearch = '';
    QM.S.expanded = id;
    QM.render();
    var row = document.querySelector('[data-row="' + id.replace(/"/g, '\\"') + '"]');
    if (row) {
      if (row.scrollIntoView) row.scrollIntoView({ behavior: QM.S.motion === 'reduced' ? 'auto' : 'smooth', block: 'nearest' });
      if (row.focus) row.focus({ preventScroll: true });
    }
  }

  /* ---------- 可拖拽分栏手柄（32%..68% + 双击重置） ---------- */

  var splitDrag = null;
  var splitWired = false;

  function onSplitMove(event) {
    if (!splitDrag) return;
    var rect = splitDrag.dock.getBoundingClientRect();
    if (!rect.width) return;
    var pct = U.clamp(((event.clientX - rect.left) / rect.width) * 100, 32, 68);
    splitDrag.pct = Math.round(pct);
    splitDrag.dock.style.setProperty('--c1-split', splitDrag.pct + '%');
  }

  function endSplitDrag() {
    if (!splitDrag) return;
    var d = splitDrag;
    splitDrag = null;
    QM.S.dragging = false;
    d.handle.classList.remove('is-dragging');
    if (d.pct != null && QM.saveSplitPct) QM.saveSplitPct(d.pct);
    reflow();
  }

  /* ---------- 整行拖拽换序 ---------- */

  var drag = null;
  var dragEndedAt = 0;
  var dragWired = false;

  function rowsIn(list) {
    return Array.prototype.filter.call(list.children, function (node) {
      return node.classList && node.classList.contains('ledger-row');
    });
  }

  function orderOf(list) {
    return rowsIn(list).map(function (row) { return row.getAttribute('data-row'); });
  }

  function nodesOf(row) {
    var next = row.nextElementSibling;
    return next && next.classList.contains('detail-wrap') ? [row, next] : [row];
  }

  function blocksIn(list, except) {
    return rowsIn(list).filter(function (row) { return row !== except; }).map(function (row) {
      return { row: row, nodes: nodesOf(row) };
    });
  }

  function place(list, nodes, blocks, index) {
    var ref = null;
    if (index < blocks.length) {
      ref = blocks[index].nodes[0];
    } else if (blocks.length) {
      var last = blocks[blocks.length - 1].nodes;
      ref = last[last.length - 1].nextSibling;
    }
    nodes.forEach(function (node) { list.insertBefore(node, ref); });
  }

  function preview(list, row, y) {
    var blocks = blocksIn(list, row);
    var index = blocks.length;
    for (var i = 0; i < blocks.length; i++) {
      var rect = blocks[i].row.getBoundingClientRect();
      if (y < rect.top + rect.height / 2) { index = i; break; }
    }
    place(list, nodesOf(row), blocks, index);
  }

  function restore(d) {
    var byId = {};
    blocksIn(d.list, null).forEach(function (block) {
      byId[block.row.getAttribute('data-row')] = block;
    });
    d.original.forEach(function (id) {
      var block = byId[id];
      if (block) block.nodes.forEach(function (node) { d.list.appendChild(node); });
    });
  }

  function endDrag(commit) {
    if (!drag) return;
    var d = drag;
    drag = null;
    if (!d.active) return;
    d.list.classList.remove('is-reordering');
    d.row.classList.remove('is-dragging');
    QM.S.dragging = false;
    dragEndedAt = Date.now();

    var order = orderOf(d.list);
    if (!commit || order.join('\n') === d.original.join('\n')) {
      restore(d);
      QM.render();
      return;
    }
    var at = order.indexOf(d.id);
    var nextId = order[at + 1] || null;
    var prevId = order[at - 1] || null;
    var anchor = nextId || prevId;
    if (!anchor) { QM.render(); return; }
    QM.api.moveDisplay(d.id, anchor, !!nextId).then(function (ok) {
      if (!ok) {
        QM.toast({
          text: t('toast.failed') + (QM.S.commandError ? ' · ' + QM.S.commandError : ''),
          kind: 'error'
        });
      }
      QM.render();
    });
  }

  function onPointerDown(event) {
    if (event.button != null && event.button !== 0) return;
    var handle = event.target.closest && event.target.closest('#c1-split-handle');
    if (handle) {
      var dock = handle.closest('#c1-split-dock');
      if (dock) {
        event.preventDefault();
        splitDrag = { dock: dock, handle: handle, pct: QM.S.splitPct || 54 };
        QM.S.dragging = true;
        handle.classList.add('is-dragging');
      }
      return;
    }
    if (event.target.closest && event.target.closest('button, a, input, textarea, select')) return;
    var row = event.target.closest && event.target.closest('.ledger-row');
    if (!row || !row.parentNode) return;
    if (QM.S.overviewFilter !== 'all' || String(QM.S.overviewSearch || '').trim()) return;
    drag = {
      id: row.getAttribute('data-row'),
      row: row,
      list: row.parentNode,
      startX: event.clientX,
      startY: event.clientY,
      original: orderOf(row.parentNode),
      active: false
    };
  }

  function onPointerMove(event) {
    if (splitDrag) { onSplitMove(event); return; }
    if (!drag) return;
    if (!drag.active) {
      var dx = event.clientX - drag.startX;
      var dy = event.clientY - drag.startY;
      if (dx * dx + dy * dy < 36) return;
      drag.active = true;
      QM.S.dragging = true;
      drag.list.classList.add('is-reordering');
      drag.row.classList.add('is-dragging');
      var selection = window.getSelection && window.getSelection();
      if (selection && selection.removeAllRanges) selection.removeAllRanges();
    }
    preview(drag.list, drag.row, event.clientY);
  }

  function wireDrag(el) {
    el.addEventListener('pointerdown', onPointerDown);
    if (dragWired) return;
    dragWired = true;
    splitWired = true;
    window.addEventListener('pointermove', onPointerMove);
    window.addEventListener('pointerup', function () {
      if (splitDrag) endSplitDrag();
      endDrag(true);
    });
    window.addEventListener('pointercancel', function () {
      if (splitDrag) endSplitDrag();
      endDrag(false);
    });
    document.addEventListener('keydown', function (event) {
      if (event.key === 'Escape') {
        if (QM.S.creditMenuOpen) {
          QM.S.creditMenuOpen = null;
          if (overviewElRef) {
            var pops = overviewElRef.querySelectorAll('.cp-overflow-pop.is-open');
            for (var i = 0; i < pops.length; i++) pops[i].classList.remove('is-open');
          }
        }
        if (drag) endDrag(false);
      }
    });
  }

  function wire(el) {
    overviewElRef = el;
    wireDrag(el);
    wirePoolEvents(el);

    el.addEventListener('dblclick', function (event) {
      var handle = event.target.closest && event.target.closest('#c1-split-handle');
      if (!handle) return;
      var dock = handle.closest('#c1-split-dock');
      if (QM.saveSplitPct) QM.saveSplitPct(54);
      if (dock) dock.style.setProperty('--c1-split', '54%');
      QM.toast({ text: t('c1.splitReset'), ms: 2000 });
      reflow();
    });

    el.addEventListener('input', function (event) {
      var search = event.target && event.target.closest && event.target.closest('[data-c1-search]');
      if (!search) return;
      QM.S.overviewSearch = search.value;
      updateLedgerOnly(el);
    });

    el.addEventListener('click', function (event) {
      if (Date.now() - dragEndedAt < 350) return;

      var gotoAgent = event.target.closest && event.target.closest('[data-goto-agent]');
      if (gotoAgent) {
        QM.S.pendingSettingsAnchor = 'set-agent';
        QM.pages.show('settings', false);
        return;
      }

      var c1Filter = event.target.closest && event.target.closest('[data-c1-filter]');
      if (c1Filter) {
        QM.S.overviewFilter = c1Filter.getAttribute('data-c1-filter') || 'all';
        updateLedgerOnly(el);
        return;
      }

      var locate = event.target.closest && event.target.closest('[data-c1-locate]');
      if (locate) {
        locateRow(locate.getAttribute('data-c1-locate'));
        return;
      }

      var soloBtn = event.target.closest && event.target.closest('[data-solo-trend]');
      if (soloBtn) {
        if (QM.soloTrend) QM.soloTrend(soloBtn.getAttribute('data-solo-trend'));
        QM.render();
        return;
      }

      var cpFocus = event.target.closest && event.target.closest('[data-cp-focus]');
      if (cpFocus) {
        var mode = cpFocus.getAttribute('data-cp-focus');
        var pid = cpFocus.getAttribute('data-pool-id');
        if (mode === 'signin') {
          QM.api.syncCreditPool(pid, true).then(function (ok) {
            if (!ok) QM.toast({ text: QM.S.commandError || t('toast.failed'), kind: 'error' });
          });
        } else {
          QM.S.expandedPools[pid] = true;
          QM.render();
          var card = document.getElementById('cp-card-' + pid);
          if (card && card.scrollIntoView) card.scrollIntoView({ behavior: QM.S.motion === 'reduced' ? 'auto' : 'smooth', block: 'nearest' });
        }
        return;
      }

      var toggle = event.target.closest && event.target.closest('[data-toggle]');
      if (toggle) {
        var key = toggle.getAttribute('data-toggle');
        if (key === 'monthly') {
          QM.S.monthly = !QM.S.monthly;
          QM.writeSetting('overviewMonthly', QM.S.monthly);
          QM.render();
        } else if (key === 'onlyWidget') {
          QM.S.onlyWidget = !QM.S.onlyWidget;
          QM.render();
        }
        return;
      }
      var open = event.target.closest && event.target.closest('[data-row-open]');
      if (open) { toggleRow(open.getAttribute('data-row-open')); return; }
      var display = event.target.closest && event.target.closest('[data-display-toggle]');
      if (display) {
        var id = display.getAttribute('data-display-toggle');
        var row = (QM.view || []).filter(function (r) { return r.id === id; })[0];
        if (row) {
          QM.api.setDisplay(id, 'widget', !row.widget).then(function (ok) {
            if (!ok) QM.toast({ text: t('toast.failed'), kind: 'error' });
          });
        }
        return;
      }
      var gotoAccount = event.target.closest && event.target.closest('[data-goto-account]');
      if (gotoAccount) {
        QM.S.poolId = null;
        QM.S.accountId = gotoAccount.getAttribute('data-goto-account');
        QM.pages.show('accounts');
        return;
      }
      if (event.target.closest && event.target.closest('[data-goto-accounts]')) { QM.pages.show('accounts'); return; }
      var trendBtn = event.target.closest && event.target.closest('[data-trend-window]');
      if (trendBtn) {
        var nextWin = trendBtn.getAttribute('data-trend-window');
        QM.S.trendWindow = nextWin;
        var host = document.getElementById('trend-chart');
        if (host && QM.chart && QM.chart.render) {
          var btns = el.querySelectorAll('[data-trend-window]');
          for (var bi = 0; bi < btns.length; bi++) {
            btns[bi].setAttribute('aria-pressed', btns[bi].getAttribute('data-trend-window') === nextWin ? 'true' : 'false');
          }
          QM.chart.render(host, trendConfig().opts);
          if (trendBtn.focus) trendBtn.focus({ preventScroll: true });
        } else {
          QM.render();
        }
        return;
      }
      var rowEl = event.target.closest && event.target.closest('[data-row]');
      if (rowEl && (!event.target.closest || !event.target.closest('button'))) toggleRow(rowEl.getAttribute('data-row'));
    });

    el.addEventListener('keydown', function (event) {
      var rowEl = event.target && event.target.closest && event.target.closest('[data-row]');
      if (!rowEl || event.target !== rowEl) return;
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        toggleRow(rowEl.getAttribute('data-row'));
      }
    });
  }

  QM.pageOverview = { render: render, wire: wire, reflow: reflow, locateRow: locateRow };
  QM.pages.register('overview', QM.pageOverview);
})();
