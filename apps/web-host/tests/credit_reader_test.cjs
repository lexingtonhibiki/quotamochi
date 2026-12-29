'use strict';

// Standalone zero-dependency Node tests for apps/web-host/ui/credit-reader.js.
// Uses strictly synthetic fixture data (zero real user data).

const test = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');

const READER_PATH = path.join(__dirname, '..', 'ui', 'credit-reader.js');
const READER_SRC = fs.readFileSync(READER_PATH, 'utf8');

// Minimal spec-faithful DOM shim for exercising credit-reader.js without external deps.
class MockClassList {
  constructor(el) {
    this.el = el;
    this.set = new Set();
  }
  add(...names) {
    for (const n of names) this.set.add(n);
    this.el._attrs.set('class', Array.from(this.set).join(' '));
  }
  remove(...names) {
    for (const n of names) this.set.delete(n);
    this.el._attrs.set('class', Array.from(this.set).join(' '));
  }
  contains(name) {
    return this.set.has(name);
  }
}

class MockElement {
  constructor(tagName, ownerDocument, attrs = {}, text = '') {
    this.tagName = tagName.toUpperCase();
    this.ownerDocument = ownerDocument;
    this.parentNode = null;
    this.children = [];
    this._attrs = new Map();
    this._text = text;
    this._listeners = new Map();
    this.style = { cssText: '', display: '', visibility: 'visible' };
    this.disabled = false;
    this.shadowRoot = null;
    this.classList = new MockClassList(this);
    this._rectCount = 1;
    for (const [k, v] of Object.entries(attrs)) {
      this.setAttribute(k, v);
    }
  }

  get parentElement() {
    return this.parentNode && this.parentNode.tagName ? this.parentNode : null;
  }

  get id() {
    return this._attrs.get('id') || '';
  }
  set id(val) {
    this.setAttribute('id', String(val));
  }

  get className() {
    return this._attrs.get('class') || '';
  }
  set className(val) {
    this.setAttribute('class', String(val));
    this.classList.set = new Set(String(val).split(/\s+/).filter(Boolean));
  }

  get lang() {
    return this._attrs.get('lang') || '';
  }
  set lang(val) {
    this.setAttribute('lang', String(val));
  }

  get nextElementSibling() {
    if (!this.parentNode) return null;
    const idx = this.parentNode.children.indexOf(this);
    return idx >= 0 && idx + 1 < this.parentNode.children.length
      ? this.parentNode.children[idx + 1]
      : null;
  }

  get textContent() {
    if (this.children.length === 0) return this._text;
    return this._text + this.children.map(c => c.textContent).join('');
  }
  set textContent(val) {
    this._text = String(val);
    this.children = [];
  }

  get innerText() {
    if (this.children.length === 0) return this._text;
    const parts = [];
    if (this._text) parts.push(this._text);
    for (const child of this.children) {
      if (child.hasAttribute('hidden') || child.style.display === 'none') continue;
      const t = child.innerText;
      if (t) parts.push(t);
    }
    return parts.join(this.tagName === 'BUTTON' ? '\n' : ' ');
  }
  set innerText(val) {
    this.textContent = val;
  }

  setAttribute(name, value) {
    const key = String(name).toLowerCase();
    this._attrs.set(key, value === true ? '' : String(value));
  }
  getAttribute(name) {
    const key = String(name).toLowerCase();
    return this._attrs.has(key) ? this._attrs.get(key) : null;
  }
  hasAttribute(name) {
    return this._attrs.has(String(name).toLowerCase());
  }

  appendChild(child) {
    if (child.parentNode) child.parentNode.removeChild(child);
    child.parentNode = this;
    this.children.push(child);
    return child;
  }
  removeChild(child) {
    const idx = this.children.indexOf(child);
    if (idx >= 0) {
      this.children.splice(idx, 1);
      child.parentNode = null;
    }
    return child;
  }

  attachShadow({ mode }) {
    const root = new MockElement('#SHADOW-ROOT', this.ownerDocument);
    root.mode = mode;
    this.shadowRoot = root;
    return root;
  }

  addEventListener(type, fn) {
    if (!this._listeners.has(type)) this._listeners.set(type, []);
    this._listeners.get(type).push(fn);
  }
  dispatchEvent(type, ev = { isTrusted: true }) {
    for (const fn of this._listeners.get(type) || []) {
      fn.call(this, ev);
    }
  }

  getClientRects() {
    if (this.style.display === 'none' || this.hasAttribute('hidden') || this._rectCount === 0) {
      return [];
    }
    return [{ width: 100, height: 20 }];
  }

  matches(selectorList) {
    return splitSelectors(selectorList).some(sel => matchComplexSelector(this, sel));
  }

  closest(selectorList) {
    let cur = this;
    while (cur && cur.tagName && cur.tagName !== '#SHADOW-ROOT') {
      if (cur.matches(selectorList)) return cur;
      cur = cur.parentNode;
    }
    return null;
  }

  querySelectorAll(selectorList) {
    const out = [];
    const walk = node => {
      for (const child of node.children) {
        if (child.matches(selectorList)) out.push(child);
        walk(child);
      }
    };
    walk(this);
    return out;
  }

  querySelector(selectorList) {
    return this.querySelectorAll(selectorList)[0] || null;
  }
}

function splitOutsideBrackets(str, delimRe) {
  const parts = [];
  let cur = '';
  let depth = 0;
  for (let i = 0; i < str.length; i += 1) {
    const ch = str[i];
    if (ch === '[') depth += 1;
    else if (ch === ']') depth = Math.max(0, depth - 1);
    if (depth === 0 && delimRe.test(ch)) {
      if (cur.trim()) parts.push(cur.trim());
      cur = '';
    } else {
      cur += ch;
    }
  }
  if (cur.trim()) parts.push(cur.trim());
  return parts;
}

function splitSelectors(str) {
  return splitOutsideBrackets(str, /,/);
}

function matchCompound(el, compound) {
  let rest = compound.trim();
  if (!rest) return false;
  const tagMatch = /^[a-zA-Z][a-zA-Z0-9_-]*/.exec(rest);
  if (tagMatch) {
    if (el.tagName !== tagMatch[0].toUpperCase()) return false;
    rest = rest.slice(tagMatch[0].length);
  }
  while (rest.length > 0) {
    if (rest.startsWith('#')) {
      const m = /^#([a-zA-Z0-9_-]+)/.exec(rest);
      if (!m || el.id !== m[1]) return false;
      rest = rest.slice(m[0].length);
    } else if (rest.startsWith('.')) {
      const m = /^\.([a-zA-Z0-9_-]+)/.exec(rest);
      if (!m || !el.classList.contains(m[1])) return false;
      rest = rest.slice(m[0].length);
    } else if (rest.startsWith('[')) {
      const m = /^\[([a-zA-Z0-9_-]+)(?:(\*?=)(?:"([^"]*)"|([^\]\s]+))(?:\s+(i))?)?\]/.exec(rest);
      if (!m) return false;
      const [, attr, op, quotedVal, bareVal, caseFlag] = m;
      const expected = quotedVal != null ? quotedVal : bareVal;
      if (!op) {
        if (!el.hasAttribute(attr)) return false;
      } else {
        const actual = el.getAttribute(attr);
        if (actual == null) return false;
        const a = caseFlag ? actual.toLowerCase() : actual;
        const e = caseFlag ? expected.toLowerCase() : expected;
        if (op === '=' && a !== e) return false;
        if (op === '*=' && !a.includes(e)) return false;
      }
      rest = rest.slice(m[0].length);
    } else {
      return false;
    }
  }
  return true;
}

function matchComplexSelector(el, selector) {
  const parts = splitOutsideBrackets(selector.trim(), /\s/);
  if (!matchCompound(el, parts[parts.length - 1])) return false;
  let cur = el.parentNode;
  for (let i = parts.length - 2; i >= 0; i -= 1) {
    while (cur && cur.tagName && !matchCompound(cur, parts[i])) {
      cur = cur.parentNode;
    }
    if (!cur || !cur.tagName) return false;
    cur = cur.parentNode;
  }
  return true;
}

class MockDocument {
  constructor(lang = 'en') {
    this.documentElement = new MockElement('html', this, { lang });
    this.body = new MockElement('body', this);
    this.documentElement.appendChild(this.body);
  }
  createElement(tag) {
    return new MockElement(tag, this);
  }
  getElementById(id) {
    return this.documentElement.querySelector('#' + id);
  }
  querySelectorAll(sel) {
    return this.documentElement.querySelectorAll(sel);
  }
  querySelector(sel) {
    return this.documentElement.querySelector(sel);
  }
}

function createEnv({
  hostname = 'platform.openai.com',
  pathname = '/settings/organization/billing/credit-grants',
  lang = 'en'
} = {}) {
  const document = new MockDocument(lang);
  const location = {
    origin: hostname ? `https://${hostname}` : '',
    hostname,
    pathname,
    href: hostname ? `https://${hostname}${pathname}` : 'about:blank'
  };
  const context = vm.createContext({
    document,
    location,
    getComputedStyle(node) {
      return {
        visibility: (node && node.style && node.style.visibility) || 'visible',
        display: (node && node.style && node.style.display) || 'block'
      };
    }
  });
  return {
    document,
    location,
    el(tag, attrs = {}, childrenOrText = []) {
      const node = document.createElement(tag);
      for (const [k, v] of Object.entries(attrs)) {
        if (k === 'style' && typeof v === 'object') {
          Object.assign(node.style, v);
        } else if (k === 'rectCount') {
          node._rectCount = v;
        } else {
          node.setAttribute(k, v);
        }
      }
      if (typeof childrenOrText === 'string') {
        node.textContent = childrenOrText;
      } else if (Array.isArray(childrenOrText)) {
        for (const c of childrenOrText) {
          node.appendChild(typeof c === 'string' ? (() => { const s = document.createElement('span'); s.textContent = c; return s; })() : c);
        }
      }
      return node;
    },
    run(opts) {
      if (opts === undefined) {
        delete context.__QM_READER_OPTS__;
      } else {
        context.__QM_READER_OPTS__ = opts;
      }
      const raw = vm.runInContext(READER_SRC, context);
      return raw === undefined ? undefined : JSON.parse(JSON.stringify(raw));
    }
  };
}

function buildTable(env, rows, columns = ['Received', 'State', 'Balance', 'Expires'], attrs = {}) {
  const headCells = columns.map(c => env.el('th', {}, c));
  const thead = env.el('thead', {}, [env.el('tr', {}, headCells)]);
  const bodyRows = rows.map(row =>
    env.el('tr', {}, row.map(cell => env.el('td', {}, cell)))
  );
  const tbody = env.el('tbody', {}, bodyRows);
  return env.el('table', attrs, [thead, tbody]);
}

const HEAD = ['Received', 'State', 'Balance', 'Expires'];
const ACTIVE_ROW = ['Mar 15, 2027', 'Available', 'US$75.25 / US$100.00', 'Apr 15, 2027'];
const PAST_ROW = ['Jan 10, 2027', 'Inactive', 'US$0.00 / US$50.00', '-'];
const EXPECTED_LOT = {
  source: 'grant',
  receivedOn: '2027-03-15',
  expiresOn: '2027-04-15',
  remainingMinor: 7525,
  totalMinor: 10000,
  perpetual: false
};

test('parses active grant rows, skips inactive rows, ignores hidden duplicate table', () => {
  const env = createEnv();
  env.document.body.appendChild(env.el('div', {}, 'US$120.00 / US$200.00'));
  env.document.body.appendChild(buildTable(env, [ACTIVE_ROW, PAST_ROW]));
  env.document.body.appendChild(env.el('div', { hidden: true }, [buildTable(env, [ACTIVE_ROW])]));

  assert.deepEqual(env.run(), {
    status: 'ok',
    organization: null,
    totalMinor: 10000,
    remainingMinor: 7525,
    lots: [EXPECTED_LOT]
  });
});

test('valid empty grant table when all rows are inactive or expired', () => {
  const env = createEnv();
  env.document.body.appendChild(buildTable(env, [PAST_ROW]));

  assert.deepEqual(env.run(), {
    status: 'ok',
    organization: null,
    totalMinor: 0,
    remainingMinor: 0,
    lots: []
  });
});

test('valid empty grant table with explicit colspan empty-state row', () => {
  const env = createEnv();
  env.document.body.appendChild(buildTable(env, [['No credit grants']]));

  assert.deepEqual(env.run(), {
    status: 'ok',
    organization: null,
    totalMinor: 0,
    remainingMinor: 0,
    lots: []
  });
});

test('valid empty grant table with sibling empty-state message', () => {
  const env = createEnv();
  const section = env.el('section', {}, [
    buildTable(env, []),
    env.el('p', {}, '暂无可用赠金')
  ]);
  env.document.body.appendChild(section);

  assert.deepEqual(env.run(), {
    status: 'ok',
    organization: null,
    totalMinor: 0,
    remainingMinor: 0,
    lots: []
  });
});

test('bare header-only table without empty-state returns loading (avoids premature $0.00)', () => {
  const env = createEnv();
  env.document.body.appendChild(buildTable(env, []));

  assert.deepEqual(env.run(), { status: 'loading' });
});

test('aria-busy table returns loading', () => {
  const env = createEnv();
  env.document.body.appendChild(buildTable(env, [ACTIVE_ROW], HEAD, { 'aria-busy': 'true' }));

  assert.deepEqual(env.run(), { status: 'loading' });
});

test('non-matching 4-column table headers return loading', () => {
  const env = createEnv();
  env.document.body.appendChild(buildTable(env, [ACTIVE_ROW], ['Received', 'State', 'Usage', 'Expires']));

  assert.deepEqual(env.run(), { status: 'loading' });
});

test('handles dash no-expiry vs explicit perpetual accurately', () => {
  const env = createEnv();
  env.document.body.appendChild(buildTable(env, [
    ACTIVE_ROW,
    ['Feb 1, 2027', 'Available', '$0 / $1,000.00', '-'],
    ['Feb 2, 2027', 'Available', '$25.00 / $50.00', 'Never']
  ]));

  assert.deepEqual(env.run(), {
    status: 'ok',
    organization: null,
    totalMinor: 115000,
    remainingMinor: 10025,
    lots: [
      EXPECTED_LOT,
      {
        source: 'grant',
        receivedOn: '2027-02-01',
        expiresOn: null,
        remainingMinor: 0,
        totalMinor: 100000,
        perpetual: false
      },
      {
        source: 'grant',
        receivedOn: '2027-02-02',
        expiresOn: null,
        remainingMinor: 2500,
        totalMinor: 5000,
        perpetual: true
      }
    ]
  });
});

test('handles localized Chinese headers, reordered columns, and dates', () => {
  const env = createEnv();
  env.document.body.appendChild(buildTable(
    env,
    [['可用', '2027年3月15日', '75.25 美元 / 100.00 美元', '2027/4/15']],
    ['状态', '收到日期', '余额', '到期时间']
  ));

  assert.deepEqual(env.run(), {
    status: 'ok',
    organization: null,
    totalMinor: 10000,
    remainingMinor: 7525,
    lots: [EXPECTED_LOT]
  });
});

test('handles US MM/DD/YYYY dates only when document lang is en-US', () => {
  const usEnv = createEnv({ lang: 'en-US' });
  usEnv.document.body.appendChild(buildTable(usEnv, [['03/15/2027', 'Available', '$75.25 / $100.00', '04/15/2027']]));
  assert.equal(usEnv.run().status, 'ok');

  const gbEnv = createEnv({ lang: 'en-GB' });
  gbEnv.document.body.appendChild(buildTable(gbEnv, [['03/15/2027', 'Available', '$75.25 / $100.00', '04/15/2027']]));
  assert.equal(gbEnv.run().status, 'invalid');
});

test('rejects all malformed row cases cleanly with status invalid', () => {
  const badCases = [
    [0, '?'],
    [1, 'pending'],
    [2, '$0.001 / $1'],
    [2, '$101 / $100'],
    [2, 'EUR 3 / EUR 4'],
    [3, 'Feb 30, 2027'],
    [3, 'Mar 10, 2027'], // expires before received
    [3, '']
  ];
  for (const [colIdx, badVal] of badCases) {
    const env = createEnv();
    const row = ACTIVE_ROW.slice();
    row[colIdx] = badVal;
    env.document.body.appendChild(buildTable(env, [ACTIVE_ROW, row]));
    const res = env.run();
    assert.equal(res.status, 'invalid', `expected invalid for col ${colIdx} = ${JSON.stringify(badVal)}`);
  }
});

test('rejects duplicate visible grant tables', () => {
  const env = createEnv();
  env.document.body.appendChild(buildTable(env, [ACTIVE_ROW]));
  env.document.body.appendChild(buildTable(env, [ACTIVE_ROW]));
  const res = env.run();
  assert.equal(res.status, 'invalid');
  assert.equal(res.detail, 'duplicate_grant_table');
});

test('captures clean visible organization display name and strips avatar initial', () => {
  const env = createEnv();
  const header = env.el('header', {}, [
    env.el('button', { 'aria-label': 'Select organization' }, [
      env.el('span', {}, 'A'),
      env.el('span', {}, 'Acme Research')
    ])
  ]);
  env.document.body.appendChild(header);
  env.document.body.appendChild(buildTable(env, [ACTIVE_ROW]));

  const res = env.run();
  assert.equal(res.status, 'ok');
  assert.equal(res.organization, 'Acme Research');
});

test('supports default Personal org name and Chinese org name', () => {
  const env1 = createEnv();
  env1.document.body.appendChild(env1.el('nav', {}, [
    env1.el('button', { 'data-testid': 'org-switcher' }, 'Personal')
  ]));
  env1.document.body.appendChild(buildTable(env1, [ACTIVE_ROW]));
  assert.equal(env1.run().organization, 'Personal');

  const env2 = createEnv();
  env2.document.body.appendChild(env2.el('header', {}, [
    env2.el('span', {}, '当前组织'),
    env2.el('span', {}, '青禾实验室')
  ]));
  env2.document.body.appendChild(buildTable(env2, [ACTIVE_ROW]));
  assert.equal(env2.run().organization, '青禾实验室');
});

test('refuses to leak emails, API keys, org IDs, tokens, or generic labels as organization', () => {
  const forbidden = [
    'alice@example.com',
    'org-AbCdEf1234567890',
    'sk-proj-1234567890abcdef',
    'Bearer eyJhbGciOiJIUzI1NiJ9',
    'a1b2c3d4e5f6g7h8i9j0k1l2m3n4',
    'Credit grants',
    'Billing',
    'Organization',
    'Default project',
    'A'.repeat(70)
  ];
  for (const badOrg of forbidden) {
    const env = createEnv();
    env.document.body.appendChild(env.el('header', {}, [
      env.el('button', { 'aria-label': 'Select organization' }, badOrg)
    ]));
    env.document.body.appendChild(buildTable(env, [ACTIVE_ROW]));
    const res = env.run();
    assert.equal(res.status, 'ok');
    assert.equal(res.organization, null, `must reject org string: ${badOrg}`);
  }
});

test('detects auth redirect host and login path cleanly', () => {
  const env1 = createEnv({ hostname: 'auth.openai.com', pathname: '/u/login/identifier' });
  assert.deepEqual(env1.run(), { status: 'auth', authHost: 'auth.openai.com' });

  const env2 = createEnv({ hostname: 'platform.openai.com', pathname: '/login' });
  assert.deepEqual(env2.run(), { status: 'auth', authHost: 'platform.openai.com' });
});

test('detects inline login gate when no grant table is present', () => {
  const env = createEnv();
  env.document.body.appendChild(env.el('h1', {}, 'Welcome back'));
  env.document.body.appendChild(env.el('input', { type: 'password' }));
  assert.deepEqual(env.run(), { status: 'auth', authHost: 'platform.openai.com' });
});

test('interactive mode mounts Shadow-DOM pill, prevents 1s auto-scrape, updates on org switch, and confirms on trusted click', () => {
  const env = createEnv();
  const orgBtn = env.el('button', { 'data-testid': 'org-switcher' }, 'Acme Research');
  const header = env.el('header', {}, [orgBtn]);
  const tableContainer = env.el('main', {}, [buildTable(env, [ACTIVE_ROW])]);
  env.document.body.appendChild(header);
  env.document.body.appendChild(tableContainer);

  // Tick 1: interactive mode MUST NOT auto-return status:'ok'
  const tick1 = env.run({ interactive: true });
  assert.equal(tick1.status, 'awaiting_confirm');
  assert.equal(tick1.organization, 'Acme Research');
  assert.equal(tick1.remainingMinor, 7525);

  const host = env.document.getElementById('quotamochi-credit-reader-host');
  assert.ok(host, 'floating pill host should be mounted');
  assert.ok(host.shadowRoot, 'floating pill should be Shadow-DOM isolated');
  assert.match(host.shadowRoot.textContent, /Acme Research/);
  assert.match(host.shadowRoot.textContent, /\$75\.25/);
  assert.match(host.shadowRoot.textContent, /检测到当前组织赠金表/);
  assert.match(host.shadowRoot.textContent, /可先在页面切换组织或重新登录/);

  // Untrusted synthetic click MUST be ignored
  const confirmBtn = host.shadowRoot.querySelector('[data-quotamochi-confirm="1"]');
  assert.ok(confirmBtn, 'confirm button must exist inside Shadow DOM');
  confirmBtn.dispatchEvent('click', { isTrusted: false });
  assert.equal(env.run({ interactive: true }).status, 'awaiting_confirm');

  // User switches organization on the page before confirming
  orgBtn.textContent = 'Beta Studio';
  tableContainer.children = [];
  tableContainer.appendChild(buildTable(env, [
    ['Mar 20, 2027', 'Available', 'US$200.00 / US$250.00', 'May 20, 2027']
  ]));

  const tick2 = env.run({ interactive: true });
  assert.equal(tick2.status, 'awaiting_confirm');
  assert.equal(tick2.organization, 'Beta Studio');
  assert.equal(tick2.remainingMinor, 20000);
  assert.match(host.shadowRoot.textContent, /Beta Studio/);
  assert.match(host.shadowRoot.textContent, /\$200\.00/);

  // User clicks confirm (trusted event)
  confirmBtn.dispatchEvent('click', { isTrusted: true });
  assert.equal(confirmBtn.disabled, true);

  // Next poll returns confirmed 'ok' payload for Beta Studio!
  const tick3 = env.run({ interactive: true });
  assert.deepEqual(tick3, {
    status: 'ok',
    organization: 'Beta Studio',
    totalMinor: 25000,
    remainingMinor: 20000,
    lots: [{
      source: 'grant',
      receivedOn: '2027-03-20',
      expiresOn: '2027-05-20',
      remainingMinor: 20000,
      totalMinor: 25000,
      perpetual: false
    }]
  });
});

test('interactive mode removes pill cleanly if page navigates to auth or starts reloading', () => {
  const env = createEnv();
  const main = env.el('main', {}, [buildTable(env, [ACTIVE_ROW])]);
  env.document.body.appendChild(main);

  assert.equal(env.run({ interactive: true }).status, 'awaiting_confirm');
  assert.ok(env.document.getElementById('quotamochi-credit-reader-host'));

  // Simulate org switch reload (table disappears)
  main.children = [];
  assert.equal(env.run({ interactive: true }).status, 'loading');
  assert.equal(env.document.getElementById('quotamochi-credit-reader-host'), null);
});

test('interactive mode collapse toggle works and empty valid table can still be confirmed', () => {
  const env = createEnv();
  env.document.body.appendChild(buildTable(env, [PAST_ROW]));

  const tick1 = env.run({ interactive: true });
  assert.equal(tick1.status, 'awaiting_confirm');
  assert.equal(tick1.totalMinor, 0);
  assert.equal(tick1.remainingMinor, 0);
  assert.deepEqual(tick1.lots, []);

  const host = env.document.getElementById('quotamochi-credit-reader-host');
  const card = host.shadowRoot.querySelector('.card');
  const toggleBtn = host.shadowRoot.querySelector('.toggle');
  const confirmBtn = host.shadowRoot.querySelector('[data-quotamochi-confirm="1"]');

  toggleBtn.dispatchEvent('click', { isTrusted: true });
  assert.equal(card.classList.contains('collapsed'), true);
  toggleBtn.dispatchEvent('click', { isTrusted: true });
  assert.equal(card.classList.contains('collapsed'), false);

  confirmBtn.dispatchEvent('click', { isTrusted: true });
  assert.deepEqual(env.run({ interactive: true }), {
    status: 'ok',
    organization: null,
    totalMinor: 0,
    remainingMinor: 0,
    lots: []
  });
});

test('ignores hidden organization elements and supports data-org-name attribute', () => {
  const env = createEnv();
  env.document.body.appendChild(env.el('header', {}, [
    env.el('button', { 'aria-label': 'Select organization', hidden: true }, 'Hidden Org'),
    env.el('button', { 'data-org-name': 'Visible Lab' }, 'Org')
  ]));
  env.document.body.appendChild(buildTable(env, [ACTIVE_ROW]));
  assert.equal(env.run().organization, 'Visible Lab');
});

test('supports ARIA role=grid table and full-width slash with NBSP currency', () => {
  const env = createEnv();
  const grid = env.el('div', { role: 'grid' }, [
    env.el('div', { role: 'row' }, [
      env.el('div', { role: 'columnheader' }, 'Received'),
      env.el('div', { role: 'columnheader' }, 'State'),
      env.el('div', { role: 'columnheader' }, 'Balance'),
      env.el('div', { role: 'columnheader' }, 'Expires')
    ]),
    env.el('div', { role: 'row' }, [
      env.el('div', { role: 'gridcell' }, 'Mar 15, 2027'),
      env.el('div', { role: 'gridcell' }, 'Available'),
      env.el('div', { role: 'gridcell' }, 'US$\u00a075.25\u00a0／\u00a0US$\u00a0100.00'),
      env.el('div', { role: 'gridcell' }, 'Apr 15, 2027')
    ])
  ]);
  env.document.body.appendChild(grid);

  assert.deepEqual(env.run(), {
    status: 'ok',
    organization: null,
    totalMinor: 10000,
    remainingMinor: 7525,
    lots: [EXPECTED_LOT]
  });
});
