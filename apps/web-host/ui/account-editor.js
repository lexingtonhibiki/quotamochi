/* QuotaMochi · 账号编辑器（分组接入目录 + 连接向导 + 编辑 + 积分池详情）
 * 全部经由 Dashboard API v1：accountEditor / saveAccount / browseAccount / startConnection /
 * openApproval / cancelAccount / connectLocal / setAccountEnabled / removeAccount /
 * openProviderHelp / setDemo / setAccountColor + CreditPool 动作。
 * 密钥只写不读：宿主永不回传密钥，保存后立即清空输入。
 * 宿主 AccountEditor 是 deny_unknown_fields，所以不发送宿主没有的字段（例如短名）。
 */
(function () {
  'use strict';
  var QM = (window.QM = window.QM || {});
  var U = QM.util;

  var editor = {
    step: 0,            /* 0 = 不在向导中；1 选择来源；2 授权或填写；3 测试；4 命名与颜色 */
    draft: null,
    busy: false,
    awaiting: false,
    error: '',
    hint: '',
    sequence: 0,
    advanced: false,
    createdId: null,
    selectedColor: null,
    knownIds: [],       /* 这次保存之前就存在的账号 ID */
    ambiguous: false
  };

  var HELP = {
    'opencode-go': ['打开 OpenCode Go 控制台', 'Open the OpenCode Go console'],
    codex: ['Codex 登录指南', 'Codex sign-in guide'],
    'claude-code': ['Claude Code 文档', 'Claude Code docs'],
    opendesign: ['打开 OpenDesign 网页', 'Open OpenDesign in your browser'],
    deepseek: ['打开 DeepSeek API 密钥页面', 'Open the DeepSeek API keys page'],
    'command-code': ['打开 Command Code Studio', 'Open Command Code Studio'],
    antigravity: ['Antigravity 安装与登录指南', 'Antigravity installation and sign-in guide']
  };

  var SUBSCRIPTION_IDS = ['codex', 'claude-code', 'antigravity', 'opencode-go', 'opendesign', 'command-code'];
  var BALANCE_CUSTOM_IDS = ['deepseek', 'harness'];

  var CATALOG_BADGE = {
    codex: { key: 'acc.catalog.badge.local', tone: 'ok' },
    'claude-code': { key: 'acc.catalog.badge.local', tone: 'ok' },
    antigravity: { key: 'acc.catalog.badge.cli', tone: 'ok' },
    'opencode-go': { key: 'acc.catalog.badge.localKey', tone: '' },
    opendesign: { key: 'acc.catalog.badge.auth', tone: 'accent' },
    'command-code': { key: 'acc.catalog.badge.key', tone: '' },
    'openai-credits': { key: 'acc.catalog.badge.webSync', tone: 'accent' },
    workbuddy: { key: 'acc.catalog.badge.guidedLots', tone: '' },
    trae: { key: 'acc.catalog.badge.guidedLots', tone: '' },
    'trae-cn': { key: 'acc.catalog.badge.guidedLots', tone: '' },
    deepseek: { key: 'acc.catalog.badge.key', tone: '' },
    harness: { key: 'acc.catalog.badge.custom', tone: '' }
  };

  var PROVIDER_HINT_KEY = {
    'claude-code': 'provider.claudeCode.hint',
    antigravity: 'provider.googleAi.hint',
    codex: 'provider.chatgptCodex.hint'
  };

  var CLAUDE_CODE_INSTALL_CMD = 'aqd claude-code install';

  var TEMPLATE = JSON.stringify({
    type: 'quotamochi.source',
    schemaVersion: 1,
    account: { id: 'my-agent', alias: 'My Agent', name: 'My Agent', provider: 'my-agent' },
    harness: { kind: 'file', path: 'C:/Tools/quota-snapshot.json' }
  }, null, 2);

  var STEPS = ['acc.wiz.step1', 'acc.wiz.step2', 'acc.wiz.step3', 'acc.wiz.step4'];

  function C() { return QM.credits; }
  function t(key) { return QM.t(key); }
  function tr(zh, en) { return QM.tr(zh, en); }

  function button(label, command, value, primary) {
    return '<button type="button" class="btn btn-sm' + (primary ? ' btn-primary' : '') +
      '" data-account-action="' + U.esc(command) + '" data-value="' + U.esc(value == null ? '' : value) + '">' +
      U.esc(label) + '</button>';
  }

  function field(label, key, value, opts) {
    opts = opts || {};
    var input = '<input class="input" type="' + (opts.secret ? 'password' : 'text') + '" data-draft="' + U.esc(key) + '"' +
      ' autocomplete="off" spellcheck="false" value="' + U.esc(opts.secret ? '' : (value || '')) + '"' +
      (opts.placeholder ? ' placeholder="' + U.esc(opts.placeholder) + '"' : '') +
      (opts.maxlength ? ' maxlength="' + U.esc(opts.maxlength) + '"' : '') +
      (opts.readonly ? ' readonly' : '') + '>';
    return '<label class="editor-field"><span>' + U.esc(label) + '</span>' + input + '</label>' +
      (opts.browse ? button(t('common.browse'), 'browse', opts.browse) : '');
  }

  function groupShortField(group) {
    return '<label class="editor-field"><span>' +
      U.esc(QM.t('acc.groupShortName', { g: group.label || group.id })) + '</span>' +
      '<input class="input" type="text" data-group-short="' + U.esc(group.id) + '"' +
      ' autocomplete="off" spellcheck="false" maxlength="20" value="' + U.esc(group.shortName || '') + '"' +
      ' placeholder="' + U.esc(group.defaultShort || t('acc.shortAutoPlaceholder')) + '"></label>';
  }

  function select(label, key, value, choices) {
    return '<label class="editor-field"><span>' + U.esc(label) + '</span>' +
      '<select class="input" data-draft="' + U.esc(key) + '">' +
      choices.map(function (option) {
        return '<option value="' + U.esc(option[0]) + '"' + (option[0] === value ? ' selected' : '') + '>' +
          U.esc(option[1]) + '</option>';
      }).join('') + '</select></label>';
  }

  function providerName(id) {
    if (id === 'harness') return t('acc.customSource');
    return C().providerDisplay(id).name;
  }

  function helpLink(id) {
    if (!Object.prototype.hasOwnProperty.call(HELP, id)) return '';
    return '<button type="button" class="btn btn-ghost btn-sm" data-account-action="help" data-value="' +
      U.esc(id) + '">' + U.esc(tr(HELP[id][0], HELP[id][1])) + '</button>';
  }

  function notice(op) {
    if (editor.busy || editor.awaiting) op = null;
    var message = editor.error || editor.hint || (op && op.notice && op.notice.text);
    if (!message) return '';
    var kind = editor.error ? 'error' : (op && op.notice && op.notice.kind === 'error') ? 'error'
      : (op && op.notice && op.notice.kind === 'success') ? 'success' : '';
    return '<p class="editor-message" role="status" data-kind="' + kind + '">' + U.esc(message) + '</p>';
  }

  /* ---------- Step 1 分组接入目录 ---------- */

  function catalogCardHtml(id, name, actionAttr, actionVal) {
    var badge = CATALOG_BADGE[id];
    var hintKey = PROVIDER_HINT_KEY[id] || ('acc.catalog.hint.' + id);
    var hint = QM.i18nHas && QM.i18nHas(hintKey) ? t(hintKey) : '';
    return '<button type="button" class="catalog-card" ' + actionAttr + '="' + U.esc(actionVal) + '">' +
      '<div class="catalog-card-head"><b>' + U.esc(name) + '</b>' +
      (badge ? '<span class="catalog-badge"' + (badge.tone ? ' data-tone="' + U.esc(badge.tone) + '"' : '') + '>' +
        U.esc(t(badge.key)) + '</span>' : '') +
      '</div>' +
      (hint ? '<span class="catalog-hint">' + U.esc(hint) + '</span>' : '') +
      '</button>';
  }

  function catalogHtml(op) {
    var providers = QM.S.providers || [];
    var byId = Object.create(null);
    providers.forEach(function (p) { byId[p.id] = p; });

    var subCards = SUBSCRIPTION_IDS.filter(function (id) {
      return !!byId[id] || id === 'claude-code';
    }).map(function (id) {
      return catalogCardHtml(id, providerName(id), 'data-account-action="add" data-value', id);
    }).join('');

    var creditCards = [
      catalogCardHtml('openai-credits', C().providerDisplay('openai-credits').name, 'data-catalog-pool', 'openai-credits'),
      catalogCardHtml('workbuddy', C().providerDisplay('workbuddy').name, 'data-catalog-pool', C().defaultWorkbuddyPoolId()),
      catalogCardHtml('trae', C().providerDisplay('trae').name, 'data-catalog-pool', C().defaultTraePoolId())
    ].join('');

    var known = Object.create(null);
    SUBSCRIPTION_IDS.concat(BALANCE_CUSTOM_IDS).forEach(function (id) { known[id] = true; });
    var balIds = BALANCE_CUSTOM_IDS.filter(function (id) { return !!byId[id]; });
    providers.forEach(function (p) { if (!known[p.id]) balIds.push(p.id); });
    var balCards = balIds.map(function (id) {
      return catalogCardHtml(id, providerName(id), 'data-account-action="add" data-value', id);
    }).join('');

    return '<h2>' + U.esc(t('acc.wiz.title')) + '</h2>' +
      '<p class="note">' + U.esc(tr('选择来源开始连接，或点左侧「接入本机」自动发现已有登录。',
        'Choose a source to get started, or use Connect from this computer to discover existing sign-ins.')) + '</p>' +
      (subCards
        ? '<div class="catalog-group"><div class="catalog-group-title">' + U.esc(t('acc.catalog.sub')) + '</div>' +
          '<div class="catalog-grid">' + subCards + '</div></div>'
        : '') +
      '<div class="catalog-group"><div class="catalog-group-title">' + U.esc(t('acc.catalog.credits')) + '</div>' +
      '<div class="catalog-grid">' + creditCards + '</div></div>' +
      (balCards
        ? '<div class="catalog-group"><div class="catalog-group-title">' + U.esc(t('acc.catalog.balance')) + '</div>' +
          '<div class="catalog-grid">' + balCards + '</div></div>'
        : '') +
      notice(op);
  }

  /* ---------- 表单片段 ---------- */

  function sourceForm(f, custom) {
    var options = [
      ['file', t('acc.source.file')], ['http', t('acc.source.http')], ['cli', t('acc.source.cli')]
    ];
    if (!custom) options.unshift(['none', t('acc.source.none')]);
    var out = select(t('acc.source'), 'harness', f.harness, options);
    if (f.harness === 'file') {
      out += field(t('acc.file'), 'file', f.file, { browse: 'harnessJson' });
    } else if (f.harness === 'http') {
      out += field(t('acc.url'), 'url', f.url, { placeholder: 'https://' }) +
        field(t('acc.authEnv'), 'authEnv', f.authEnv);
    } else if (f.harness === 'cli') {
      out += field(t('acc.executable'), 'executable', f.executable, { browse: 'harnessCli' }) +
        field(t('acc.args'), 'args', f.args, { placeholder: '["--usage"]' });
    }
    if (f.provider === 'harness' && !f.editingId) {
      out += '<details data-account-advanced' + (editor.draft.agentSource ? ' open' : '') + '><summary>' +
        U.esc(t('acc.agentTemplate')) + '</summary>' +
        '<label class="editor-field"><span>' + U.esc(t('acc.agentTemplate')) + '</span>' +
        '<textarea class="input" data-draft="agentSource" rows="6" spellcheck="false">' +
        U.esc(editor.draft.agentSource || '') + '</textarea></label>' +
        '<div class="editor-actions">' + button(t('acc.insertExample'), 'template') +
        button(t('acc.loadJson'), 'browse', 'agentSource') + '</div>' +
        '<p class="note">' + U.esc(t('acc.agentNote')) + '</p></details>';
    }
    return out;
  }

  function credentialForm(f) {
    if (f.provider === 'claude-code') {
      return '<div class="wait-state" data-claude-code-guide="1">' +
        '<b>' + U.esc(t('provider.claudeCode.setupBtn')) + '</b>' +
        '<p class="note">' + U.esc(t('provider.claudeCode.hint')) + '</p>' +
        '<div class="editor-actions">' +
        '<code>' + U.esc(CLAUDE_CODE_INSTALL_CMD) + '</code>' +
        button(t('common.copy'), 'copyClaudeCmd', CLAUDE_CODE_INSTALL_CMD) +
        '</div>' +
        '<p class="note">' + U.esc(t('provider.claudeCode.setupDone')) + '</p>' +
        '<p class="note">' + U.esc(tr(
          '自动通过 --forward 保留您已有的 statusLine 钩子；也可在下方直接指定快照文件路径。',
          'Automatically preserves any existing statusLine hook via --forward, or point directly to a File Harness snapshot below.')) + '</p>' +
        '</div>' +
        field(t('acc.file'), 'file', f.file, { browse: 'harnessJson', placeholder: '~/.quotamochi/claude-code/snapshot.json' });
    }
    if (f.provider === 'antigravity' && f.harness === 'none') {
      return '<p class="note">' + U.esc(tr('先点「保存并测试」，通过本机 agy CLI 读取额度。如果提示登录失效，再打开 CLI 登录，在浏览器完成授权后回来重试。',
        'Choose Save and test to check usage through the local agy CLI. If required, open CLI sign-in, authorize in the browser and retry.')) + '</p>' +
        '<div class="editor-actions">' + button(tr('打开 CLI 登录', 'Open CLI sign-in'), 'connect', 'antigravity') +
        helpLink(f.provider) + '</div>';
    }
    if (f.provider === 'harness' || f.harness !== 'none') return '';
    var choices = [
      ['windowsCredential', t('acc.cred.paste')],
      ['environment', t('acc.cred.env')]
    ];
    if (f.provider === 'opencode-go') choices.unshift(['localOpenCodeGo', t('acc.cred.local')]);
    if (f.provider === 'codex') {
      choices = [['localCodex', t('acc.cred.local')], ['profilePath', t('acc.cred.profile')]];
    }
    if (f.credential && !choices.some(function (c) { return c[0] === f.credential; })) {
      choices.push([f.credential, f.credential === 'localOpenDesign' ? t('acc.cred.saved') : t('acc.cred.existing')]);
    }
    var out = '';
    if (f.provider === 'opendesign') {
      out += '<p class="note">' + U.esc(tr('先通过浏览器登录并同意额度读取。已有额度授权密钥也可直接填写。',
        'Sign in and approve quota access in your browser, or use an existing quota access key.')) + '</p>' +
        '<div class="editor-actions">' + button(t('acc.wiz.auth.start'), 'connect', 'openDesign', true) +
        helpLink(f.provider) + '</div>';
    } else if (f.provider === 'codex') {
      out += '<p class="note">' + U.esc(tr('已有 Codex 登录可直接测试连接。需要登录时，先完成官方 CLI 登录，再返回这里。',
        'Test your existing Codex login, or complete official CLI sign-in and return here.')) + '</p>' +
        '<div class="editor-actions">' + button(tr('打开 Codex 登录', 'Open Codex sign-in'), 'connect', 'codex') +
        helpLink(f.provider) + '</div>';
    } else {
      out += '<div class="editor-actions">' + helpLink(f.provider) + '</div>';
    }
    out += select(t('acc.credential'), 'credential', f.credential, choices);
    if (f.credential === 'windowsCredential') {
      out += field(f.provider === 'opendesign' ? t('acc.accessKey') : t('acc.apiKey'), 'secret', editor.draft.secret, {
        secret: true,
        placeholder: f.hasSavedCredential ? t('acc.secretKeep')
          : f.provider === 'opendesign' ? 'vela_ctrl_…' : ''
      });
      out += '<p class="note">' + U.esc(t('acc.secretNote')) + '</p>';
    } else if (f.credential === 'environment') {
      out += field(t('acc.envVar'), 'envVar', f.envVar);
    } else if (f.credential === 'profilePath') {
      out += field(t('acc.profilePath'), 'profilePath', f.profilePath, { browse: 'codexLogin' });
    }
    return out;
  }

  function stepsHtml() {
    return '<div class="steps-dots" role="list" aria-label="' + U.esc(t('acc.wiz.title')) + '">' +
      STEPS.map(function (key, index) {
        var n = index + 1;
        var cls = 'step-dot' + (n <= editor.step ? ' is-on' : '') + (n === editor.step ? ' is-current' : '');
        return '<span class="' + cls + '" role="listitem"' + (n === editor.step ? ' aria-current="step"' : '') + '>' +
          U.esc(t(key)) + '</span>' + (n < STEPS.length ? '<span class="step-sep" aria-hidden="true"></span>' : '');
      }).join('') + '</div>';
  }

  function formHtml(op) {
    var f = editor.draft.fields;
    var source = !Object.prototype.hasOwnProperty.call(HELP, f.provider);
    var busy = editor.busy || editor.awaiting;
    var localAg = f.provider === 'antigravity' && f.harness === 'none';
    var isClaudeCode = f.provider === 'claude-code';
    var testAg = localAg && f.enabled !== false && !f.editingId;
    var isTool = f.provider === 'codex' || f.provider === 'antigravity';
    var approval = op && op.approvalCode && editor.awaiting
      ? '<p role="status">' + U.esc(t('acc.wiz.auth.code')) + ' <code>' + U.esc(op.approvalCode) + '</code> ' +
        button(t('acc.wiz.auth.reopen'), 'approval') + '</p>'
      : '';
    var advanced = '<details data-account-advanced' + (editor.advanced ? ' open' : '') + '><summary>' +
      U.esc(t('acc.advanced')) + '</summary><div class="editor-grid">' +
      (source || isClaudeCode ? '' : sourceForm(f, false)) +
      (!f.editingId && source ? field(t('acc.customProvider'), 'customProvider', f.customProvider) : '') +
      field(t('acc.id'), 'id', f.id, { readonly: !!f.editingId }) +
      field(t('acc.name'), 'name', f.name) +
      (isTool ? field(t('acc.cliPath'), 'cliPath', f.cliPath, { browse: 'providerCli' }) : '') +
      (f.provider === 'opendesign' || f.provider === 'antigravity' || isClaudeCode ? '' : field(t('acc.baseUrl'), 'baseUrl', f.baseUrl)) +
      field(t('acc.poll'), 'pollSeconds', f.pollSeconds) +
      field(t('acc.ttl'), 'ttlSeconds', f.ttlSeconds) + '</div></details>';

    var groupShorts = Array.isArray(f.groupShortNames) && f.groupShortNames.length ? f.groupShortNames : null;
    var shortFields = groupShorts
      ? groupShorts.map(groupShortField).join('')
      : field(t('acc.shortName'), 'shortName', f.shortName || '', {
        maxlength: 20,
        placeholder: f.shortNameDefault || t('acc.shortAutoPlaceholder')
      });

    return '<form id="account-editor" class="editor-form">' +
      '<h2>' + U.esc(f.editingId ? t('common.edit') + ' · ' + providerName(f.provider) : t('acc.wiz.title')) + '</h2>' +
      '<fieldset' + (busy ? ' disabled' : '') + ' style="border:0;padding:0;margin:0">' +
      '<div class="editor-grid">' +
      field(t('acc.alias'), 'alias', f.alias) +
      shortFields +
      '</div>' +
      '<p class="note">' + U.esc(t('acc.shortClearHint')) + '</p>' +
      (localAg || isClaudeCode ? '' : '<p class="note">' + U.esc(t('acc.secretNote')) + '</p>') +
      (source ? sourceForm(f, true) : credentialForm(f)) + advanced +
      '<div class="editor-actions">' +
      '<button class="btn btn-primary" type="submit">' +
      U.esc(testAg ? tr('保存并测试', 'Save and test') : f.editingId ? t('acc.save') : t('acc.test')) + '</button>' +
      button(t('common.cancel'), 'cancel') +
      '</div></fieldset>' +
      (busy ? '<div class="wait-state"><span class="spin" aria-hidden="true"></span>' +
        U.esc(editor.awaiting && !testAg ? t('acc.wiz.auth.waiting') : t('acc.testing')) + '</div>' : '') +
      approval + notice(op) + '</form>';
  }

  function resolveCreated() {
    var accounts = QM.S.accounts || [];
    var draftId = editor.draft && editor.draft.fields ? editor.draft.fields.id : '';
    if (draftId && accounts.some(function (a) { return a.account.id === draftId; })) return draftId;
    var added = accounts.filter(function (a) { return editor.knownIds.indexOf(a.account.id) < 0; });
    return added.length === 1 ? added[0].account.id : null;
  }

  function connectedHtml(op) {
    var ok = op && op.notice && op.notice.kind === 'success';
    return '<div class="wait-state"><b>' + U.esc(ok ? t('acc.wiz.test.ok') : t('acc.wiz.test.fail')) + '</b>' +
      (op && op.notice ? '<span>' + U.esc(op.notice.text) + '</span>' : '') + '</div>' +
      '<p class="note">' + U.esc(tr(
        '账号已连接，但这次保存没有留下可识别的账号 ID。请在账号列表里选中它，再编辑昵称与颜色。',
        'The account is connected, but this save left no identifiable account ID. Select it in the account list to edit its nickname and colour.')) + '</p>' +
      '<div class="editor-actions">' + button(t('common.done'), 'finish', '', true) + '</div>';
  }

  function testStepHtml(op) {
    var id = editor.createdId;
    var rows = (QM.view || []).filter(function (r) { return r.accountId === id; });
    var windows = [];
    rows.forEach(function (row) {
      row.windows.forEach(function (w) {
        windows.push({ label: (row.label || row.short) + ' · ' + (w.label || w.key), w: w });
      });
    });
    var ok = op && op.notice && op.notice.kind === 'success';
    return '<div class="wait-state"><b>' + U.esc(ok ? t('acc.wiz.test.ok') : t('acc.wiz.test.fail')) + '</b>' +
      (op && op.notice ? '<span>' + U.esc(op.notice.text) + '</span>' : '') + '</div>' +
      (windows.length
        ? '<h4 class="card-sub">' + U.esc(t('acc.wiz.test.found')) + '</h4><div class="discovered">' +
          windows.map(function (item) {
            return '<div class="discovered-row"><span>' + U.esc(item.label) + '</span><b class="num">' +
              U.esc(item.w.remainingText || (item.w.pct == null ? '—' : QM.format.percentText(item.w.pct) + '%')) +
              '</b></div>';
          }).join('') + '</div>'
        : '<p class="note">' + U.esc(t('acc.never')) + '</p>') +
      '<div class="editor-actions">' + button(t('common.next'), 'step4', '', true) + '</div>';
  }

  function currentColorFor(accountId) {
    if (editor.selectedColor) return editor.selectedColor.toLowerCase();
    var row = (QM.view || []).filter(function (r) { return r.accountId === accountId && r.color; })[0];
    return row && row.color ? String(row.color).toLowerCase() : '';
  }

  function nameStepHtml(op) {
    var id = editor.createdId;
    var entry = (QM.S.accounts || []).filter(function (a) { return a.account.id === id; })[0];
    var alias = entry ? entry.account.alias : '';
    var activeHex = currentColorFor(id);
    var zh = QM.isZh ? QM.isZh(QM.S.lang) : false;
    var swatches = QM.PALETTE.map(function (item) {
      var hex = QM.S.mode === 'dark' ? item.dark : item.light;
      var checked = activeHex && (activeHex === hex.toLowerCase() ||
        activeHex === item.light.toLowerCase() || activeHex === item.dark.toLowerCase());
      var label = zh ? (item.zh || item.id) : (item.en || item.id);
      return '<button type="button" class="swatch" role="radio" aria-checked="' + (checked ? 'true' : 'false') +
        '" data-acct-color="' + U.esc(hex) + '" title="' + U.esc(label) +
        '" aria-label="' + U.esc(label) + '" style="background:' + U.esc(hex) + '"></button>';
    }).join('');
    return '<form id="account-name" class="editor-form">' +
      '<h2>' + U.esc(t('acc.wiz.step4')) + '</h2>' +
      '<p class="note">' + U.esc(t('acc.wiz.nameHint')) + '</p>' +
      '<label class="editor-field"><span>' + U.esc(t('acc.alias')) + '</span>' +
      '<input class="input" type="text" data-name="alias" value="' + U.esc(alias) + '" autocomplete="off"></label>' +
      '<div class="editor-field"><span>' + U.esc(t('acc.wiz.color')) + '</span>' +
      '<div class="swatch-row" role="radiogroup" aria-label="' + U.esc(t('acc.wiz.color')) + '">' + swatches + '</div></div>' +
      '<p class="note">' + U.esc(tr('宿主只保存一个颜色：这里保存的是当前外观下的那个。',
        'The host stores a single colour: the one for the current appearance is saved.')) + '</p>' +
      '<div class="editor-actions">' +
      '<button class="btn btn-primary" type="submit"' + (editor.busy ? ' disabled' : '') + '>' +
      U.esc(t('acc.wiz.finish')) + '</button>' +
      button(t('common.back'), 'step3') + '</div>' + notice(op) + '</form>';
  }

  /* ---------- 渲染 ---------- */

  function render(panel) {
    var S = QM.S;
    var op = S.operation;
    if (!S.hostData) {
      panel.innerHTML = '<p class="note">' + U.esc(t('conn.loading')) + '</p>';
      return;
    }
    if (editor.draft) {
      /* 编辑已有账号不是 4 步连接向导：隐藏 .steps-dots！ */
      var isEditing = !!(editor.draft.fields && editor.draft.fields.editingId);
      panel.innerHTML = (isEditing ? '' : stepsHtml()) + formHtml(op);
      var password = panel.querySelector('[data-draft=secret]');
      if (password) password.value = editor.draft.secret;
      return;
    }
    if (editor.step === 3) {
      panel.innerHTML = stepsHtml() + (editor.createdId ? testStepHtml(op) : connectedHtml(op));
      return;
    }
    if (editor.step === 4) {
      panel.innerHTML = stepsHtml() + (editor.createdId ? nameStepHtml(op) : connectedHtml(op));
      return;
    }

    if (S.poolId && !S.accountId) {
      var pool = C().poolById(S.poolId);
      if (pool && QM.creditPoolsUi) {
        panel.innerHTML = QM.creditPoolsUi.renderDetail(pool);
        return;
      }
    }

    var selected = (S.accounts || []).filter(function (a) { return a.account.id === S.accountId; })[0];
    if (!selected) {
      panel.innerHTML = catalogHtml(op);
      return;
    }
    var account = selected.account;
    var statusText = !selected.enabled ? t('acc.disabled')
      : selected.status ? QM.format.accountReason(selected.status, S.lang) || t('acc.connected')
      : t('acc.never');
    var agWarning = account.provider === 'antigravity' && selected.enabled &&
      (selected.status === 'auth_expired' || selected.status === 'stale_cache');
    panel.innerHTML = '<h2>' + U.esc(account.alias) + '</h2>' +
      '<p class="note">' + U.esc(providerName(account.provider)) + ' · ' + U.esc(statusText) + '</p>' +
      (agWarning ? '<p class="editor-message" data-kind="warn">' + U.esc(tr(
        '当前读数未更新。已登录？点刷新重试。如果仍需授权，请点编辑，打开 CLI 登录。',
        'Usage is out of date. Already signed in? Refresh to retry. If required, choose Edit and open CLI sign-in.')) + '</p>' : '') +
      '<div class="editor-actions">' +
      button(t('common.edit'), 'edit', account.id) +
      button(t('chrome.refresh'), 'refresh', account.id) +
      button(selected.enabled ? t('acc.disable') : t('acc.enable'), selected.enabled ? 'disable' : 'enable', account.id) +
      button(t('common.remove'), 'remove', account.id) + '</div>' + notice(op);
  }

  function onState(op) {
    if (!editor.awaiting || !op || op.pending) return;
    if (op.notice && op.notice.kind === 'success') {
      editor.awaiting = false;
      editor.busy = false;
      if (editor.step === 2 && editor.draft && !editor.draft.fields.editingId) {
        editor.createdId = resolveCreated();
        editor.ambiguous = !editor.createdId;
        editor.selectedColor = null;
        editor.draft = null;
        editor.step = 3;
      } else {
        editor.draft = null;
        editor.step = 0;
      }
    } else if (op.notice && op.notice.kind === 'error') {
      editor.error = op.notice.text;
      editor.awaiting = false;
      editor.busy = false;
    }
  }

  /* ---------- 事件 ---------- */

  function wire(root) {
    if (QM.creditPoolsUi) QM.creditPoolsUi.wire(root);

    function redraw() { QM.render(); }

    function fail(error) {
      editor.error = error.message;
      editor.busy = false;
      redraw();
    }

    function submit(action) {
      if (editor.busy || editor.awaiting || !editor.draft) return;
      editor.busy = true;
      editor.error = '';
      editor.hint = '';
      editor.knownIds = (QM.S.accounts || []).map(function (a) { return a.account.id; });
      redraw();
      QM.api.send(action, false).then(function () {
        editor.busy = false;
        if (action.type === 'saveAccount' || action.method === 'openDesign') {
          editor.draft.secret = '';
          editor.awaiting = true;
          if (action.method === 'openDesign') {
            editor.hint = tr('请在浏览器同意，然后返回这里。', 'Approve in your browser and return here.');
          }
          QM.api.fetchState();
        } else {
          editor.hint = tr('完成登录后，点击「测试」。', 'Complete sign-in, then choose Test.');
        }
        redraw();
      }, fail);
    }

    root.addEventListener('submit', function (event) {
      if (event.target.id === 'account-editor') {
        event.preventDefault();
        submit({ type: 'saveAccount', draft: editor.draft });
      } else if (event.target.id === 'account-name') {
        event.preventDefault();
        if (editor.busy) return;
        var aliasInput = root.querySelector('[data-name=alias]');
        var nextAlias = aliasInput ? aliasInput.value.trim() : '';
        var id = editor.createdId;
        if (!id) { editor.step = 0; redraw(); return; }
        var existing = (QM.S.accounts || []).filter(function (a) { return a.account.id === id; })[0];
        if (existing && (!nextAlias || nextAlias === existing.account.alias)) {
          editor.step = 0;
          editor.createdId = null;
          editor.selectedColor = null;
          QM.S.accountId = id;
          redraw();
          return;
        }
        /* AGY / 普通账号 Step 4 同步改名：等待后端同步落盘后再结束向导，避免竞态丢改名。 */
        editor.busy = true;
        editor.error = '';
        redraw();
        QM.api.send({ type: 'accountEditor', provider: null, accountId: id }, false).then(function (fields) {
          fields.alias = nextAlias || fields.alias;
          return QM.api.send({ type: 'saveAccount', draft: { fields: fields, secret: '', agentSource: '' } }, false);
        }).then(function () {
          editor.busy = false;
          editor.step = 0;
          editor.createdId = null;
          editor.selectedColor = null;
          QM.S.accountId = id;
          return QM.api.fetchState();
        }).then(function () {
          redraw();
        }, fail);
      }
    });

    root.addEventListener('input', function (event) {
      var groupId = event.target.dataset.groupShort;
      if (editor.draft && groupId) {
        var groups = editor.draft.fields && editor.draft.fields.groupShortNames;
        if (Array.isArray(groups)) {
          for (var gi = 0; gi < groups.length; gi++) {
            if (groups[gi].id === groupId) {
              groups[gi].shortName = event.target.value;
              break;
            }
          }
        }
        return;
      }
      var key = event.target.dataset.draft;
      if (!editor.draft || !key) return;
      if (key === 'secret' || key === 'agentSource') editor.draft[key] = event.target.value;
      else editor.draft.fields[key] = event.target.value;
    });

    root.addEventListener('change', function (event) {
      var key = event.target.dataset.draft;
      if (key === 'harness' || key === 'credential') {
        editor.advanced = !!root.querySelector('[data-account-advanced][open]');
        redraw();
      }
    });

    root.addEventListener('toggle', function (event) {
      if (event.target.matches && event.target.matches('[data-account-advanced]')) editor.advanced = event.target.open;
    }, true);

    root.addEventListener('click', function (event) {
      var poolCard = event.target.closest('[data-catalog-pool]');
      if (poolCard) {
        var pid = poolCard.getAttribute('data-catalog-pool');
        QM.S.accountId = null;
        QM.S.poolId = pid;
        editor.step = 0;
        editor.draft = null;
        editor.error = '';
        editor.hint = '';
        redraw();
        return;
      }

      var swatch = event.target.closest('[data-acct-color]');
      if (swatch) {
        var hex = swatch.getAttribute('data-acct-color');
        var rgb = U.toRgb(hex);
        editor.selectedColor = hex;
        var rows = root.querySelectorAll('[data-acct-color]');
        for (var i = 0; i < rows.length; i++) rows[i].setAttribute('aria-checked', rows[i] === swatch ? 'true' : 'false');
        if (editor.createdId && rgb) {
          QM.api.setAccountColor(editor.createdId, rgb).then(function (ok) {
            if (!ok) QM.toast({ text: t('toast.failed'), kind: 'error' });
          });
        }
        return;
      }

      var el = event.target.closest('[data-account-action]');
      if (!el) return;
      event.preventDefault();
      var command = el.dataset.accountAction;
      var value = el.dataset.value;
      editor.error = '';
      editor.hint = '';

      if (command === 'cancel') {
        if (editor.busy) return;
        editor.sequence++;
        editor.awaiting = false;
        editor.draft = null;
        editor.step = 0;
        editor.advanced = false;
        editor.createdId = null;
        editor.selectedColor = null;
        QM.api.command({ type: 'cancelAccount' });
        redraw();
        return;
      }
      if (command === 'approval') { QM.api.command({ type: 'openApproval' }); return; }
      if (command === 'step3') { editor.step = 3; redraw(); return; }
      if (command === 'step4') { editor.step = 4; redraw(); return; }
      if (command === 'finish') {
        editor.step = 0;
        editor.createdId = null;
        editor.selectedColor = null;
        editor.ambiguous = false;
        editor.draft = null;
        redraw();
        return;
      }
      if (editor.busy || editor.awaiting) return;

      if (command === 'copyClaudeCmd') {
        var cmdText = value || CLAUDE_CODE_INSTALL_CMD;
        if (navigator.clipboard && navigator.clipboard.writeText) {
          navigator.clipboard.writeText(cmdText).then(function () {
            QM.toast({ text: t('common.copied') + ' · ' + cmdText, ms: 2500 });
          }, function () {
            QM.toast({ text: cmdText, ms: 4000 });
          });
        } else {
          QM.toast({ text: cmdText, ms: 4000 });
        }
        return;
      }
      if (command === 'add' || command === 'edit') {
        var token = ++editor.sequence;
        QM.S.poolId = null;
        if (command === 'edit') QM.S.accountId = value;
        QM.api.send({
          type: 'accountEditor',
          provider: command === 'add' ? value : null,
          accountId: command === 'edit' ? value : null
        }, false).then(function (fields) {
          if (token !== editor.sequence) return;
          if (command === 'add' && value === 'claude-code' && (!fields.harness || fields.harness === 'none')) {
            fields.harness = 'file';
          }
          editor.draft = { fields: fields, secret: '', agentSource: '' };
          editor.advanced = false;
          editor.step = 2;
          redraw();
        }, fail);
        return;
      }
      if (command === 'template' && editor.draft) {
        editor.draft.agentSource = TEMPLATE;
        var textarea = root.querySelector('[data-draft=agentSource]');
        if (textarea) { textarea.value = TEMPLATE; textarea.focus(); textarea.select(); }
        return;
      }
      if (command === 'browse' && editor.draft) {
        editor.busy = true;
        QM.api.send({
          type: 'browseAccount',
          draft: Object.assign({}, editor.draft, { secret: '' }),
          field: value
        }, false).then(function (result) {
          editor.busy = false;
          editor.draft.fields = result.fields;
          if (result.agentSource != null) editor.draft.agentSource = result.agentSource;
          redraw();
        }, fail);
        return;
      }
      if (command === 'connect' && editor.draft) {
        submit({ type: 'startConnection', draft: Object.assign({}, editor.draft, { secret: '' }), method: value });
      } else if (command === 'help') {
        QM.api.command({ type: 'openProviderHelp', provider: value });
      } else if (command === 'refresh') {
        QM.api.refresh(value);
      } else if (command === 'enable' || command === 'disable') {
        QM.api.command({ type: 'setAccountEnabled', accountId: value, enabled: command === 'enable' });
      } else if (command === 'remove') {
        QM.confirm({
          title: tr('移除账号', 'Remove account'),
          text: t('acc.removeConfirm'),
          confirm: t('acc.removeYes'),
          cancel: t('acc.removeNo')
        }).then(function (ok) {
          if (!ok) return;
          QM.api.attempt({ type: 'removeAccount', accountId: value }).then(function (done) {
            if (!done) {
              QM.toast({
                text: t('toast.failed') + (QM.S.commandError ? ' · ' + QM.S.commandError : ''),
                kind: 'error'
              });
              return;
            }
            QM.S.accountId = null;
            redraw();
          });
        });
      }
    });
  }

  QM.accountEditor = {
    render: render,
    wire: wire,
    onState: onState,
    state: editor,
    reset: function () {
      editor.step = 0;
      editor.draft = null;
      editor.busy = false;
      editor.awaiting = false;
      editor.error = '';
      editor.hint = '';
      editor.createdId = null;
      editor.selectedColor = null;
      editor.knownIds = [];
      editor.ambiguous = false;
    }
  };
})();
