/* QuotaMochi · 总览页 + 共用积分池卡片模块（QM.creditPoolsUi）
 * 上：焦点卡（最紧 / 最快，单一焦点卡时自动配对临期或需登录的积分池卡）。
 * 左：额度账本（仅周期性订阅额度，消除重复余额）。
 * 右：趋势（只画宿主给的历史）+ 统一「积分池与余额」卡片（OpenAI API / WorkBuddy / Trae CN + 账户余额）。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var U = QM.util, F = QM.format;

  var UNIT_RE = /^(.*?)(%| tokens| 次| 积分| credits| req)$/;
  var lastBalance = Object.create(null);
  var pendingCharts = [];

  function C() { return QM.credits; }
  function rowColor(row) { return QM.preview.rowColor(row); }

  function providerName(accountId) {
    var entry = (QM.S.accounts || []).filter(function (a) { return a.account.id === accountId; })[0];
    if (!entry) return QM.t('common.unknown');
    return C().providerDisplay(entry.account.provider).name;
  }

  function tierLabel(tier) { return QM.t('focus.tier.' + (tier || 'rest')); }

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
   * 共用积分池卡片与表单渲染（总览页与账号页共用）
   * ========================================================================== */

  function poolFreshnessPill(pool) {
    var S = QM.S;
    if (pool.pending) {
      return '<span class="cp-pill" data-tone="stale"><span class="spin" aria-hidden="true"></span>' +
        U.esc(QM.t('cp.fresh.pending')) + '</span>';
    }
    if (pool.syncStatus === 'auth_required') {
      return '<span class="cp-pill" data-tone="auth">' + U.esc(QM.t('cp.fresh.authRequired')) + '</span>';
    }
    if (!C().hasRecord(pool)) {
      var label = pool.supportsWebSync
        ? (pool.enabled ? QM.t('cp.fresh.autoEvery') : QM.t('cp.fresh.notConnected'))
        : QM.t('cp.fresh.unrecorded');
      return '<span class="cp-pill" data-tone="normal">' + U.esc(label) + '</span>';
    }
    var ago = pool.recordedAt ? F.ago(Date.parse(pool.recordedAt), S.now) : null;
    if (pool.freshness === 'stale_past_expiry') {
      return '<span class="cp-pill" data-tone="urgent">' + U.esc(QM.t('cp.fresh.stalePastExpiry')) + '</span>';
    }
    if (pool.freshness === 'stale_offline') {
      return '<span class="cp-pill" data-tone="stale">' + U.esc(QM.t('cp.fresh.staleOffline')) + '</span>';
    }
    if (pool.freshness === 'stale_age') {
      return '<span class="cp-pill" data-tone="stale">' +
        U.esc(ago ? QM.t('cp.fresh.staleAge', { t: ago }) : QM.t('cp.pill.stale')) + '</span>';
    }
    if (pool.freshness === 'fresh' && pool.automatic) {
      var text = ago ? QM.t('cp.fresh.syncedAgo', { t: ago }) : QM.t('cp.fresh.fresh');
      var tip = pool.enabled ? QM.t('cp.fresh.autoEvery') : '';
      return '<span class="cp-pill" data-tone="ok"' + (tip ? ' title="' + U.esc(tip) + '"' : '') + '>' +
        U.esc(text) + '</span>';
    }
    return '<span class="cp-pill" data-tone="normal">' + U.esc(QM.t('cp.fresh.manual')) + '</span>';
  }

  function poolExpiryCue(pool) {
    var en = QM.S.lang === 'en';
    var hasRec = C().hasRecord(pool);
    if (!hasRec) {
      return {
        text: pool.supportsWebSync ? QM.t('cp.note.webSyncHint') : QM.t('cp.note.guidedHint'),
        pill: null
      };
    }
    if (pool.exhausted || pool.urgency === 'exhausted') {
      return {
        text: QM.t('cp.expiry.exhausted'),
        pill: { tone: 'exhausted', text: QM.t('cp.pill.exhausted') }
      };
    }
    if (pool.urgency === 'perpetual') {
      return {
        text: QM.t('cp.expiry.perpetual'),
        pill: { tone: 'perpetual', text: QM.t('cp.pill.perpetual') }
      };
    }
    var ne = pool.nearestExpiry;
    if (ne) {
      var amt = C().formatMinor(ne.expiringMinor, pool.scale, pool.unit, en);
      var dateStr = C().expiryDateText(ne.expiry, en);
      var days = ne.daysLeft;
      if (pool.urgency === 'expired' || (days != null && days < 0)) {
        return {
          text: QM.t('cp.expiry.expired', { d: dateStr }),
          pill: { tone: 'expired', text: QM.t('cp.pill.expired') }
        };
      }
      if (days != null && days <= 0) {
        return {
          text: QM.t('cp.expiry.today', { a: amt, d: dateStr }),
          pill: { tone: 'urgent', text: QM.t('cp.pill.today') }
        };
      }
      if (days === 1) {
        return {
          text: QM.t('cp.expiry.tomorrow', { a: amt, d: dateStr }),
          pill: { tone: 'urgent', text: QM.t('cp.pill.tomorrow') }
        };
      }
      if (days != null) {
        var tone = pool.urgency === 'urgent' ? 'urgent' : pool.urgency === 'soon' ? 'soon' : 'normal';
        var pillText = pool.urgency === 'urgent' ? QM.t('cp.pill.urgent')
          : pool.urgency === 'soon' ? QM.t('cp.pill.soon', { n: days })
          : null;
        return {
          text: QM.t(ne.partial ? 'cp.expiry.nearestPartial' : 'cp.expiry.nearest', {
            a: amt, d: dateStr, n: days
          }),
          pill: pillText ? { tone: tone, text: pillText } : null
        };
      }
      return {
        text: QM.t('cp.expiry.dateOnly', { a: amt, d: dateStr }),
        pill: null
      };
    }
    if (pool.urgency === 'expired') {
      return {
        text: QM.t('cp.pill.expired'),
        pill: { tone: 'expired', text: QM.t('cp.pill.expired') }
      };
    }
    return {
      text: QM.t('cp.expiry.unknown'),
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
    var en = QM.S.lang === 'en';
    var lots = pool.lots || [];
    var accent = C().poolAccent(pool.provider || pool.poolId);
    var rows = lots.length ? lots.map(function (lot) {
      var tone = lotStatusTone(lot.status);
      var statusKey = 'cp.lots.status.' + (lot.status || 'unknown');
      var statusLbl = QM.i18nHas && QM.i18nHas(statusKey) ? QM.t(statusKey) : String(lot.status || '');
      var remText = (en ? lot.remainingTextEn : lot.remainingTextZh) ||
        C().formatMinor(lot.remainingMinor, pool.scale, pool.unit, en);
      var totText = en ? lot.totalTextEn : lot.totalTextZh;
      var srcText = C().sourceLabel(lot.source);
      var expText = C().expiryDateText(lot.expiry, en);
      var expTip = C().expiryTooltip(lot.expiry, en);
      var relText = '';
      if (lot.daysLeft != null) {
        if (lot.daysLeft < 0) relText = QM.t('cp.lots.expiredDays', { n: Math.abs(lot.daysLeft) });
        else if (lot.daysLeft === 0) relText = QM.t('cp.pill.today');
        else if (lot.daysLeft === 1) relText = QM.t('cp.pill.tomorrow');
        else relText = QM.t('cp.lots.daysLeft', { n: lot.daysLeft });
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
              ? QM.t('cp.lots.expires', { d: expText })
              : expText) +
            (relText ? ' · ' + U.esc(relText) : '') + '</span>'
          : '') +
        '</div>' +
        '<div class="cp-lot-val num">' + U.esc(remText) +
        (totText ? '<span class="muted">' + U.esc(QM.t('cp.lots.ofTotal', { t: totText })) + '</span>' : '') +
        '</div>' +
        (hasPct
          ? '<div class="cp-lot-bar" aria-hidden="true"><i style="--pct:' +
            U.clamp(lot.pct, 0, 100).toFixed(1) + ';--cp-accent:' + U.esc(accent) + '"></i></div>'
          : '') +
        '</div>';
    }).join('') : '<p class="note">' + U.esc(QM.t('cp.lots.empty')) + '</p>';

    var deduction = C().deductionOrderText(pool);
    var observed = pool.recordedAt
      ? new Date(pool.recordedAt).toLocaleString(en ? 'en-US' : 'zh-CN')
      : null;
    var footParts = [];
    footParts.push('<span>' + U.esc(deduction
      ? QM.t('cp.lots.deduction') + deduction
      : QM.t('cp.lots.deductionUnknown')) + '</span>');
    if (observed) {
      footParts.push('<span>' + U.esc(QM.t('cp.lots.observedAt') + observed) + '</span>');
    }
    footParts.push('<span>' + U.esc(QM.t('cp.note.readonly')) + '</span>');

    return '<div class="cp-lots' + (open ? ' is-open' : '') + '" data-open="' + (open ? 'true' : 'false') + '">' +
      '<div class="cp-lots-inner"><div class="cp-lots-body">' + rows +
      (pool.lotSumMismatch
        ? '<p class="editor-message" data-kind="warn">' + U.esc(QM.t('cp.lots.mismatch')) + '</p>'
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
      return '<div class="cp-chips" role="group" aria-label="' + U.esc(QM.t('cp.region.label')) + '">' +
        '<span class="note">' + U.esc(QM.t('cp.region.label')) + '</span>' +
        '<button type="button" class="cp-chip" data-cp-region="workbuddy-ai" data-cp-from="' + U.esc(pool.poolId) +
        '" data-cp-ctx="' + U.esc(context || 'overview') + '"' +
        ' aria-pressed="' + (pool.poolId === 'workbuddy-ai' ? 'true' : 'false') + '">' +
        U.esc(QM.t('cp.region.intl')) + '</button>' +
        '<button type="button" class="cp-chip" data-cp-region="workbuddy-cn" data-cp-from="' + U.esc(pool.poolId) +
        '" data-cp-ctx="' + U.esc(context || 'overview') + '"' +
        ' aria-pressed="' + (pool.poolId === 'workbuddy-cn' ? 'true' : 'false') + '">' +
        U.esc(QM.t('cp.region.cn')) + '</button></div>';
    }
    if (family === 'trae') {
      return '<div class="cp-chips" role="group" aria-label="' + U.esc(QM.t('cp.region.label')) + '">' +
        '<span class="note">' + U.esc(QM.t('cp.region.label')) + '</span>' +
        '<button type="button" class="cp-chip" data-cp-region="trae-cn-credits" data-cp-from="' + U.esc(pool.poolId) +
        '" data-cp-ctx="' + U.esc(context || 'overview') + '"' +
        ' aria-pressed="' + (pool.poolId === 'trae-cn-credits' ? 'true' : 'false') + '">' +
        U.esc(QM.t('cp.region.traeCn')) + '</button>' +
        '<button type="button" class="cp-chip" data-cp-region="trae-ai-credits" data-cp-from="' + U.esc(pool.poolId) +
        '" data-cp-ctx="' + U.esc(context || 'overview') + '"' +
        ' aria-pressed="' + (pool.poolId === 'trae-ai-credits' ? 'true' : 'false') + '">' +
        U.esc(QM.t('cp.region.traeAi')) + '</button></div>';
    }
    return '';
  }

  function manualFormHtml(pool, draft, context) {
    var isUsd = String(pool.unit || '').toUpperCase() === 'USD';
    var isOpenai = pool.poolId === 'openai-credits';
    var remLabel = isOpenai ? QM.t('cp.form.remainingUsd')
      : isUsd ? QM.t('cp.form.remainingQuotaUsd')
      : QM.t('cp.form.remainingCredits');
    var totLabel = isOpenai ? QM.t('cp.form.totalUsd')
      : isUsd ? QM.t('cp.form.totalQuotaUsd')
      : QM.t('cp.form.totalCredits');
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
        '<p class="note">' + U.esc(QM.t('cp.form.quickPlan')) + '</p>';
    }

    var expiryChips = '';
    if (isGuided) {
      expiryChips = '<div class="cp-chips">' +
        '<button type="button" class="cp-chip" data-cp-quick-expiry="' + U.esc(monthEnd) +
        '" data-pool-id="' + U.esc(pool.poolId) + '" aria-pressed="' + (draft.expiresOn === monthEnd ? 'true' : 'false') + '">' +
        U.esc(QM.t('cp.form.monthEnd')) + ' (' + U.esc(monthEnd.slice(5)) + ')</button>' +
        (pool.poolId === 'trae-cn-credits'
          ? '<button type="button" class="cp-chip" data-cp-quick-expiry="' + U.esc(plus31) +
            '" data-pool-id="' + U.esc(pool.poolId) + '" aria-pressed="' + (draft.expiresOn === plus31 ? 'true' : 'false') + '">' +
            U.esc(QM.t('cp.form.days31')) + ' (' + U.esc(plus31.slice(5)) + ')</button>'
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
          '<label class="editor-field"><span>' + U.esc(QM.t('cp.form.lotSource')) + '</span>' +
          '<select class="input" data-cp-lot-field="source" data-cp-lot-idx="' + idx + '" data-pool-id="' + U.esc(pool.poolId) + '">' + opts + '</select></label>' +
          '<label class="editor-field"><span>' + U.esc(QM.t('cp.form.lotRemaining')) + '</span>' +
          '<input class="input" type="text" inputmode="decimal" autocomplete="off" data-cp-lot-field="remaining" data-cp-lot-idx="' + idx +
          '" data-pool-id="' + U.esc(pool.poolId) + '" value="' + U.esc(lot.remaining) + '" placeholder="' + (pool.scale === 0 ? '500' : '10.00') + '"></label>' +
          '<label class="editor-field"><span>' + U.esc(QM.t('cp.form.lotTotal')) + '</span>' +
          '<input class="input" type="text" inputmode="decimal" autocomplete="off" data-cp-lot-field="total" data-cp-lot-idx="' + idx +
          '" data-pool-id="' + U.esc(pool.poolId) + '" value="' + U.esc(lot.total) + '"></label>' +
          '<label class="editor-field"><span>' + U.esc(QM.t('cp.form.lotExpiry')) + '</span>' +
          '<input class="input" type="date" data-cp-lot-field="expiresOn" data-cp-lot-idx="' + idx +
          '" data-pool-id="' + U.esc(pool.poolId) + '" value="' + U.esc(lot.expiresOn) + '"></label>' +
          '<label class="editor-field"><span>' + U.esc(QM.t('cp.form.lotScope')) + '</span>' +
          '<input class="input" type="text" autocomplete="off" data-cp-lot-field="scope" data-cp-lot-idx="' + idx +
          '" data-pool-id="' + U.esc(pool.poolId) + '" value="' + U.esc(lot.scope) + '"></label>' +
          '</div>' +
          '<div class="cp-chips">' +
          '<button type="button" class="cp-chip" data-cp-lot-expiry="' + U.esc(monthEnd) + '" data-cp-lot-idx="' + idx +
          '" data-pool-id="' + U.esc(pool.poolId) + '">' + U.esc(QM.t('cp.form.monthEnd')) + '</button>' +
          '<button type="button" class="btn btn-ghost btn-sm" data-cp-action="remove-lot" data-cp-lot-idx="' + idx +
          '" data-pool-id="' + U.esc(pool.poolId) + '">' + U.esc(QM.t('cp.action.removeLot')) + '</button>' +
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
        ? '<label class="editor-field"><span>' + U.esc(QM.t('cp.form.expiresOn')) + '</span>' +
          '<input class="input" type="date" data-cp-field="expiresOn" data-pool-id="' + U.esc(pool.poolId) +
          '" value="' + U.esc(draft.expiresOn) + '"></label>'
        : '') +
      '</div>' +
      (!draft.lots.length ? expiryChips : '') +
      lotsEditor +
      (draft.error ? '<p class="editor-message" role="status" data-kind="error">' + U.esc(draft.error) + '</p>' : '') +
      '<div class="cp-actions">' +
      '<button type="submit" class="btn btn-primary btn-sm">' + U.esc(QM.t('cp.action.saveRecord')) + '</button>' +
      '<button type="button" class="btn btn-sm" data-cp-action="add-lot" data-pool-id="' + U.esc(pool.poolId) + '">' +
      U.esc(QM.t('cp.action.addLot')) + '</button>' +
      '<button type="button" class="btn btn-ghost btn-sm" data-cp-action="cancel-edit" data-pool-id="' + U.esc(pool.poolId) + '">' +
      U.esc(QM.t('common.cancel')) + '</button>' +
      '</div></form>';
  }

  function poolActionsHtml(pool, draft, lotsOpen) {
    var hasRec = C().hasRecord(pool);
    var out = '';
    if (pool.supportsWebSync) {
      if (pool.pending) {
        /* 同步进行中：取消按钮必须保持可用（绝不可禁用！） */
        out += '<button type="button" class="btn btn-sm" data-cp-action="cancel" data-pool-id="' +
          U.esc(pool.poolId) + '">' + U.esc(QM.t('cp.action.cancelSync')) + '</button>';
        out += '<button type="button" class="btn btn-ghost btn-sm" data-cp-action="open" data-pool-id="' +
          U.esc(pool.poolId) + '">' + U.esc(QM.t('cp.action.openOfficial')) + '</button>';
        return '<div class="cp-actions">' + out + '</div>';
      }
      if (pool.syncStatus === 'auth_required') {
        out += '<button type="button" class="btn btn-primary btn-sm" data-cp-action="signin" data-pool-id="' +
          U.esc(pool.poolId) + '">' + U.esc(QM.t('cp.action.signInAgain')) + '</button>';
        if (pool.enabled) {
          out += '<button type="button" class="btn btn-sm" data-cp-action="pause" data-pool-id="' +
            U.esc(pool.poolId) + '">' + U.esc(QM.t('cp.action.stopSync')) + '</button>';
        }
      } else if (pool.enabled) {
        out += '<button type="button" class="btn btn-primary btn-sm" data-cp-action="sync" data-pool-id="' +
          U.esc(pool.poolId) + '">' + U.esc(QM.t('cp.action.syncNow')) + '</button>';
        out += '<button type="button" class="btn btn-sm" data-cp-action="signin" data-pool-id="' +
          U.esc(pool.poolId) + '">' + U.esc(QM.t('cp.action.signInAgain')) + '</button>';
        out += '<button type="button" class="btn btn-sm" data-cp-action="pause" data-pool-id="' +
          U.esc(pool.poolId) + '">' + U.esc(QM.t('cp.action.stopSync')) + '</button>';
      } else {
        out += '<button type="button" class="btn btn-primary btn-sm" data-cp-action="signin" data-pool-id="' +
          U.esc(pool.poolId) + '">' + U.esc(QM.t('cp.action.signInSync')) + '</button>';
        if (pool.automatic) {
          out += '<button type="button" class="btn btn-sm" data-cp-action="resume" data-pool-id="' +
            U.esc(pool.poolId) + '">' + U.esc(QM.t('cp.action.resumeSync')) + '</button>';
        }
      }
      if (!draft && !pool.enabled) {
        out += '<button type="button" class="btn btn-sm" data-cp-action="edit" data-pool-id="' +
          U.esc(pool.poolId) + '">' + U.esc(QM.t('cp.action.record')) + '</button>';
      }
      out += '<button type="button" class="btn btn-ghost btn-sm" data-cp-action="widget" data-pool-id="' +
        U.esc(pool.poolId) + '" aria-pressed="' + (pool.widget ? 'true' : 'false') + '" title="' +
        U.esc(pool.widget ? QM.t('cp.action.hideWidget') : QM.t('cp.action.showWidget')) + '">' +
        eyeSvg(pool.widget) + '</button>';
      out += '<button type="button" class="btn btn-ghost btn-sm" data-cp-action="open" data-pool-id="' +
        U.esc(pool.poolId) + '">' + U.esc(QM.t('cp.action.openOfficial')) + '</button>';
      if (hasRec || (pool.lots && pool.lots.length)) {
        out += '<button type="button" class="btn btn-ghost btn-sm" data-cp-action="lots" data-pool-id="' +
          U.esc(pool.poolId) + '" aria-expanded="' + (lotsOpen ? 'true' : 'false') + '">' +
          U.esc(pool.lots.length ? QM.t('cp.lots.toggle', { n: pool.lots.length }) : QM.t('cp.lots.toggleEmpty')) +
          '</button>';
      }
      if (pool.enabled || hasRec || pool.syncStatus === 'auth_required') {
        out += '<button type="button" class="btn btn-danger btn-sm" data-cp-action="disconnect" data-pool-id="' +
          U.esc(pool.poolId) + '">' + U.esc(QM.t('cp.action.disconnect')) + '</button>';
      }
    } else {
      var guidedUsd = String(pool.unit || '').toUpperCase() === 'USD';
      if (!draft) {
        out += '<button type="button" class="btn btn-primary btn-sm" data-cp-action="edit" data-pool-id="' +
          U.esc(pool.poolId) + '">' + U.esc(QM.t(guidedUsd ? 'cp.action.recordUsage' : 'cp.action.recordCredits')) + '</button>';
      }
      out += '<button type="button" class="btn btn-sm" data-cp-action="open" data-pool-id="' +
        U.esc(pool.poolId) + '">' + U.esc(QM.t(guidedUsd ? 'cp.action.openUsagePage' : 'cp.action.openCreditsPage')) + '</button>';
      out += '<button type="button" class="btn btn-ghost btn-sm" data-cp-action="widget" data-pool-id="' +
        U.esc(pool.poolId) + '" aria-pressed="' + (pool.widget ? 'true' : 'false') + '" title="' +
        U.esc(pool.widget ? QM.t('cp.action.hideWidget') : QM.t('cp.action.showWidget')) + '">' +
        eyeSvg(pool.widget) + '</button>';
      if (hasRec || (pool.lots && pool.lots.length)) {
        out += '<button type="button" class="btn btn-ghost btn-sm" data-cp-action="lots" data-pool-id="' +
          U.esc(pool.poolId) + '" aria-expanded="' + (lotsOpen ? 'true' : 'false') + '">' +
          U.esc(pool.lots.length ? QM.t('cp.lots.toggle', { n: pool.lots.length }) : QM.t('cp.lots.toggleEmpty')) +
          '</button>';
        out += '<button type="button" class="btn btn-ghost btn-sm" data-cp-action="clear" data-pool-id="' +
          U.esc(pool.poolId) + '">' + U.esc(QM.t('cp.action.clearRecord')) + '</button>';
      }
    }
    return '<div class="cp-actions">' + out + '</div>';
  }

  function renderPoolCard(pool, opts) {
    opts = opts || {};
    var en = QM.S.lang === 'en';
    var accent = C().poolAccent(pool.provider || pool.poolId);
    var hasRec = C().hasRecord(pool);
    var draft = QM.S.poolDrafts[pool.poolId] || null;
    var lotsOpen = opts.defaultLotsOpen
      ? (QM.S.expandedPools[pool.poolId] !== false)
      : !!QM.S.expandedPools[pool.poolId];

    var rawAmt = hasRec
      ? ((en ? pool.remainingTextEn : pool.remainingTextZh) ||
        (pool.remainingMinor != null ? C().formatMinor(pool.remainingMinor, pool.scale, pool.unit, en) : QM.t('cp.remainingUnknown')))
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
      (pool.pending ? '<p class="note">' + U.esc(QM.t('cp.note.syncPending')) + '</p>' : '') +
      (!pool.pending && pool.error
        ? '<p class="editor-message" role="status" data-kind="warn">' + U.esc(pool.error) + '</p>'
        : '') +
      poolActionsHtml(pool, draft, lotsOpen) +
      (draft ? manualFormHtml(pool, draft, opts.context || 'overview') : '') +
      ((hasRec || (pool.lots && pool.lots.length)) ? lotTimelineHtml(pool, lotsOpen) : '') +
      '</article>';
  }

  function renderPoolDetail(pool) {
    if (!pool) return '';
    return '<div class="editor-form">' +
      '<div><h2>' + U.esc(C().poolTitle(pool)) + '</h2>' +
      '<p class="note">' + U.esc(QM.t('cp.note.readonly')) + '</p></div>' +
      regionSwitcherHtml(pool, 'accounts') +
      (QM.S.synthetic ? '<p class="editor-message" data-kind="warn">' + U.esc(QM.t('cp.note.demoLocked')) + '</p>' : '') +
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
      if (remMinor == null) { draft.error = QM.t('cp.form.invalidAmount'); QM.render(); return; }
    }
    if (totRaw) {
      totMinor = C().parseMinor(totRaw, pool.scale);
      if (totMinor == null) { draft.error = QM.t('cp.form.invalidAmount'); QM.render(); return; }
    }
    if (remMinor != null && totMinor != null && remMinor > totMinor) {
      draft.error = QM.t('cp.form.remainingGtTotal');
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
        if (lRem == null) { draft.error = QM.t('cp.form.invalidAmount'); QM.render(); return; }
        var lTot = null;
        if (lTotRaw) {
          lTot = C().parseMinor(lTotRaw, pool.scale);
          if (lTot == null) { draft.error = QM.t('cp.form.invalidAmount'); QM.render(); return; }
          if (lRem > lTot) { draft.error = QM.t('cp.form.remainingGtTotal'); QM.render(); return; }
        }
        if (lExp && !C().validIsoDate(lExp)) {
          draft.error = QM.t('cp.form.invalidDate');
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
        draft.error = QM.t('cp.form.invalidDate');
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
      draft.error = QM.t('cp.form.needValue');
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
        draft.error = QM.S.commandError || QM.t('toast.failed');
        QM.render();
        return;
      }
      delete QM.S.poolDrafts[pool.poolId];
      if (lotsPayload.length) QM.S.expandedPools[pool.poolId] = true;
      QM.toast({ text: QM.t('toast.saved'), ms: 2500 });
      QM.render();
    });
  }

  function wirePoolEvents(root) {
    root.addEventListener('input', function (event) {
      var target = event.target;
      var poolId = target.getAttribute('data-pool-id');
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
      var poolId = target.getAttribute('data-pool-id');
      var lotField = target.getAttribute('data-cp-lot-field');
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
      var quickAdd = event.target.closest('[data-cp-quickadd]');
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

      var regionBtn = event.target.closest('[data-cp-region]');
      if (regionBtn) {
        var nextId = regionBtn.getAttribute('data-cp-region');
        var prevId = regionBtn.getAttribute('data-cp-from');
        var ctx = regionBtn.getAttribute('data-cp-ctx');
        if (nextId && nextId !== prevId) {
          var prevPool = C().poolById(prevId);
          var nextPool = C().poolById(nextId);
          if (QM.S.poolDrafts[prevId]) {
            /* 跨单位或跨精度切换（如 Trae CN 积分 scale=0 <-> Trae 国际版 USD scale=2）绝不复用旧草稿，避免 4000 积分变成 $4,000.00。 */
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

      var qTotal = event.target.closest('[data-cp-quick-total]');
      if (qTotal) {
        var pid = qTotal.getAttribute('data-pool-id');
        var val = qTotal.getAttribute('data-cp-quick-total');
        var d = QM.S.poolDrafts[pid];
        if (d) {
          /* 仅填入套餐总额，绝不伪造剩余积分。 */
          d.total = val;
          d.error = '';
          QM.render();
        }
        return;
      }

      var qExp = event.target.closest('[data-cp-quick-expiry]');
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

      var qLotExp = event.target.closest('[data-cp-lot-expiry]');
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

      var actBtn = event.target.closest('[data-cp-action]');
      if (!actBtn) return;
      var action = actBtn.getAttribute('data-cp-action');
      var poolId = actBtn.getAttribute('data-pool-id');
      var pool = C().poolById(poolId);
      if (!pool) return;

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
          if (!ok) QM.toast({ text: QM.S.commandError || QM.t('toast.failed'), kind: 'error' });
        });
        return;
      }
      if (action === 'sync' || action === 'signin') {
        QM.api.syncCreditPool(pool.poolId, action === 'signin').then(function (ok) {
          if (!ok) QM.toast({ text: QM.S.commandError || QM.t('toast.failed'), kind: 'error' });
        });
        return;
      }
      if (action === 'cancel') {
        QM.api.cancelCreditPoolSync(pool.poolId).then(function (ok) {
          if (ok) QM.toast({ text: QM.t('cp.toast.cancelled'), ms: 2500 });
          else QM.toast({ text: QM.S.commandError || QM.t('toast.failed'), kind: 'error' });
        });
        return;
      }
      if (action === 'pause' || action === 'resume') {
        var nextEnabled = action === 'resume';
        QM.api.configureCreditPool(pool.poolId, nextEnabled, pool.widget).then(function (ok) {
          if (ok) {
            if (nextEnabled) delete QM.S.poolDrafts[pool.poolId];
            QM.toast({ text: QM.t(nextEnabled ? 'cp.toast.resumed' : 'cp.toast.paused'), ms: 2500 });
          } else {
            QM.toast({ text: QM.S.commandError || QM.t('toast.failed'), kind: 'error' });
          }
        });
        return;
      }
      if (action === 'widget') {
        QM.api.configureCreditPool(pool.poolId, pool.enabled, !pool.widget).then(function (ok) {
          if (!ok) QM.toast({ text: QM.S.commandError || QM.t('toast.failed'), kind: 'error' });
        });
        return;
      }
      if (action === 'disconnect') {
        QM.confirm({
          title: QM.t('cp.confirm.disconnectTitle'),
          text: QM.t('cp.confirm.disconnectText', { name: C().poolTitle(pool) }),
          confirm: QM.t('cp.confirm.disconnectYes'),
          cancel: QM.t('common.cancel')
        }).then(function (confirmed) {
          if (!confirmed) return;
          QM.api.disconnectCreditPool(pool.poolId, true).then(function (ok) {
            if (!ok) {
              QM.toast({ text: QM.S.commandError || QM.t('toast.failed'), kind: 'error' });
              return;
            }
            delete QM.S.poolDrafts[pool.poolId];
            delete QM.S.pinnedPools[pool.poolId];
            QM.toast({ text: QM.t('cp.toast.disconnected'), ms: 3000 });
          });
        });
        return;
      }
      if (action === 'clear') {
        QM.confirm({
          title: QM.t('cp.confirm.clearTitle'),
          text: QM.t('cp.confirm.clearText', { name: C().poolTitle(pool) }),
          confirm: QM.t('cp.confirm.clearYes'),
          cancel: QM.t('common.cancel')
        }).then(function (confirmed) {
          if (!confirmed) return;
          QM.api.saveManualCreditPool({ poolId: pool.poolId, clear: true }).then(function (ok) {
            if (!ok) {
              QM.toast({ text: QM.S.commandError || QM.t('toast.failed'), kind: 'error' });
              return;
            }
            delete QM.S.poolDrafts[pool.poolId];
            delete QM.S.pinnedPools[pool.poolId];
            QM.toast({ text: QM.t('cp.toast.cleared'), ms: 3000 });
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
   * 焦点卡（含临期 / 需登录积分池配对卡）
   * ========================================================================== */

  function focusCardHtml(row, kicker) {
    var w = row.binding;
    if (!w) return '';
    var valueText = w.remainingText || (w.pct == null ? '—' : F.percentText(w.pct) + '%');
    var line;
    if (w.state === 'exhausted') {
      line = U.fill(QM.t('focus.exhaustedSoon'), { t: w.resetText || QM.t('common.unknown') });
    } else if (w.pct != null && w.state !== 'ok') {
      line = U.fill(QM.t('focus.lowLeft'), { p: F.percentText(w.pct), t: w.resetText || QM.t('common.unknown') });
    } else if (w.resetText) {
      line = U.fill(QM.t('focus.nextReset'), {
        a: row.label, w: w.label || w.key, t: w.resetText
      });
    } else {
      line = QM.t('state.unknownReset');
    }
    var spark = QM.chart.spark((row.series[w.key] && row.series[w.key].pts) || [], rowColor(row));
    return '<article class="focus-card" data-focus="' + U.esc(row.id) + '">' +
      '<span class="ledger-spine" style="--acct:' + U.esc(rowColor(row)) + '"></span>' +
      '<div><div class="focus-kicker">' + U.esc(kicker) + '</div>' +
      '<div class="focus-title">' + U.esc(row.label) + ' · ' + U.esc(w.label || w.key) + '</div>' +
      '<div class="focus-value num" data-state="' + U.esc(w.state) + '">' +
      splitReadingHtml(valueText) + '</div>' +
      '<div class="focus-line">' + U.esc(line) + '</div></div>' +
      '<div class="focus-side">' + spark +
      '<button type="button" class="btn btn-sm" data-row-open="' + U.esc(row.id) + '">' +
      U.esc(QM.t('focus.detail')) + '</button></div></article>';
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

  function creditFocusCardHtml(pool) {
    var en = QM.S.lang === 'en';
    var auth = pool.syncStatus === 'auth_required';
    var accent = C().poolAccent(pool.provider || pool.poolId);
    var kicker = QM.t(auth ? 'focus.creditAuth' : 'focus.creditExpiry');
    var amount = (en ? pool.remainingTextEn : pool.remainingTextZh) ||
      (pool.remainingMinor != null ? C().formatMinor(pool.remainingMinor, pool.scale, pool.unit, en) : '—');
    var state = auth ? 'low'
      : (pool.urgency === 'urgent' || pool.urgency === 'expired' || pool.exhausted) ? 'critical'
      : 'low';

    var line = '';
    if (auth) {
      line = QM.t('focus.creditAuthLine');
    } else if (pool.nearestExpiry) {
      var ne = pool.nearestExpiry;
      var aText = C().formatMinor(ne.expiringMinor, pool.scale, pool.unit, en);
      var dText = C().expiryDateText(ne.expiry, en);
      if (ne.daysLeft != null && ne.daysLeft <= 0) line = QM.t('focus.creditTodayLine', { a: aText, d: dText });
      else if (ne.daysLeft === 1) line = QM.t('focus.creditTomorrowLine', { a: aText, d: dText });
      else if (ne.daysLeft != null) line = QM.t('focus.creditSoonLine', { a: aText, d: dText, n: ne.daysLeft });
      else line = QM.t('focus.creditDateLine', { a: aText, d: dText });
    } else {
      line = poolExpiryCue(pool).text;
    }

    var pill = auth
      ? '<span class="cp-pill" data-tone="auth">' + U.esc(QM.t('cp.pill.auth')) + '</span>'
      : (poolExpiryCue(pool).pill
        ? '<span class="cp-pill" data-tone="' + U.esc(poolExpiryCue(pool).pill.tone) + '">' +
          U.esc(poolExpiryCue(pool).pill.text) + '</span>'
        : '');

    return '<article class="focus-card" data-focus-pool="' + U.esc(pool.poolId) + '">' +
      '<span class="ledger-spine" style="--acct:' + U.esc(accent) + '"></span>' +
      '<div><div class="focus-kicker">' + U.esc(kicker) + '</div>' +
      '<div class="focus-title">' + U.esc(C().poolTitle(pool)) +
      (pool.organization ? ' · ' + U.esc(pool.organization) : '') + '</div>' +
      '<div class="focus-value num" data-state="' + U.esc(state) + '">' + splitReadingHtml(amount) + '</div>' +
      '<div class="focus-line">' + U.esc(line) + '</div></div>' +
      '<div class="focus-side">' + pill +
      '<button type="button" class="btn btn-sm' + (auth ? ' btn-primary' : '') +
      '" data-cp-focus="' + U.esc(auth ? 'signin' : 'inspect') + '" data-pool-id="' + U.esc(pool.poolId) + '">' +
      U.esc(QM.t(auth ? 'focus.creditSignin' : 'focus.creditInspect')) + '</button></div></article>';
  }

  function focusHtml() {
    var rows = QM.visibleItems().filter(function (row) { return !!row.binding; });
    var cpAlert = alertCreditPool();
    if (!rows.length) {
      return cpAlert ? '<div class="focus-row">' + creditFocusCardHtml(cpAlert) + '</div>' : '';
    }
    var tightest = rows.slice().sort(function (a, b) { return a.risk - b.risk; })[0];
    var fastest = rows.filter(function (row) {
      var w = row.binding;
      return w && w.rate != null && w.rate > 0;
    }).sort(function (a, b) { return b.binding.rate - a.binding.rate; })[0];

    var cards = focusCardHtml(tightest, QM.t('focus.tightest'));
    var count = 1;
    if (fastest && fastest.id !== tightest.id) {
      cards += focusCardHtml(fastest, QM.t('focus.fastest'));
      count = 2;
    } else if (cpAlert) {
      cards += creditFocusCardHtml(cpAlert);
      count = 2;
    }

    var calm = !cpAlert && rows.every(function (row) {
      var w = row.binding;
      return w && w.state === 'ok' && (w.rate == null || w.tier === 'rest' || w.tier === 'light');
    });
    if (calm) {
      var next = rows.filter(function (row) { return row.binding && row.binding.resetText; })
        .sort(function (a, b) { return a.binding.resetMin - b.binding.resetMin; })[0];
      return '<div class="calm-line"><b>' + U.esc(QM.t('focus.calm')) + '</b>' +
        (next ? ' · ' + U.esc(U.fill(QM.t('focus.nextReset'), {
          a: next.label, w: next.binding.label || next.binding.key, t: next.binding.resetText
        })) : '') + '</div>' + (count ? '<div class="focus-row">' + cards + '</div>' : '');
    }
    return '<div class="focus-row">' + cards + '</div>';
  }

  /* ==========================================================================
   * 额度账本（纯周期性订阅额度，不包含重复余额行）
   * ========================================================================== */

  var COLUMNS = ['5h', '1w', '1m'];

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

  function emptyCell() { return '<div class="wcell" aria-hidden="true"></div>'; }

  function cellFor(row, key) {
    var w = row.windows.filter(function (x) { return x.key === key; })[0];
    return w ? QM.meter.cell(w) : emptyCell();
  }

  function rowHtml(row) {
    var S = QM.S;
    var expanded = S.expanded === row.id;
    var cells = cellFor(row, COLUMNS[0]) + cellFor(row, COLUMNS[1]) +
      (S.monthly ? cellFor(row, COLUMNS[2]) : emptyCell());

    var binding = row.binding;
    var rateHtml = '<div class="ledger-rate">' +
      '<div class="rate-label num" data-tier="' + U.esc(binding ? binding.tier : 'rest') + '">' +
      U.esc(binding && binding.rate != null ? binding.rateText : '—') + '</div>' +
      QM.chart.spark(binding && row.series[binding.key] ? row.series[binding.key].pts : [], rowColor(row)) +
      '</div>';

    var head = '<div class="ledger-row" role="button" tabindex="0" data-row="' + U.esc(row.id) + '"' +
      ' aria-expanded="' + (expanded ? 'true' : 'false') + '"' +
      ' aria-label="' + U.esc(row.label) + '">' +
      '<span class="ledger-spine" style="--acct:' + U.esc(rowColor(row)) + '"></span>' +
      '<div class="ledger-name"><b>' + U.esc(row.label) + '</b>' +
      '<span>' + U.esc(row.kind === 'group' ? QM.t('ledger.group') : row.reason || providerName(row.accountId)) + '</span></div>' +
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
    var facts = '';
    if (w) {
      facts += fact(QM.t('ledger.value'), w.remainingText || (w.pct == null ? '—' : F.percentText(w.pct) + '%'),
        w.state === 'critical' || w.state === 'exhausted' ? 'critical' : w.state === 'low' ? 'low' : null);
      facts += fact(QM.t('ledger.reset'), w.resetText ? '↻' + w.resetText : QM.t('common.unknown'),
        w.resetText ? null : 'muted');
      facts += fact(QM.t('ledger.resetAbs'), w.resetAbs || QM.t('common.unknown'), w.resetAbs ? null : 'muted');
      facts += fact(QM.t('ledger.rateTier'),
        (w.rate != null ? w.rateText : QM.t('common.unknown')) + ' · ' + tierLabel(w.tier),
        w.tier === 'extreme' ? 'critical' : w.tier === 'fast' ? 'low' : null);
      var forecast;
      if (w.predictMin == null) forecast = QM.t('ledger.forecastNone');
      else {
        forecast = '≈' + F.span(w.predictMin * 60000) + ' · ' +
          (w.resetMin != null && w.predictMin < w.resetMin ? QM.t('ledger.forecastEarly') : QM.t('ledger.forecastLate'));
      }
      facts += fact(QM.t('ledger.forecast'), forecast);
    }
    var observed = row.observedAt ? Date.parse(row.observedAt) : null;
    facts += fact(QM.t('ledger.sampledAt'), observed ? F.clock(observed) : QM.t('common.unknown'),
      observed ? null : 'muted');
    facts += fact(QM.t('ledger.source'), providerName(row.accountId));
    var cache = row.status === 'stale_cache'
      ? (w && w.state === 'cached' ? QM.t('ledger.cacheFresh') : QM.t('ledger.cacheStale'))
      : QM.t('ledger.cacheNone');
    facts += fact(QM.t('ledger.cache'), cache);

    var chartId = 'detail-chart-' + U.uid('x');
    pendingCharts.push({
      id: chartId,
      opts: {
        series: row.windows.map(function (win) {
          return {
            id: row.id + ':' + win.key,
            label: win.label || win.key,
            color: rowColor(row),
            pts: (row.series[win.key] && row.series[win.key].pts) || [],
            forecast: (row.series[win.key] && row.series[win.key].forecast) || null,
            exhaustAt: (row.series[win.key] && row.series[win.key].exhaustAt) || null
          };
        }),
        now: S.now,
        threshold: S.settings.watch,
        height: 180,
        emptyText: QM.t('trend.noHistory')
      }
    });

    return '<div class="detail-wrap is-open"><div class="detail-inner"><div class="detail">' +
      '<div><h4>' + U.esc(QM.t('ledger.facts')) + '</h4><div class="facts">' + facts + '</div>' +
      '<div class="detail-actions">' +
      '<button type="button" class="btn btn-sm" data-display-toggle="' + U.esc(row.id) + '">' +
      U.esc(row.widget ? QM.t('ledger.hideInWidget') : QM.t('ledger.showInWidget')) + '</button>' +
      '<button type="button" class="btn btn-sm" data-goto-account="' + U.esc(row.accountId) + '">' +
      U.esc(QM.t('ledger.gotoAccount')) + '</button>' +
      '</div></div>' +
      '<div><h4>' + U.esc(QM.t('ledger.trend')) + '</h4><div id="' + chartId + '"></div></div>' +
      '</div></div></div>';
  }

  function ledgerHtml() {
    var S = QM.S;
    var rows = cyclicalRows();
    if (!rows.length) {
      var hasOthers = balanceRows().length > 0 || C().pools().some(C().isActivePool);
      return '<div class="empty"><b>' + U.esc(hasOthers
        ? QM.tr('暂无周期性订阅额度', 'No cyclical subscription quotas yet')
        : QM.t('ledger.empty')) + '</b>' +
        (hasOthers ? '<p class="note">' + U.esc(QM.tr(
          '账户余额与积分池已归入右侧「积分池与余额」卡片。',
          'Account balances and credit pools are grouped in Credit pools & balances on the right.')) + '</p>' : '') +
        '<button type="button" class="btn btn-primary" data-goto-accounts="1">' +
        U.esc(QM.t('ledger.emptyAction')) + '</button></div>';
    }
    var head = '<div class="ledger-head" role="row">' +
      '<span></span><span>' + U.esc(QM.t('ledger.account')) + '</span>' +
      '<span>5h</span><span>1w</span>' +
      (S.monthly ? '<span>1m</span>' : '<span></span>') +
      '<span>' + U.esc(QM.t('ledger.rate')) + '</span><span></span></div>';
    return '<div class="ledger" data-monthly="' + (S.monthly ? 'on' : 'off') + '">' + head +
      rows.map(rowHtml).join('') + '</div>';
  }

  /* ==========================================================================
   * 趋势卡（右侧顶部）
   * ========================================================================== */

  function trendHtml() {
    var S = QM.S;
    var keys = ['5h', '1w'];
    var rows = cyclicalRows();
    var available = keys.filter(function (key) {
      return rows.some(function (row) {
        return row.windows.some(function (w) { return w.key === key; });
      });
    });
    if (available.indexOf(S.trendWindow) < 0) S.trendWindow = available[0] || '5h';
    var seg = '<div class="seg" role="group" aria-label="' + U.esc(QM.t('trend.window')) + '">' +
      available.map(function (key) {
        return '<button type="button" data-trend-window="' + key + '" aria-pressed="' +
          (S.trendWindow === key ? 'true' : 'false') + '">' + key + '</button>';
      }).join('') + '</div>';

    var series = rows.filter(function (row) {
      return row.windows.some(function (w) { return w.key === S.trendWindow; });
    }).map(function (row) {
      var src = row.series[S.trendWindow] || {};
      return {
        id: row.id,
        label: row.short || row.label,
        color: rowColor(row),
        pts: src.pts || [],
        forecast: src.forecast || null,
        exhaustAt: src.exhaustAt || null
      };
    });

    var chartId = 'trend-chart';
    pendingCharts.push({
      id: chartId,
      opts: { series: series, now: S.now, threshold: S.settings.watch, height: 220, emptyText: QM.t('trend.empty') }
    });

    return '<div class="card-head"><h2 class="card-title">' + U.esc(QM.t('trend.title')) + '</h2>' +
      '<span class="spacer"></span>' + seg + '</div>' +
      '<div id="' + chartId + '"></div>';
  }

  /* ==========================================================================
   * 统一「积分池与余额」卡片（右侧，位于趋势下方）
   * ========================================================================== */

  function overviewPools() {
    var all = C().pools();
    var active = all.filter(C().isActivePool);
    return active;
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
      : '<p class="note">' + U.esc(QM.t('cp.empty')) + '</p>';

    var addHtml = addable.length
      ? '<div class="cp-add-row">' +
        '<span class="note">' + U.esc(QM.t('cp.addPool')) + '</span>' +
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
        return '<div class="cp-balance-row' + (changed ? ' is-flash' : '') + '">' +
          '<div class="cp-identity">' +
          '<span class="cp-dot" style="--cp-accent:' + U.esc(rowColor(row)) + '" aria-hidden="true"></span>' +
          '<b>' + U.esc(row.label) + '</b></div>' +
          '<b class="num">' + U.esc(text) + '</b></div>';
      }).join('');
      balancesHtml = '<div class="cp-section-label">' + U.esc(QM.t('cp.balancesSection')) + '</div>' +
        '<div class="cp-balances">' + rowsHtml + '</div>' +
        '<p class="note">' + U.esc(QM.t('ledger.balanceNote')) + '</p>';
    }

    return '<section class="card" aria-label="' + U.esc(QM.t('cp.title')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(QM.t('cp.title')) + '</h2></div>' +
      '<div class="cp-list">' + poolsBody + addHtml + balancesHtml + '</div>' +
      '</section>';
  }

  /* ==========================================================================
   * 总览页主渲染
   * ========================================================================== */

  function render(el) {
    var S = QM.S;
    pendingCharts = [];
    var monthly = QM.anyMonthly() || cyclicalRows().some(function (r) { return r.hasMonthly; });

    el.innerHTML = '<div class="page-head"><h1 class="page-title">' + U.esc(QM.t('tab.overview')) + '</h1>' +
      '<span class="page-sub">' + U.esc(QM.t('sample.pill')) + ' · ' + U.esc(F.clock(S.now)) + '</span></div>' +
      focusHtml() +
      '<div class="overview">' +
      '<div class="overview-col"><section class="card" aria-label="' + U.esc(QM.t('ledger.title')) + '">' +
      '<div class="card-head"><h2 class="card-title">' + U.esc(QM.t('ledger.title')) + '</h2>' +
      '<span class="spacer"></span>' +
      '<div class="ledger-tools">' +
      (monthly
        ? '<button type="button" class="switch" role="switch" data-toggle="monthly" aria-checked="' +
          (S.monthly ? 'true' : 'false') + '" aria-label="' + U.esc(QM.t('ledger.monthly')) + '"></button>' +
          '<span class="note">' + U.esc(QM.t('ledger.monthly')) + '</span>'
        : '') +
      '<button type="button" class="switch" role="switch" data-toggle="onlyWidget" aria-checked="' +
      (S.onlyWidget ? 'true' : 'false') + '" aria-label="' + U.esc(QM.t('ledger.onlyWidget')) + '"></button>' +
      '<span class="note">' + U.esc(QM.t('ledger.onlyWidget')) + '</span>' +
      '</div></div>' + ledgerHtml() + '</section></div>' +
      '<div class="overview-right">' +
      '<section class="card" aria-label="' + U.esc(QM.t('trend.title')) + '">' + trendHtml() + '</section>' +
      creditPoolsCardHtml() +
      '</div>' +
      '</div>';

    pendingCharts.forEach(function (item) {
      var host = document.getElementById(item.id);
      if (host) QM.chart.render(host, item.opts);
    });
    pendingCharts = [];
  }

  function reflow() {
    if (QM.S.page !== 'overview') return;
    var el = document.getElementById('page-overview');
    if (el && !el.hidden) render(el);
  }

  function toggleRow(id) {
    QM.S.expanded = QM.S.expanded === id ? null : id;
    QM.render();
    var again = document.querySelector('[data-row="' + id.replace(/"/g, '\\"') + '"]');
    if (again) again.focus({ preventScroll: true });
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
          text: QM.t('toast.failed') + (QM.S.commandError ? ' · ' + QM.S.commandError : ''),
          kind: 'error'
        });
      }
      QM.render();
    });
  }

  function onPointerDown(event) {
    if (event.button != null && event.button !== 0) return;
    if (event.target.closest('button, a, input, textarea, select')) return;
    var row = event.target.closest('.ledger-row');
    if (!row || !row.parentNode) return;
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
    window.addEventListener('pointermove', onPointerMove);
    window.addEventListener('pointerup', function () { endDrag(true); });
    window.addEventListener('pointercancel', function () { endDrag(false); });
    document.addEventListener('keydown', function (event) {
      if (event.key === 'Escape' && drag) endDrag(false);
    });
  }

  function wire(el) {
    wireDrag(el);
    wirePoolEvents(el);
    el.addEventListener('click', function (event) {
      if (Date.now() - dragEndedAt < 350) return;

      var cpFocus = event.target.closest('[data-cp-focus]');
      if (cpFocus) {
        var mode = cpFocus.getAttribute('data-cp-focus');
        var pid = cpFocus.getAttribute('data-pool-id');
        if (mode === 'signin') {
          QM.api.syncCreditPool(pid, true).then(function (ok) {
            if (!ok) QM.toast({ text: QM.S.commandError || QM.t('toast.failed'), kind: 'error' });
          });
        } else {
          QM.S.expandedPools[pid] = true;
          QM.render();
          var card = document.getElementById('cp-card-' + pid);
          if (card && card.scrollIntoView) card.scrollIntoView({ behavior: 'smooth', block: 'nearest' });
        }
        return;
      }

      var toggle = event.target.closest('[data-toggle]');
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
      var open = event.target.closest('[data-row-open]');
      if (open) { toggleRow(open.getAttribute('data-row-open')); return; }
      var display = event.target.closest('[data-display-toggle]');
      if (display) {
        var id = display.getAttribute('data-display-toggle');
        var row = (QM.view || []).filter(function (r) { return r.id === id; })[0];
        if (row) {
          QM.api.setDisplay(id, 'widget', !row.widget).then(function (ok) {
            if (!ok) QM.toast({ text: QM.t('toast.failed'), kind: 'error' });
          });
        }
        return;
      }
      var gotoAccount = event.target.closest('[data-goto-account]');
      if (gotoAccount) {
        QM.S.poolId = null;
        QM.S.accountId = gotoAccount.getAttribute('data-goto-account');
        QM.pages.show('accounts');
        return;
      }
      if (event.target.closest('[data-goto-accounts]')) { QM.pages.show('accounts'); return; }
      var trendBtn = event.target.closest('[data-trend-window]');
      if (trendBtn) {
        QM.S.trendWindow = trendBtn.getAttribute('data-trend-window');
        QM.render();
        return;
      }
      var rowEl = event.target.closest('[data-row]');
      if (rowEl && !event.target.closest('button')) toggleRow(rowEl.getAttribute('data-row'));
    });

    el.addEventListener('keydown', function (event) {
      var rowEl = event.target.closest('[data-row]');
      if (!rowEl || event.target !== rowEl) return;
      if (event.key === 'Enter' || event.key === ' ') {
        event.preventDefault();
        toggleRow(rowEl.getAttribute('data-row'));
      }
    });
  }

  QM.pageOverview = { render: render, wire: wire, reflow: reflow };
  QM.pages.register('overview', QM.pageOverview);
})();
