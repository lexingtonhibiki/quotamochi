// Read only rendered credit-grant rows & sanitized visible org name. No secrets, storage, or transport.
(function readCredits(opts) {
  'use strict';

  const HOST_ID = 'quotamochi-credit-reader-host';
  const STATE_KEY = Symbol.for('__quotamochi_credit_reader_state_v1__');
  const MAX_MINOR_PER_LOT = 4294967295;
  const MAX_ORG_LEN = 64;

  const HEADERS = [
    /^(received|received date|接收日期|收到日期|获得日期|发放日期|领取日期|接收时间|收到|接收|获得|已收到|已接收|已获得|获取时间|領取日期|收到時間|接收時間)$/i,
    /^(state|status|状态|狀態)$/i,
    /^(balance|余额|餘額)$/i,
    /^(expires|expiration date|到期|有效期|到期日期|过期日期|到期时间|过期时间|过期|失效时间|到期日|到期時間|過期時間)$/i
  ];

  const INACTIVE_STATE_RE = /^(inactive|expired|已失效|未激活|已过期|已停用|不可用|非活动|非活跃|未启用|未啟用|已過期)$/i;
  const ACTIVE_STATE_RE = /^(available|可用|可使用|有效|可用中)$/i;
  const EXPLICIT_PERPETUAL_RE = /^(never|no expiration|永不过期|永久|无期限|永不過期)$/i;
  const DASH_NO_DATE_RE = /^[-–—]$/;
  const EMPTY_STATE_RE = /^(no (active )?(credit )?grants?( found| available| yet)?|you (currently )?have no (credit )?grants?|暂无(可用)?赠金(记录)?|没有(可用)?赠金(记录)?|无(可用)?赠金(记录)?|尚無(可用)?贈金)\.?$/i;

  const AUTH_HOSTS = new Set([
    'auth.openai.com',
    'auth0.openai.com',
    'login.openai.com',
    'accounts.google.com',
    'login.microsoftonline.com',
    'appleid.apple.com'
  ]);
  const AUTH_PATH_RE = /(?:^|\/)(?:u\/)?(?:log-?in|sign-?in|oauth2?|authorize|sso)(?:\/|$)/i;

  const GENERIC_ORG_RE = /^(settings|billing|credit grants?|grants?|overview|usage|limits?|members?|projects?|api keys?|organization|organizations|org|switch organization|select organization|profile|account|dashboard|home|docs|documentation|help|support|log ?in|sign ?in|log ?out|sign ?out|default project|all projects|设置|账单|计费|赠金|概览|用量|组织|当前组织|切换组织|选择组织|个人资料|账号|控制台|帮助|登录|退出|退出登录|默认项目|所有项目)$/i;
  const SECRET_OR_ID_RE = /(?:^|[\s:/_-])(?:sk-[A-Za-z0-9_-]{4,}|sess-[A-Za-z0-9_-]{4,}|org-[A-Za-z0-9]{8,}\b|proj_[A-Za-z0-9]{6,}\b|user-[A-Za-z0-9]{8,}\b|(?:pk|rk|ak)_[A-Za-z0-9]{6,}\b|bearer\s+[A-Za-z0-9._-]{6,})/i;
  const MONTH_MAP = {
    jan: 1, january: 1,
    feb: 2, february: 2,
    mar: 3, march: 3,
    apr: 4, april: 4,
    may: 5,
    jun: 6, june: 6,
    jul: 7, july: 7,
    aug: 8, august: 8,
    sep: 9, sept: 9, september: 9,
    oct: 10, october: 10,
    nov: 11, november: 11,
    dec: 12, december: 12
  };

  function normText(raw) {
    return String(raw == null ? '' : raw).trim().replace(/\s+/g, ' ');
  }

  function visible(node) {
    if (!node || typeof node.getClientRects !== 'function') return false;
    const rects = node.getClientRects();
    if (!rects || !rects.length) return false;
    if (typeof getComputedStyle === 'function') {
      const style = getComputedStyle(node);
      if (style && (style.visibility !== 'visible' || style.display === 'none')) return false;
    }
    if (typeof node.closest === 'function') {
      if (node.closest('[hidden],[aria-hidden="true"]')) return false;
      if (node.closest('#' + HOST_ID)) return false;
    }
    return true;
  }

  function cells(row) {
    return Array.from(row.querySelectorAll('th,td,[role=columnheader],[role=cell],[role=gridcell]'))
      .filter(visible)
      .map(cell => normText(cell.innerText != null ? cell.innerText : cell.textContent));
  }

  function parseDate(text) {
    const iso = /^(\d{4})[-年/.] *(\d{1,2})[-月/.] *(\d{1,2})日?$/.exec(text);
    const en = /^([a-z]{3,9})\.? (\d{1,2}),? (\d{4})$/i.exec(text);
    const us = /^(\d{1,2})\/(\d{1,2})\/(\d{4})$/.exec(text);
    let y, m, d;
    if (iso) {
      [, y, m, d] = iso;
    } else if (en) {
      const month = MONTH_MAP[en[1].toLowerCase()];
      if (!month) return null;
      [y, m, d] = [en[3], month, en[2]];
    } else if (us && document.documentElement && String(document.documentElement.lang || '').toLowerCase() === 'en-us') {
      [, m, d, y] = us;
    } else {
      return null;
    }
    const value = [y, String(m).padStart(2, '0'), String(d).padStart(2, '0')].join('-');
    const instant = Date.parse(value + 'T00:00:00Z');
    return Number.isFinite(instant) && new Date(instant).toISOString().slice(0, 10) === value ? value : null;
  }

  function parseCents(text) {
    const parts = /^(?:(?:US)?\$|USD)?(\d+|\d{1,3}(?:,\d{3})+)(?:\.(\d{1,2}))?(?:USD|美元)?$/i.exec(text.replace(/\s/g, ''));
    if (!parts) return null;
    const value = Number(parts[1].replace(/,/g, '') + (parts[2] || '').padEnd(2, '0'));
    return Number.isSafeInteger(value) && value <= MAX_MINOR_PER_LOT ? value : null;
  }

  function sanitizeOrgName(raw) {
    if (typeof raw !== 'string') return null;
    const cleaned = raw
      .replace(/[\u0000-\u001f\u007f-\u009f\u200b-\u200f\ufeff]/g, ' ')
      .replace(/\s+/g, ' ')
      .trim();
    if (!cleaned || cleaned.length > MAX_ORG_LEN) return null;
    if (cleaned.includes('@') || /https?:\/\//i.test(cleaned)) return null;
    if (SECRET_OR_ID_RE.test(cleaned) || /[A-Za-z0-9_-]{24,}/.test(cleaned)) return null;
    if (/^[\s$€£¥￥.,0-9/%+\-–—:#()[\]]+$/.test(cleaned)) return null;
    if (GENERIC_ORG_RE.test(cleaned)) return null;
    return cleaned;
  }

  function extractOrgCandidateText(node) {
    if (!node || !visible(node)) return null;
    const attrName = typeof node.getAttribute === 'function' ? node.getAttribute('data-org-name') : null;
    if (attrName) {
      const fromAttr = sanitizeOrgName(attrName);
      if (fromAttr) return fromAttr;
    }
    const rawText = String(node.innerText != null ? node.innerText : (node.textContent || ''));
    const lines = rawText
      .split(/\r?\n/)
      .map(s => s.trim())
      .filter(Boolean);
    if (lines.length > 1) {
      for (const line of lines) {
        if (line.length === 1 && /^[A-Za-z0-9]$/.test(line)) continue;
        const ok = sanitizeOrgName(line);
        if (ok) return ok;
      }
      return null;
    }
    if (node.children && node.children.length > 1) {
      const parts = Array.from(node.children)
        .filter(visible)
        .map(el => normText(el.innerText != null ? el.innerText : el.textContent))
        .filter(Boolean);
      if (parts.length > 1) {
        for (const part of parts) {
          if (part.length === 1 && /^[A-Za-z0-9]$/.test(part)) continue;
          const ok = sanitizeOrgName(part);
          if (ok) return ok;
        }
      }
    }
    return sanitizeOrgName(rawText);
  }

  function detectOrganization() {
    const primarySelectors = [
      '[data-org-name]',
      '[data-testid*="org-switcher" i]',
      '[data-testid*="organization-switcher" i]',
      '[data-testid*="org-selector" i]',
      '[data-testid*="organization-name" i]',
      '[data-testid*="org-name" i]',
      'header button[aria-label*="organization" i]',
      'nav button[aria-label*="organization" i]',
      'header [role="combobox"][aria-label*="organization" i]',
      'nav [role="combobox"][aria-label*="organization" i]',
      'button[aria-haspopup="listbox"][aria-label*="organization" i]',
      'button[aria-haspopup="menu"][aria-label*="organization" i]',
      'header button[aria-label*="组织"]',
      'nav button[aria-label*="组织"]'
    ];
    for (const sel of primarySelectors) {
      let nodes;
      try {
        nodes = document.querySelectorAll(sel);
      } catch (_) {
        continue;
      }
      for (const node of Array.from(nodes)) {
        const name = extractOrgCandidateText(node);
        if (name) return name;
      }
    }

    // Fallback: labeled Organization / 组织 pair in header/nav/aside/banner
    let containers;
    try {
      containers = document.querySelectorAll('header,nav,aside,[role="banner"]');
    } catch (_) {
      containers = [];
    }
    for (const container of Array.from(containers)) {
      if (!visible(container)) continue;
      const leaves = Array.from(container.querySelectorAll('span,div,p,dt,label')).filter(visible);
      for (const leaf of leaves) {
        const label = normText(leaf.innerText != null ? leaf.innerText : leaf.textContent);
        if (/^(organization|org|当前组织|组织)$/i.test(label) && leaf.nextElementSibling) {
          const name = extractOrgCandidateText(leaf.nextElementSibling);
          if (name) return name;
        }
      }
    }
    return null;
  }

  function detectAuthUrl() {
    if (typeof location === 'undefined' || !location) return null;
    const host = String(location.hostname || '').toLowerCase();
    const path = String(location.pathname || '').toLowerCase();
    if (!host) return null;
    if (AUTH_HOSTS.has(host) || host.endsWith('.auth0.com')) return host;
    if (AUTH_PATH_RE.test(path)) return host;
    return null;
  }

  function detectInlineLogin() {
    let inputs;
    try {
      inputs = document.querySelectorAll('input[type="password"]');
    } catch (_) {
      inputs = [];
    }
    for (const input of Array.from(inputs)) {
      if (visible(input)) {
        const host = (typeof location !== 'undefined' && location && location.hostname)
          ? String(location.hostname).toLowerCase()
          : '';
        return host || 'auth';
      }
    }
    let actions;
    try {
      actions = document.querySelectorAll('button,a,[role="button"]');
    } catch (_) {
      actions = [];
    }
    let hasLoginAction = false;
    for (const el of Array.from(actions)) {
      if (!visible(el)) continue;
      const text = normText(el.innerText != null ? el.innerText : el.textContent);
      if (/^(log ?in|sign ?in|continue with google|continue with microsoft|continue with apple|登录|重新登录)$/i.test(text)) {
        hasLoginAction = true;
        break;
      }
    }
    if (!hasLoginAction) return null;
    let headings;
    try {
      headings = document.querySelectorAll('h1,h2,h3,[role="heading"]');
    } catch (_) {
      headings = [];
    }
    for (const h of Array.from(headings)) {
      if (!visible(h)) continue;
      const text = normText(h.innerText != null ? h.innerText : h.textContent);
      if (/^(welcome back|log ?in|sign ?in|sign in to|log in to|登录|欢迎回来)/i.test(text)) {
        const host = (typeof location !== 'undefined' && location && location.hostname)
          ? String(location.hostname).toLowerCase()
          : '';
        return host || 'auth';
      }
    }
    return null;
  }

  function hasExplicitEmptyState(table) {
    let container = table.parentElement;
    for (let depth = 0; depth < 2 && container; depth += 1, container = container.parentElement) {
      if (container.getAttribute && container.getAttribute('aria-busy') === 'true') return false;
      if (typeof container.querySelector === 'function' && container.querySelector('[aria-busy="true"],[role="progressbar"]')) {
        return false;
      }
      const candidates = Array.from(container.querySelectorAll('p,div,span,td')).filter(visible);
      for (const el of candidates) {
        if (typeof el.querySelector === 'function' && el.querySelector('table,[role=table],[role=grid]')) continue;
        const text = normText(el.innerText != null ? el.innerText : el.textContent);
        if (text.length <= 80 && EMPTY_STATE_RE.test(text)) return true;
      }
    }
    return false;
  }

  function parseGrantTable() {
    const tables = Array.from(document.querySelectorAll('table,[role=table],[role=grid]')).filter(visible);
    let found = null;
    for (const table of tables) {
      const rows = Array.from(table.querySelectorAll('tr,[role=row]')).filter(visible).map(cells);
      if (!rows.length || rows[0].length !== 4) continue;
      const cols = HEADERS.map(re => rows[0].findIndex(label => re.test(label.toLowerCase())));
      if (cols.includes(-1)) continue;
      if (found) return { kind: 'invalid', detail: 'duplicate_grant_table' };
      if (table.getAttribute('aria-busy') === 'true') return { kind: 'loading' };
      if (rows.length === 1) {
        if (hasExplicitEmptyState(table)) {
          found = { lots: [], totalMinor: 0, remainingMinor: 0 };
          continue;
        }
        return { kind: 'loading' };
      }
      if (rows.length === 2 && rows[1].length === 1 && EMPTY_STATE_RE.test(rows[1][0])) {
        found = { lots: [], totalMinor: 0, remainingMinor: 0 };
        continue;
      }
      const lots = [];
      let totalMinor = 0;
      let remainingMinor = 0;
      for (const row of rows.slice(1)) {
        if (row.length !== 4) return { kind: 'invalid', detail: 'unexpected_column_count' };
        const [received, state, balance, expires] = cols.map(i => row[i]);
        if (INACTIVE_STATE_RE.test(state)) continue;
        if (!ACTIVE_STATE_RE.test(state)) return { kind: 'invalid', detail: 'unknown_grant_state' };
        const pair = balance.split(/[／/]/);
        if (pair.length !== 2 || !/(\$|USD|美元)/i.test(balance)) {
          return { kind: 'invalid', detail: 'invalid_currency_pair' };
        }
        const [lotRemaining, lotTotal] = pair.map(parseCents);
        const receivedOn = parseDate(received);
        const perpetual = EXPLICIT_PERPETUAL_RE.test(expires);
        const dashNoDate = DASH_NO_DATE_RE.test(expires);
        const expiresOn = (perpetual || dashNoDate) ? null : parseDate(expires);
        if (
          lotRemaining == null ||
          !lotTotal ||
          lotRemaining > lotTotal ||
          !receivedOn ||
          (!perpetual && !dashNoDate && (!expiresOn || expiresOn < receivedOn))
        ) {
          return { kind: 'invalid', detail: 'invalid_grant_row' };
        }
        totalMinor += lotTotal;
        remainingMinor += lotRemaining;
        if (!Number.isSafeInteger(totalMinor) || !Number.isSafeInteger(remainingMinor)) {
          return { kind: 'invalid', detail: 'balance_overflow' };
        }
        lots.push({
          source: 'grant',
          totalMinor: lotTotal,
          remainingMinor: lotRemaining,
          receivedOn,
          expiresOn,
          perpetual
        });
      }
      found = { lots, totalMinor, remainingMinor };
    }
    if (!found) return { kind: 'loading' };
    return {
      kind: 'ok',
      lots: found.lots,
      totalMinor: found.totalMinor,
      remainingMinor: found.remainingMinor
    };
  }

  function formatUsd(minor) {
    const whole = Math.floor(minor / 100);
    const frac = String(minor % 100).padStart(2, '0');
    return '$' + String(whole).replace(/\B(?=(\d{3})+(?!\d))/g, ',') + '.' + frac;
  }

  function getHost() {
    return typeof document.getElementById === 'function' ? document.getElementById(HOST_ID) : null;
  }

  function removePill() {
    const host = getHost();
    if (host && host.parentNode) {
      host.parentNode.removeChild(host);
    }
  }

  function ensurePill() {
    let host = getHost();
    if (host && host[STATE_KEY]) return host;
    const mountRoot = document.documentElement || document.body;
    if (!mountRoot || typeof document.createElement !== 'function') return null;

    host = document.createElement('div');
    host.id = HOST_ID;
    host.setAttribute('data-quotamochi-pill', '1');
    host.style.cssText = 'position:fixed;top:64px;right:20px;z-index:2147483647;pointer-events:auto;max-width:348px;';

    const shadow = typeof host.attachShadow === 'function' ? host.attachShadow({ mode: 'open' }) : host;

    const style = document.createElement('style');
    style.textContent = [
      ':host{all:initial;font-family:-apple-system,BlinkMacSystemFont,"Segoe UI","Microsoft YaHei UI",sans-serif;}',
      '.card{box-sizing:border-box;width:332px;padding:12px 14px;border-radius:14px;background:rgba(255,255,255,.96);color:#17181B;border:1px solid rgba(16,163,127,.30);box-shadow:0 10px 28px rgba(15,23,42,.15),0 1px 3px rgba(15,23,42,.08);backdrop-filter:blur(12px);}',
      '.card.collapsed{width:auto;padding:8px 12px;}',
      '.top{display:flex;align-items:center;gap:8px;justify-content:space-between;}',
      '.brand{display:flex;align-items:center;gap:6px;min-width:0;font-size:12px;font-weight:600;color:#17181B;}',
      '.dot{width:8px;height:8px;border-radius:999px;background:#10A37F;flex:none;box-shadow:0 0 0 3px rgba(16,163,127,.16);}',
      '.org{max-width:130px;overflow:hidden;text-overflow:ellipsis;white-space:nowrap;font-size:11px;font-weight:600;color:#0D8568;background:rgba(16,163,127,.11);padding:2px 7px;border-radius:999px;}',
      '.right{display:flex;align-items:center;gap:6px;flex:none;}',
      '.amt{font-variant-numeric:tabular-nums;font-size:13px;font-weight:700;color:#17181B;}',
      '.toggle{border:none;background:rgba(23,24,27,.06);color:#52555E;width:22px;height:22px;border-radius:6px;cursor:pointer;font-size:13px;line-height:1;display:inline-flex;align-items:center;justify-content:center;}',
      '.toggle:hover{background:rgba(23,24,27,.12);}',
      '.body{margin-top:9px;display:flex;flex-direction:column;gap:8px;}',
      '.card.collapsed .body{display:none;}',
      '.summary{font-size:12px;line-height:1.4;color:#4B4F58;}',
      '.btn{width:100%;border:none;border-radius:10px;padding:9px 12px;background:#10A37F;color:#FFFFFF;font-size:12.5px;font-weight:600;cursor:pointer;text-align:center;line-height:1.35;transition:background .15s ease;display:flex;flex-direction:column;gap:2px;align-items:center;}',
      '.btn-sub{font-size:11px;font-weight:500;opacity:.92;}',
      '.btn:hover:not(:disabled){background:#0D8C6D;}',
      '.btn:disabled{opacity:.72;cursor:default;}',
      '.note{font-size:11px;line-height:1.35;color:#6B707B;}',
      '@media(prefers-color-scheme:dark){.card{background:rgba(24,26,31,.95);color:#ECEEF2;border-color:rgba(52,211,168,.32);box-shadow:0 12px 30px rgba(0,0,0,.42);}.brand,.amt{color:#ECEEF2;}.org{color:#34D3A8;background:rgba(52,211,168,.15);}.toggle{background:rgba(255,255,255,.08);color:#B8BDC7;}.summary{color:#B8BDC7;}.note{color:#9197A4;}}'
    ].join('');

    const card = document.createElement('div');
    card.className = 'card';

    const top = document.createElement('div');
    top.className = 'top';

    const brand = document.createElement('div');
    brand.className = 'brand';

    const dot = document.createElement('span');
    dot.className = 'dot';

    const title = document.createElement('span');
    title.textContent = 'QuotaMochi';

    const orgBadge = document.createElement('span');
    orgBadge.className = 'org';
    orgBadge.style.display = 'none';

    brand.appendChild(dot);
    brand.appendChild(title);
    brand.appendChild(orgBadge);

    const right = document.createElement('div');
    right.className = 'right';

    const amt = document.createElement('span');
    amt.className = 'amt';

    const toggle = document.createElement('button');
    toggle.type = 'button';
    toggle.className = 'toggle';
    toggle.textContent = '−';
    toggle.setAttribute('aria-label', 'Toggle QuotaMochi sync pill');

    right.appendChild(amt);
    right.appendChild(toggle);
    top.appendChild(brand);
    top.appendChild(right);

    const body = document.createElement('div');
    body.className = 'body';

    const summary = document.createElement('div');
    summary.className = 'summary';

    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'btn';
    btn.setAttribute('data-quotamochi-confirm', '1');
    btn.setAttribute('title', 'Grants detected · Confirm org & sync');

    const btnZh = document.createElement('span');
    btnZh.textContent = '检测到当前组织赠金表 · 点击确认并同步';
    const btnEn = document.createElement('span');
    btnEn.className = 'btn-sub';
    btnEn.textContent = 'Grants detected · Confirm org & sync';
    btn.appendChild(btnZh);
    btn.appendChild(btnEn);

    const note = document.createElement('div');
    note.className = 'note';
    note.textContent = '可先在页面切换组织或重新登录 · Switch org or re-login first if needed';

    body.appendChild(summary);
    body.appendChild(btn);
    body.appendChild(note);

    card.appendChild(top);
    card.appendChild(body);
    shadow.appendChild(style);
    shadow.appendChild(card);

    const state = {
      confirmed: null,
      collapsed: false,
      els: { card, orgBadge, amt, summary, btn, btnZh, btnEn, toggle }
    };

    toggle.addEventListener('click', function onToggle(ev) {
      if (ev && ev.isTrusted === false) return;
      state.collapsed = !state.collapsed;
      if (state.collapsed) {
        card.classList.add('collapsed');
        toggle.textContent = '+';
      } else {
        card.classList.remove('collapsed');
        toggle.textContent = '−';
      }
    });

    btn.addEventListener('click', function onConfirm(ev) {
      if (ev && ev.isTrusted === false) return;
      const fresh = parseGrantTable();
      if (fresh.kind !== 'ok') {
        removePill();
        return;
      }
      const freshOrg = detectOrganization();
      state.confirmed = {
        status: 'ok',
        organization: freshOrg,
        totalMinor: fresh.totalMinor,
        remainingMinor: fresh.remainingMinor,
        lots: fresh.lots
      };
      btn.disabled = true;
      btnZh.textContent = '正在同步…';
      btnEn.textContent = 'Syncing...';
    });

    host[STATE_KEY] = state;
    mountRoot.appendChild(host);
    return host;
  }

  function updatePill(snapshot) {
    const host = ensurePill();
    if (!host || !host[STATE_KEY]) return;
    const { els } = host[STATE_KEY];
    if (snapshot.organization) {
      els.orgBadge.textContent = snapshot.organization;
      els.orgBadge.style.display = 'inline-block';
    } else {
      els.orgBadge.textContent = '';
      els.orgBadge.style.display = 'none';
    }
    els.amt.textContent = formatUsd(snapshot.remainingMinor);
    const count = snapshot.lots.length;
    const orgPrefix = snapshot.organization ? snapshot.organization + ' · ' : '';
    els.summary.textContent =
      orgPrefix +
      'Grants detected · ' +
      count +
      (count === 1 ? ' active lot' : ' active lots') +
      ' (' +
      formatUsd(snapshot.remainingMinor) +
      ' / ' +
      formatUsd(snapshot.totalMinor) +
      ')';
    if (!host[STATE_KEY].confirmed) {
      els.btn.disabled = false;
      els.btnZh.textContent = '检测到当前组织赠金表 · 点击确认并同步';
      els.btnEn.textContent = 'Grants detected · Confirm org & sync';
    }
  }

  try {
    const interactive = Boolean(opts && opts.interactive);
    const authUrlHost = detectAuthUrl();
    if (authUrlHost) {
      removePill();
      return { status: 'auth', authHost: authUrlHost };
    }

    const existingHost = getHost();
    if (interactive && existingHost && existingHost[STATE_KEY] && existingHost[STATE_KEY].confirmed) {
      const payload = existingHost[STATE_KEY].confirmed;
      existingHost[STATE_KEY].confirmed = null;
      return payload;
    }

    const parsed = parseGrantTable();
    if (parsed.kind === 'ok') {
      const organization = detectOrganization();
      const snapshot = {
        status: interactive ? 'awaiting_confirm' : 'ok',
        organization,
        totalMinor: parsed.totalMinor,
        remainingMinor: parsed.remainingMinor,
        lots: parsed.lots
      };
      if (interactive) {
        updatePill(snapshot);
      } else {
        removePill();
      }
      return snapshot;
    }

    if (parsed.kind === 'invalid') {
      removePill();
      return { status: 'invalid', detail: parsed.detail };
    }

    const inlineAuthHost = detectInlineLogin();
    if (inlineAuthHost) {
      removePill();
      return { status: 'auth', authHost: inlineAuthHost };
    }

    removePill();
    return { status: 'loading' };
  } catch (_) {
    return { status: 'loading' };
  }
})(typeof __QM_READER_OPTS__ !== 'undefined' ? __QM_READER_OPTS__ : undefined)
