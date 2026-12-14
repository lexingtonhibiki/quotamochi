/* QuotaMochi · 账号编辑器（连接向导 + 编辑）
 * 全部经由 Dashboard API v1：accountEditor / saveAccount / browseAccount / startConnection /
 * openApproval / cancelAccount / connectLocal / setAccountEnabled / removeAccount /
 * openProviderHelp / setDemo / setAccountColor。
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
    knownIds: [],       /* 这次保存之前就存在的账号 ID */
    ambiguous: false
  };

  var HELP = {
    'opencode-go': ['打开 OpenCode Go 控制台', 'Open the OpenCode Go console'],
    codex: ['Codex 登录指南', 'Codex sign-in guide'],
    opendesign: ['打开 OpenDesign 网页', 'Open OpenDesign in your browser'],
    deepseek: ['打开 DeepSeek API 密钥页面', 'Open the DeepSeek API keys page'],
    'command-code': ['打开 Command Code Studio', 'Open Command Code Studio'],
    antigravity: ['Antigravity 安装与登录指南', 'Antigravity installation and sign-in guide']
  };

  var TEMPLATE = JSON.stringify({
    type: 'quotamochi.source',
    schemaVersion: 1,
    account: { id: 'my-agent', alias: 'My Agent', name: 'My Agent', provider: 'my-agent' },
    harness: { kind: 'file', path: 'C:/Tools/quota-snapshot.json' }
  }, null, 2);

  var STEPS = ['acc.wiz.step1', 'acc.wiz.step2', 'acc.wiz.step3', 'acc.wiz.step4'];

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
      (opts.readonly ? ' readonly' : '') + '>';
    return '<label class="editor-field"><span>' + U.esc(label) + '</span>' + input + '</label>' +
      (opts.browse ? button(t('common.browse'), 'browse', opts.browse) : '');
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
    var provider = (QM.S.providers || []).filter(function (p) { return p.id === id; })[0];
    if (id === 'harness') return tr('自定义来源', 'Custom source');
    return provider ? provider.name : id;
  }

  function helpLink(id) {
    if (!Object.prototype.hasOwnProperty.call(HELP, id)) return '';
    return '<button type="button" class="btn btn-ghost btn-sm" data-account-action="help" data-value="' +
      U.esc(id) + '">' + U.esc(tr(HELP[id][0], HELP[id][1])) + '</button>';
  }

  function notice(op) {
    var message = editor.error || editor.hint || (op && op.notice && op.notice.text);
    if (!message) return '';
    var kind = editor.error ? 'error' : (op && op.notice && op.notice.kind === 'error') ? 'error'
      : (op && op.notice && op.notice.kind === 'success') ? 'success' : '';
    return '<p class="editor-message" role="status" data-kind="' + kind + '">' + U.esc(message) + '</p>';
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
    if (f.provider === 'antigravity' && f.harness === 'none') {
      return '<p class="note">' + U.esc(tr('复用已登录的 Antigravity。先测试本机连接；需要登录时再启动官方 CLI。',
        'Try the existing Antigravity session first. Start the official CLI login if needed.')) + '</p>' +
        '<div class="editor-actions">' + button(tr('打开 Antigravity 登录', 'Open Antigravity sign-in'), 'connect', 'antigravity') +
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
    var isTool = f.provider === 'codex' || f.provider === 'antigravity';
    var approval = op && op.approvalCode && editor.awaiting
      ? '<p role="status">' + U.esc(t('acc.wiz.auth.code')) + ' <code>' + U.esc(op.approvalCode) + '</code> ' +
        button(t('acc.wiz.auth.reopen'), 'approval') + '</p>'
      : '';
    var advanced = '<details data-account-advanced' + (editor.advanced ? ' open' : '') + '><summary>' +
      U.esc(t('acc.advanced')) + '</summary><div class="editor-grid">' +
      (source ? '' : sourceForm(f, false)) +
      (!f.editingId && source ? field(t('acc.customProvider'), 'customProvider', f.customProvider) : '') +
      field(t('acc.id'), 'id', f.id, { readonly: !!f.editingId }) +
      field(t('acc.name'), 'name', f.name) +
      (isTool ? field(t('acc.cliPath'), 'cliPath', f.cliPath, { browse: 'providerCli' }) : '') +
      (f.provider === 'opendesign' || f.provider === 'antigravity' ? '' : field(t('acc.baseUrl'), 'baseUrl', f.baseUrl)) +
      field(t('acc.poll'), 'pollSeconds', f.pollSeconds) +
      field(t('acc.ttl'), 'ttlSeconds', f.ttlSeconds) + '</div></details>';

    return '<form id="account-editor" class="editor-form">' +
      '<h2>' + U.esc(f.editingId ? t('common.edit') + ' · ' + providerName(f.provider) : t('acc.wiz.title')) + '</h2>' +
      '<fieldset' + (busy ? ' disabled' : '') + ' style="border:0;padding:0;margin:0">' +
      '<div class="editor-grid">' +
      field(t('acc.alias'), 'alias', f.alias) +
      (source ? '' : field(t('acc.shortName'), '__short', shortOf(f), { readonly: true })) +
      '</div>' +
      '<p class="note">' + U.esc(t('acc.secretNote')) + '</p>' +
      (source ? sourceForm(f, true) : credentialForm(f)) + advanced +
      '<div class="editor-actions">' +
      '<button class="btn btn-primary" type="submit">' +
      U.esc(f.editingId ? t('acc.save') : t('acc.test')) + '</button>' +
      button(t('common.cancel'), 'cancel') +
      '</div></fieldset>' +
      (busy ? '<div class="wait-state"><span class="spin" aria-hidden="true"></span>' +
        U.esc(editor.awaiting ? t('acc.wiz.auth.waiting') : t('acc.testing')) + '</div>' : '') +
      approval + notice(op) + '</form>';
  }

  /** 短名由宿主派生，不可编辑（AccountEditor 没有该字段）。 */
  function shortOf(f) {
    var id = f.editingId;
    if (!id) return t('common.unknown');
    var row = (QM.view || []).filter(function (r) { return r.accountId === id; })[0];
    return row && row.short ? row.short : t('common.unknown');
  }

  /**
   * 保存后定位新账号：优先用草稿里的显式 ID（用户输入或模板字段），
   * 其次用「这次保存唯一新增的账号」。默认 / 导入模板 / 浏览器授权的 ID 由 Rust 决定，
   * 草稿为空时两者都说不清，就不做猜测。
   */
  function resolveCreated() {
    var accounts = QM.S.accounts || [];
    var draftId = editor.draft && editor.draft.fields ? editor.draft.fields.id : '';
    if (draftId && accounts.some(function (a) { return a.account.id === draftId; })) return draftId;
    var added = accounts.filter(function (a) { return editor.knownIds.indexOf(a.account.id) < 0; });
    return added.length === 1 ? added[0].account.id : null;
  }

  /** 认不出新账号时：给出明确的「已连接」状态和后续编辑入口，不静默结束。 */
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

  function nameStepHtml(op) {
    var id = editor.createdId;
    var entry = (QM.S.accounts || []).filter(function (a) { return a.account.id === id; })[0];
    var alias = entry ? entry.account.alias : '';
    var swatches = QM.PALETTE.map(function (item) {
      var hex = QM.S.mode === 'dark' ? item.dark : item.light;
      return '<button type="button" class="swatch" role="radio" aria-checked="false" data-acct-color="' +
        U.esc(hex) + '" title="' + U.esc(item.zh) + '" style="background:' + U.esc(hex) + '"></button>';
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
      '<button class="btn btn-primary" type="submit">' + U.esc(t('acc.wiz.finish')) + '</button>' +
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
      panel.innerHTML = stepsHtml() + formHtml(op);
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

    var selected = (S.accounts || []).filter(function (a) { return a.account.id === S.accountId; })[0];
    if (!selected) {
      panel.innerHTML = '<h2>' + U.esc(t('acc.wiz.title')) + '</h2>' +
        '<p class="note">' + U.esc(tr('选择平台开始，或发现这台电脑上已有的登录。',
          'Choose a provider, or discover existing sign-ins on this computer.')) + '</p>' +
        '<div class="source-grid">' +
        (S.providers || []).map(function (provider) {
          return '<button type="button" class="source-card" data-account-action="add" data-value="' +
            U.esc(provider.id) + '"><b>' + U.esc(providerName(provider.id)) + '</b><span>' +
            U.esc(provider.code || provider.id) + '</span></button>';
        }).join('') + '</div>' + notice(op);
      return;
    }
    var account = selected.account;
    var statusText = !selected.enabled ? t('acc.disabled')
      : selected.status ? QM.format.accountReason(selected.status, S.lang) || t('acc.connected')
      : t('acc.never');
    panel.innerHTML = '<h2>' + U.esc(account.alias) + '</h2>' +
      '<p class="note">' + U.esc(providerName(account.provider)) + ' · ' + U.esc(statusText) + '</p>' +
      '<div class="editor-actions">' +
      button(t('common.edit'), 'edit', account.id) +
      button(t('chrome.refresh'), 'refresh', account.id) +
      button(selected.enabled ? t('acc.disabled') : t('common.show'), selected.enabled ? 'disable' : 'enable', account.id) +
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
      /* 记下保存前已有的账号：保存后唯一新增的那个就是这次建的账号。 */
      editor.knownIds = (QM.S.accounts || []).map(function (a) { return a.account.id; });
      redraw();
      QM.api.send(action, false).then(function () {
        editor.busy = false;
        if (action.type === 'saveAccount' || action.method === 'openDesign') {
          editor.draft.secret = '';
          editor.awaiting = true;
          if (action.method === 'openDesign') editor.hint = tr('请在浏览器同意，然后返回这里。', 'Approve in your browser and return here.');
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
        var alias = root.querySelector('[data-name=alias]');
        var id = editor.createdId;
        if (!id) { editor.step = 0; redraw(); return; }
        editor.busy = true;
        QM.api.send({ type: 'accountEditor', provider: null, accountId: id }, false).then(function (fields) {
          fields.alias = alias ? alias.value : fields.alias;
          return QM.api.send({ type: 'saveAccount', draft: { fields: fields, secret: '', agentSource: '' } }, false);
        }).then(function () {
          editor.busy = false;
          editor.step = 0;
          editor.createdId = null;
          QM.S.accountId = id;
          QM.api.fetchState();
        }, fail);
      }
    });

    root.addEventListener('input', function (event) {
      var key = event.target.dataset.draft;
      if (!editor.draft || !key || key === '__short') return;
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
      var swatch = event.target.closest('[data-acct-color]');
      if (swatch) {
        var hex = swatch.getAttribute('data-acct-color');
        var rgb = U.toRgb(hex);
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
        QM.api.command({ type: 'cancelAccount' });
        redraw();
        return;
      }
      if (command === 'approval') { QM.api.command({ type: 'openApproval' }); return; }
      if (command === 'step3') { editor.step = 3; redraw(); return; }
      if (command === 'step4') { editor.step = 4; redraw(); return; }
      if (command === 'finish') {
        /* 认不出新账号：回到账号列表，由用户选中后编辑。 */
        editor.step = 0;
        editor.createdId = null;
        editor.ambiguous = false;
        editor.draft = null;
        redraw();
        return;
      }
      if (editor.busy || editor.awaiting) return;

      if (command === 'add' || command === 'edit') {
        var token = ++editor.sequence;
        if (command === 'edit') QM.S.accountId = value;
        QM.api.send({
          type: 'accountEditor',
          provider: command === 'add' ? value : null,
          accountId: command === 'edit' ? value : null
        }, false).then(function (fields) {
          if (token !== editor.sequence) return;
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
        /* 删除会连本机凭据一起删，必须先确认；取消时什么都不做。 */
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
      editor.knownIds = [];
      editor.ambiguous = false;
    }
  };
})();
