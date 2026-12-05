use egui::{vec2, Align, Align2, Frame, Layout, Margin, RichText, ScrollArea, Sense, Stroke, Ui};
use quota_adapters::{antigravity, codex, local::BUILTIN_PROVIDERS};
use quota_core::{
    config::{AccountConfig, CredentialRef},
    format::provider_meta,
    QuotaSnapshot, Status,
};

use super::{
    chrome::{at, hit, label_button, px, rule, text},
    ledger::{self, observed_label, short_time, status_label},
    tokens::{font, number, semibold, Palette},
    widgets::{draw_notice, muted_text, problem_hint, section_title},
    AccountFile, Action,
};
use crate::model::{AccountForm, CredentialKind, HarnessKind, Model};

pub fn draw(ui: &mut Ui, model: &mut Model, actions: &mut Vec<Action>) {
    let p = Palette::new(&model.theme);
    let wide = ui.available_width() >= 900.0;
    let width = ui.available_width();
    let header = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover()).0;
    text(
        ui,
        at(header, 0.0, 0.0, 190.0, 34.0),
        Align2::LEFT_CENTER,
        "账号与连接",
        semibold(18.0),
        p.ink,
    );
    let enter_demo = !model.is_demo();
    let label = if enter_demo {
        "查看演示"
    } else {
        "退出演示"
    };
    if label_button(
        ui,
        at(header, width - 315.0, 1.0, 98.0, 32.0),
        "accounts-demo",
        label,
        p,
        false,
    )
    .clicked()
    {
        actions.push(Action::SetDemo(enter_demo));
        if enter_demo {
            actions.push(Action::Show(quota_win::ipc::View::Dashboard));
        }
    }
    if label_button(
        ui,
        at(header, width - 214.0, 1.0, 98.0, 32.0),
        "discover-local",
        "接入本机",
        p,
        false,
    )
    .on_hover_text("复用其他 AI 工具在这台电脑上的登录和已配置的密钥")
    .clicked()
    {
        actions.push(Action::ConnectLocal);
    }
    if label_button(
        ui,
        at(header, width - 106.0, 1.0, 106.0, 32.0),
        "add-account",
        "添加账号",
        p,
        true,
    )
    .clicked()
    {
        start_form(model, "opencode-go");
    }

    let explanation = if model.is_demo() {
        "演示期间已暂停采集。"
    } else {
        "这台电脑已登录的工具可以直接接入。第一次连接可选择平台，按步骤登录或获取密钥。"
    };
    ui.label(
        RichText::new(explanation)
            .font(font(12.0))
            .color(p.secondary),
    );
    if model.profile_isolated {
        ui.label(
            RichText::new("独立配置档 · 日常账号请从开始菜单打开 QuotaMochi。")
                .font(font(12.0))
                .color(p.warning),
        );
    }
    if model.account_notice.is_some() {
        draw_notice(ui, model.account_notice.as_ref());
    }
    ui.add_space(16.0);

    let accounts = model.configured_accounts();
    if model
        .account_selection
        .as_ref()
        .is_none_or(|id| !accounts.iter().any(|a| a.account.id == *id))
    {
        model.account_selection = accounts
            .iter()
            .find(|a| {
                model
                    .provider_filter
                    .as_ref()
                    .is_none_or(|p| a.account.provider == *p)
            })
            .map(|a| a.account.id.clone());
    }

    if wide {
        let left_w = ((width - 20.0) * 0.327).floor();
        let body_h = (ui.available_height() - 18.0).max(220.0);
        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 20.0;
            ui.allocate_ui_with_layout(vec2(left_w, body_h), Layout::top_down(Align::Min), |ui| {
                ui.set_width(left_w);
                ScrollArea::vertical()
                    .id_salt("connection-list")
                    .max_height(body_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| list(ui, model, &accounts, p));
            });
            let right_w = (width - 20.0 - left_w).max(300.0);
            ui.allocate_ui_with_layout(vec2(right_w, body_h), Layout::top_down(Align::Min), |ui| {
                ui.set_width(right_w);
                ScrollArea::vertical()
                    .id_salt("connection-details")
                    .max_height(body_h)
                    .auto_shrink([false, false])
                    .show(ui, |ui| detail(ui, model, &accounts, p, actions));
            });
        });
    } else if model.account_form.open || model.account_selection_expanded {
        if ui.button("返回连接列表").clicked() {
            model.account_form.open = false;
            model.account_selection_expanded = false;
        }
        detail(ui, model, &accounts, p, actions);
    } else {
        list(ui, model, &accounts, p);
    }
    ui.add_space(20.0);
}

fn start_form(model: &mut Model, provider: &str) {
    model.account_form = AccountForm::for_add(provider, &model.configured_configs);
    model.account_selection_expanded = true;
    model.account_notice = None;
}

fn list(ui: &mut Ui, model: &mut Model, accounts: &[QuotaSnapshot], p: Palette) {
    ui.spacing_mut().item_spacing.y = 0.0;
    if model.provider_filter.is_some() {
        if ui.button("显示所有提供方").clicked() {
            model.provider_filter = None;
        }
        ui.add_space(8.0);
    }
    for id in ledger::provider_ids(accounts) {
        if model
            .provider_filter
            .as_deref()
            .is_some_and(|filter| filter != id)
        {
            continue;
        }
        let group: Vec<_> = accounts
            .iter()
            .filter(|a| a.account.provider == id)
            .collect();
        let (header, _) = ui.allocate_exact_size(vec2(ui.available_width(), 32.0), Sense::hover());
        let provider = provider_meta(id);
        let mark = at(header, 0.0, 6.0, 20.0, 20.0);
        ui.painter().rect_filled(mark, 4.0, p.track);
        text(
            ui,
            mark,
            Align2::CENTER_CENTER,
            provider.glyph,
            semibold(11.0),
            p.ink,
        );
        text(
            ui,
            at(header, 28.0, 0.0, header.width() - 50.0, 32.0),
            Align2::LEFT_CENTER,
            provider.name,
            semibold(14.0),
            p.ink,
        );
        let capability = match id {
            "opendesign" => "账号授权",
            "codex" => "本机登录",
            antigravity::PROVIDER => "本机登录",
            id if !BUILTIN_PROVIDERS.contains(&id) => "外部用量",
            _ => "密钥连接",
        };
        text(
            ui,
            at(header, header.width() - 116.0, 0.0, 82.0, 32.0),
            Align2::RIGHT_CENTER,
            capability,
            font(12.0),
            p.tertiary,
        );
        if label_button(
            ui,
            at(header, header.width() - 28.0, 2.0, 28.0, 28.0),
            ("add-for-provider", id),
            "＋",
            p,
            false,
        )
        .on_hover_text("为此提供方添加账号")
        .clicked()
        {
            start_form(model, id);
        }
        rule(ui, header, p.line);

        if group.is_empty() {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
            let message = "未连接 · 添加账号";
            let clickable = hit(ui, r, ("new-provider-account", id), message);
            if clickable.hovered() {
                ui.painter().rect_filled(r, 3.0, p.hover);
            }
            text(
                ui,
                at(r, 12.0, 0.0, r.width() - 24.0, 40.0),
                Align2::LEFT_CENTER,
                message,
                font(12.0),
                if clickable.hovered() {
                    p.accent
                } else {
                    p.secondary
                },
            );
            rule(ui, r, p.row);
            if clickable.clicked() {
                start_form(model, id);
            }
        }
        for account in group {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
            let id = account.account.id.as_str();
            let clicked = hit(ui, r, ("connection-list-row", id), &account.account.alias);
            let selected =
                model.account_selection.as_deref() == Some(id) && !model.account_form.open;
            if selected || clicked.hovered() {
                ui.painter()
                    .rect_filled(r, 4.0, if selected { p.raised } else { p.hover });
            }
            if selected {
                ui.painter()
                    .rect_filled(at(r, 0.0, 4.0, 2.0, 44.0), 0.0, p.accent);
            }
            let tint = if account.status == Status::Healthy && account.observed_at.is_some() {
                p.live
            } else if account.attempted_at.is_some() {
                p.critical
            } else {
                p.tertiary
            };
            let center = r.min + vec2(14.0, 16.0);
            if account.attempted_at.is_none() {
                ui.painter()
                    .circle_stroke(center, 3.0, Stroke::new(px(ui), tint));
            } else {
                ui.painter().circle_filled(center, 3.0, tint);
            }
            let disabled = account.problem.as_deref() == Some("disabled");
            text(
                ui,
                at(r, 26.0, 4.0, r.width() - 40.0, 22.0),
                Align2::LEFT_CENTER,
                &account.account.alias,
                semibold(13.0),
                if disabled { p.disabled } else { p.ink },
            );
            text(
                ui,
                at(r, 26.0, 25.0, r.width() - 40.0, 18.0),
                Align2::LEFT_CENTER,
                observed_label(account),
                font(12.0),
                if disabled { p.disabled } else { p.secondary },
            );
            rule(ui, r, p.row);
            if clicked.clicked() {
                model.account_selection = Some(id.into());
                model.account_selection_expanded = true;
                model.account_form.open = false;
                model.account_notice = None;
                ui.ctx().request_repaint();
            }
        }
    }
}

fn detail(
    ui: &mut Ui,
    model: &mut Model,
    accounts: &[QuotaSnapshot],
    p: Palette,
    actions: &mut Vec<Action>,
) {
    Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(px(ui), p.line))
        .corner_radius(6)
        .inner_margin(Margin::same(22))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            if model.account_form.open {
                draw_account_form(
                    ui,
                    &mut model.account_form,
                    &model.configured_configs,
                    p,
                    actions,
                );
                return;
            }
            let Some(account) = accounts
                .iter()
                .find(|a| Some(a.account.id.as_str()) == model.account_selection.as_deref())
            else {
                ui.label(
                    RichText::new("暂无连接账号")
                        .font(semibold(18.0))
                        .color(p.ink),
                );
                ui.add_space(6.0);
                muted_text(ui, "已在这台电脑登录过 AI 工具？点「接入本机」。", 13.0);
                muted_text(ui, "第一次用？在左边选平台，跟着登录或获取密钥。", 13.0);
                return;
            };
            let meta = provider_meta(&account.account.provider);
            let config = model
                .configured_configs
                .iter()
                .find(|c| c.account.id == account.account.id)
                .cloned();
            let antigravity = account.account.id == antigravity::LOCAL_ACCOUNT_ID
                && account.account.provider == antigravity::PROVIDER;
            let (header, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 52.0), Sense::hover());
            let mark = at(header, 0.0, 8.0, 34.0, 34.0);
            ui.painter().rect_filled(mark, 4.0, p.track);
            text(
                ui,
                mark,
                Align2::CENTER_CENTER,
                meta.glyph,
                semibold(12.0),
                p.ink,
            );
            text(
                ui,
                at(header, 48.0, 2.0, header.width() - 156.0, 26.0),
                Align2::LEFT_CENTER,
                &account.account.alias,
                semibold(18.0),
                p.ink,
            );
            text(
                ui,
                at(header, 48.0, 26.0, header.width() - 156.0, 22.0),
                Align2::LEFT_CENTER,
                &meta.name,
                font(12.0),
                p.secondary,
            );
            if let Some(config) = &config {
                if config.enabled
                    && !model.is_demo()
                    && label_button(
                        ui,
                        at(header, header.width() - 116.0, 11.0, 116.0, 30.0),
                        "test-connection",
                        "测试连接",
                        p,
                        false,
                    )
                    .clicked()
                {
                    actions.push(Action::RefreshAccount(account.account.id.clone()));
                }
            }
            ui.add_space(8.0);
            let (connection, _) =
                ui.allocate_exact_size(vec2(ui.available_width(), 64.0), Sense::hover());
            let checked = account
                .attempted_at
                .or(account.observed_at)
                .map(short_time)
                .unwrap_or_else(|| "—".into());
            let windows = account
                .meters
                .iter()
                .map(|m| m.label.as_str())
                .collect::<Vec<_>>()
                .join(" · ");
            let width = connection.width() / 3.0;
            for (idx, (label, value)) in [
                ("连接状态", status_label(account).to_owned()),
                ("最近检查", checked),
                (
                    "用量窗口",
                    if antigravity && !windows.is_empty() {
                        format!("{} 项", account.meters.len())
                    } else if windows.is_empty() {
                        "—".to_owned()
                    } else {
                        windows
                    },
                ),
            ]
            .into_iter()
            .enumerate()
            {
                let cell = at(
                    connection,
                    idx as f32 * width + if idx == 0 { 0.0 } else { 12.0 },
                    0.0,
                    width - 14.0,
                    64.0,
                );
                text(
                    ui,
                    at(cell, 0.0, 6.0, cell.width(), 20.0),
                    Align2::LEFT_CENTER,
                    label,
                    font(12.0),
                    p.tertiary,
                );
                text(
                    ui,
                    at(cell, 0.0, 26.0, cell.width(), 26.0),
                    Align2::LEFT_CENTER,
                    value,
                    if idx == 1 {
                        number(16.0)
                    } else {
                        semibold(14.0)
                    },
                    p.ink,
                );
            }
            rule(ui, connection, p.line);
            ui.add_space(12.0);

            if let Some(config) = config {
                if antigravity {
                    for meter in &account.meters {
                        ui.label(
                            RichText::new(ledger::meter_tooltip(meter, &model.theme, false))
                                .color(p.ink),
                        );
                    }
                } else {
                    ui.horizontal_wrapped(|ui| {
                        muted_text(ui, "连接方式", 12.0);
                        ui.label(
                            RichText::new(credential_summary(&config.credential)).color(p.ink),
                        );
                        ui.add_space(20.0);
                        muted_text(ui, "刷新间隔", 12.0);
                        ui.label(RichText::new(format!("{} 秒", config.poll_seconds)).color(p.ink));
                    });
                }
                if account.status != Status::Healthy {
                    ui.label(
                        RichText::new(problem_hint(account.problem.as_deref()))
                            .font(font(12.0))
                            .color(p.secondary),
                    );
                    if antigravity && config.enabled {
                        match account.problem.as_deref() {
                            Some("antigravity_cli_missing" | "antigravity_usage_unavailable") => {
                                antigravity_install(ui, actions);
                            }
                            Some("antigravity_login_required") => {
                                if ui
                                    .button("仅在 CLI 未登录时：打开 Antigravity 登录")
                                    .clicked()
                                {
                                    actions.push(Action::OpenAntigravity);
                                }
                            }
                            _ => {}
                        }
                    }
                }
                ui.add_space(16.0);
                section_title(ui, "最近采集记录", 14.0);
                let mut any = false;
                for event in model
                    .audit_events
                    .iter()
                    .filter(|ev| ev.account_id == account.account.id)
                    .take(5)
                {
                    any = true;
                    let timestamp = chrono::DateTime::parse_from_rfc3339(&event.timestamp)
                        .map(|at| short_time(at.with_timezone(&chrono::Utc)))
                        .unwrap_or_else(|_| "—".into());
                    ui.label(
                        RichText::new(format!("{}    {}", timestamp, event.summary))
                            .font(egui::FontId::monospace(12.0))
                            .color(p.secondary),
                    );
                }
                if !any {
                    muted_text(ui, "暂无采集记录", 12.0);
                }
                ui.add_space(18.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button("编辑账号").clicked() {
                        model.account_form = AccountForm::from_config(&config);
                    }
                    if ui
                        .button(if config.enabled { "停用" } else { "启用" })
                        .clicked()
                    {
                        actions.push(Action::ToggleAccountEnabled {
                            id: config.account.id.clone(),
                            enabled: !config.enabled,
                        });
                    }
                    ui.menu_button(RichText::new("更多").color(p.secondary), |ui| {
                        if ui
                            .button(
                                RichText::new(if antigravity {
                                    "断开并移除"
                                } else {
                                    "确认删除账号"
                                })
                                .color(p.critical),
                            )
                            .clicked()
                        {
                            actions.push(Action::DeleteAccount(config.account.id.clone()));
                            ui.close_menu();
                        }
                    });
                });
            } else {
                for meter in &account.meters {
                    ui.label(
                        RichText::new(ledger::meter_tooltip(meter, &model.theme, false))
                            .color(p.ink),
                    );
                }
                ui.add_space(12.0);
                if ui.button("连接此提供方").clicked() {
                    start_form(model, &account.account.provider);
                }
            }
        });
}

fn credential_summary(credential: &CredentialRef) -> &'static str {
    match credential {
        CredentialRef::WindowsCredential { .. } => "密钥（Windows 安全存储）",
        CredentialRef::Environment { .. } => "环境变量",
        CredentialRef::ProfilePath { .. } => "Codex 独立目录",
        CredentialRef::LocalCodex => "本机 Codex 登录",
        CredentialRef::LocalOpenCodeGo => "本机 OpenCode Go",
        CredentialRef::LocalOpenDesign => "OpenDesign 登录",
        CredentialRef::None => "无",
    }
}

fn draw_account_form(
    ui: &mut Ui,
    form: &mut AccountForm,
    existing: &[AccountConfig],
    p: Palette,
    actions: &mut Vec<Action>,
) {
    let editing = form.editing_id.is_some();
    let title = if editing {
        "编辑账号"
    } else {
        "添加账号"
    };
    ui.spacing_mut().item_spacing.y = 7.0;
    section_title(ui, title, 20.0);
    ui.add_space(5.0);
    section_title(ui, "平台", 13.0);
    if editing {
        ui.label(provider_meta(&form.provider).name);
    } else {
        let mut provider = form.provider.clone();
        egui::ComboBox::from_id_salt("form_provider")
            .width(220.0)
            .selected_text(provider_meta(&provider).name)
            .show_ui(ui, |ui| {
                for &id in BUILTIN_PROVIDERS {
                    ui.selectable_value(&mut provider, id.to_owned(), provider_meta(id).name);
                }
                ui.selectable_value(
                    &mut provider,
                    "harness".into(),
                    "自定义来源 · 文件 / 接口 / 命令",
                );
            });
        if provider != form.provider {
            *form = AccountForm::for_add(&provider, existing);
        }
    }

    if form.is_external() {
        draw_external_form(ui, form, p, actions);
        return;
    }

    if form.provider == antigravity::PROVIDER {
        let pending = form.antigravity_pending.is_some();
        let located = antigravity::locate_binary(form.tool_path()).is_some();
        ui.add_space(6.0);
        if located {
            muted_text(ui, "App 或 CLI 已登录？直接测试并连接。", 13.0);
        } else {
            muted_text(
                ui,
                "读取额度需要官方 Antigravity CLI，并会复用 App 的登录。",
                13.0,
            );
            ui.horizontal_wrapped(|ui| {
                antigravity_install(ui, actions);
            });
        }
        ui.add_enabled_ui(!pending, |ui| {
            cli_path_field(ui, form, actions);
            form_field(
                ui,
                "账号昵称（选填）",
                &mut form.alias,
                "Antigravity",
                false,
            );
        });
        if pending {
            ui.horizontal(|ui| {
                ui.spinner();
                muted_text(ui, "正在通过本机 Antigravity 登录只读验证额度…", 12.0);
            });
        } else if let Some(code) = form.antigravity_error.as_deref() {
            ui.label(
                RichText::new(problem_hint(Some(code)))
                    .font(font(12.0))
                    .color(p.critical),
            );
            if code == "antigravity_usage_unavailable" && located {
                ui.horizontal_wrapped(|ui| {
                    antigravity_install(ui, actions);
                });
            }
            if code == "antigravity_login_required" && located {
                ui.horizontal_wrapped(|ui| {
                    muted_text(ui, "CLI 未登录时：", 12.0);
                    if ui.link("打开 Antigravity 登录").clicked() {
                        actions.push(Action::OpenAntigravity);
                    }
                });
            }
        }
        if editing {
            antigravity_form_buttons(ui, p, form, actions, "保存设置", Action::SaveAccountForm);
        } else {
            antigravity_form_buttons(
                ui,
                p,
                form,
                actions,
                "测试并连接 Antigravity",
                Action::ConnectAntigravity,
            );
        }
        return;
    }

    ui.add_space(5.0);
    form_field(
        ui,
        "账号昵称（选填）",
        &mut form.alias,
        "例如 工作账号",
        false,
    );
    ui.add_space(6.0);
    section_title(ui, "怎么连接", 13.0);
    let local = match form.provider.as_str() {
        "codex" => Some(CredentialKind::LocalCodex),
        "opencode-go" => Some(CredentialKind::LocalOpenCodeGo),
        "opendesign" => Some(CredentialKind::LocalOpenDesign),
        _ => None,
    };
    let advanced_connection = |form: &AccountForm| {
        form.harness_kind != HarnessKind::None
            || matches!(
                form.cred_kind,
                CredentialKind::Environment | CredentialKind::ProfilePath | CredentialKind::None
            )
    };
    let was_advanced = advanced_connection(form);
    ui.horizontal_wrapped(|ui| {
        if let Some(kind) = local {
            if ui
                .selectable_label(!was_advanced && form.cred_kind == kind, "使用本机登录")
                .clicked()
            {
                form.cred_kind = kind;
                form.harness_kind = HarnessKind::None;
                form.cred_secret_input.clear();
            }
        }
        if form.provider == "codex"
            && ui
                .selectable_label(
                    form.cred_kind == CredentialKind::ProfilePath,
                    "选择其他登录目录",
                )
                .clicked()
        {
            form.cred_kind = CredentialKind::ProfilePath;
            form.harness_kind = HarnessKind::None;
            form.cred_secret_input.clear();
        }
        if form.provider != "codex" || form.cred_kind == CredentialKind::WindowsCredential {
            let label = if form.provider == "opendesign" {
                "粘贴额度授权密钥"
            } else {
                "粘贴 API 密钥"
            };
            if ui
                .selectable_label(
                    !was_advanced && form.cred_kind == CredentialKind::WindowsCredential,
                    label,
                )
                .clicked()
            {
                form.cred_kind = CredentialKind::WindowsCredential;
                form.harness_kind = HarnessKind::None;
            }
        }
        if advanced_connection(form) && form.cred_kind != CredentialKind::ProfilePath {
            muted_text(ui, "当前使用高级连接方式", 12.0);
        }
    });

    if !advanced_connection(form) {
        match form.cred_kind {
            CredentialKind::WindowsCredential => {
                let has_key = existing.iter().any(|config| {
                    Some(config.account.id.as_str()) == form.editing_id.as_deref()
                        && matches!(config.credential, CredentialRef::WindowsCredential { .. })
                });
                let placeholder = if has_key {
                    "密钥已保存 · 留空保留"
                } else if form.provider == "opendesign" {
                    "vela_ctrl_…"
                } else {
                    "粘贴平台提供的 API 密钥"
                };
                form_field(ui, "密钥", &mut form.cred_secret_input, placeholder, true);
                key_guide(ui, &form.provider, actions);
                muted_text(
                    ui,
                    "密钥由 Windows 凭据管理器保管，保存后只显示已保存状态。",
                    12.0,
                );
            }
            CredentialKind::LocalOpenCodeGo => {
                muted_text(
                    ui,
                    "在 OpenCode 里用 /connect 连接 Go 或 Go Plus 后，可复用该工作区登录；其他工作区请添加各自的密钥。",
                    12.0,
                );
                help_link(
                    ui,
                    "OpenCode Go / Go Plus 接入说明",
                    "https://opencode.ai/docs/console/go/",
                    actions,
                );
            }
            CredentialKind::LocalOpenDesign => {
                muted_text(
                    ui,
                    "先在 OpenDesign 登录有订阅的工作区，再回到这里连接。",
                    12.0,
                );
                help_link(
                    ui,
                    "OpenDesign 安装与登录",
                    "https://open-design.ai/help/getting-started/",
                    actions,
                );
            }
            _ => {}
        }
    }

    if form.provider == "codex"
        && form.harness_kind == HarnessKind::None
        && matches!(
            form.cred_kind,
            CredentialKind::LocalCodex | CredentialKind::ProfilePath
        )
    {
        if form.cred_kind == CredentialKind::ProfilePath {
            form_field(
                ui,
                "Codex 登录目录",
                &mut form.cred_profile_path,
                r"C:\…\codex-work",
                false,
            );
            browse_button(ui, "选择已有的 auth.json", AccountFile::CodexLogin, actions);
            muted_text(
                ui,
                "选择后只保存所在目录。每个独立登录目录可连接一个账号。",
                12.0,
            );
        } else {
            muted_text(
                ui,
                "已登录过 Codex CLI 可直接连接。首次使用先登录 ChatGPT 账号。",
                12.0,
            );
        }
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(
                    codex::locate_binary(form.tool_path()).is_some(),
                    egui::Button::new("打开 Codex 登录"),
                )
                .clicked()
            {
                actions.push(Action::OpenCodexLogin);
            }
            help_link(
                ui,
                "Codex 安装与登录",
                "https://developers.openai.com/codex/auth",
                actions,
            );
        });
        cli_path_field(ui, form, actions);
    }

    ui.add_space(5.0);
    egui::CollapsingHeader::new("高级设置")
        .id_salt(("account-advanced", &form.provider))
        .default_open(advanced_connection(form) && form.cred_kind != CredentialKind::ProfilePath)
        .show(ui, |ui| advanced_settings(ui, form, local, actions));

    form_buttons(
        ui,
        p,
        form,
        actions,
        if editing {
            "保存设置"
        } else {
            "连接账号"
        },
        Action::SaveAccountForm,
    );
}

fn help_link(ui: &mut Ui, label: &str, url: &'static str, actions: &mut Vec<Action>) {
    if ui.link(label).clicked() {
        actions.push(Action::OpenHelp(url));
    }
}

fn antigravity_install(ui: &mut Ui, actions: &mut Vec<Action>) {
    help_link(
        ui,
        "安装官方 Antigravity CLI",
        "https://antigravity.google/docs/install?tab=cli",
        actions,
    );
}

fn antigravity_form_buttons(
    ui: &mut Ui,
    p: Palette,
    form: &mut AccountForm,
    actions: &mut Vec<Action>,
    label: &str,
    submit: Action,
) {
    let pending = form.antigravity_pending.is_some();
    ui.add_space(9.0);
    ui.horizontal(|ui| {
        let text = if pending { "正在验证…" } else { label };
        let button = egui::Button::new(RichText::new(text).font(semibold(13.0)).color(p.on_accent))
            .fill(p.accent)
            .min_size(vec2(110.0, 32.0));
        if ui.add_enabled(!pending, button).clicked() {
            actions.push(submit);
        }
        if ui
            .add(egui::Button::new("取消").min_size(vec2(66.0, 32.0)))
            .clicked()
        {
            form.cred_secret_input.clear();
            form.antigravity_pending = None;
            form.antigravity_error = None;
            form.open = false;
        }
    });
}

fn key_guide(ui: &mut Ui, provider: &str, actions: &mut Vec<Action>) {
    match provider {
        "opendesign" => {
            muted_text(ui, "另一个工作区需要以 vela_ctrl_ 开头、拥有用量权限的额度授权。普通 Cloud API 密钥用于调用模型。", 12.0);
            ui.horizontal_wrapped(|ui| {
                help_link(
                    ui,
                    "打开 OpenDesign 工作区",
                    "https://open-design.ai/cloud/dashboard",
                    actions,
                );
                help_link(
                    ui,
                    "查看额度与权限说明",
                    "https://open-design.ai/help/billing/",
                    actions,
                );
            });
        }
        "opencode-go" => {
            muted_text(
                ui,
                "OpenCode Go 与 Go Plus 使用同一用量接口。请在对应工作区创建或复制订阅密钥；一个工作区使用一个密钥，另一个工作区请单独添加账号。",
                12.0,
            );
            ui.horizontal_wrapped(|ui| {
                help_link(
                    ui,
                    "打开 OpenCode Go / Go Plus 控制台",
                    "https://opencode.ai/console/go",
                    actions,
                );
                help_link(
                    ui,
                    "查看用量接口说明",
                    "https://opencode.ai/docs/console/go/",
                    actions,
                );
            });
        }
        "deepseek" => {
            muted_text(
                ui,
                "在 DeepSeek 开放平台创建 API 密钥，复制后粘贴到这里。",
                12.0,
            );
            help_link(
                ui,
                "前往 DeepSeek 创建 API 密钥",
                "https://platform.deepseek.com/api_keys",
                actions,
            );
        }
        _ => {}
    }
}

fn browse_button(ui: &mut Ui, label: &str, field: AccountFile, actions: &mut Vec<Action>) {
    if ui.button(label).clicked() {
        actions.push(Action::BrowseAccountFile(field));
    }
}

fn cli_path_field(ui: &mut Ui, form: &mut AccountForm, actions: &mut Vec<Action>) {
    egui::CollapsingHeader::new("选择 CLI 程序位置")
        .default_open(!form.cli_path.is_empty())
        .show(ui, |ui| {
            form_field(ui, "CLI 路径", &mut form.cli_path, "留空会自动查找", false);
            browse_button(ui, "浏览 .exe", AccountFile::ProviderCli, actions);
        });
}

fn draw_external_form(ui: &mut Ui, form: &mut AccountForm, p: Palette, actions: &mut Vec<Action>) {
    muted_text(
        ui,
        "连接任意能输出用量 JSON 的工具。选择一种模板开始。",
        13.0,
    );
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut form.harness_kind, HarnessKind::File, "JSON 文件");
        ui.selectable_value(&mut form.harness_kind, HarnessKind::Http, "HTTP 接口");
        ui.selectable_value(&mut form.harness_kind, HarnessKind::Cli, "CLI 命令");
    });
    harness_fields(ui, form, actions);
    form_field(ui, "账号昵称", &mut form.alias, "例如 我的用量", false);
    if form.editing_id.is_none() {
        form_field(
            ui,
            "账号 ID",
            &mut form.id,
            "对应 JSON 的 account.id",
            false,
        );
        form_field(
            ui,
            "来源 ID（选填）",
            &mut form.custom_provider,
            "对应 account.provider，默认 harness",
            false,
        );
    }
    if ui.button("复制 Agent 模板命令").clicked() {
        ui.ctx().copy_text("aqd source templates --json".into());
    }
    egui::CollapsingHeader::new("刷新与数据有效期").show(ui, |ui| polling_fields(ui, form));
    form_buttons(ui, p, form, actions, "保存来源", Action::SaveAccountForm);
}

fn form_field(ui: &mut Ui, label: &str, value: &mut String, hint: &str, password: bool) {
    muted_text(ui, label, 12.0);
    ui.add(
        egui::TextEdit::singleline(value)
            .desired_width(ui.available_width().min(350.0))
            .hint_text(hint)
            .password(password),
    );
}

fn form_buttons(
    ui: &mut Ui,
    p: Palette,
    form: &mut AccountForm,
    actions: &mut Vec<Action>,
    label: &str,
    submit: Action,
) {
    ui.add_space(9.0);
    ui.horizontal(|ui| {
        let button =
            egui::Button::new(RichText::new(label).font(semibold(13.0)).color(p.on_accent))
                .fill(p.accent)
                .min_size(vec2(110.0, 32.0));
        if ui.add(button).clicked() {
            actions.push(submit);
        }
        if ui
            .add(egui::Button::new("取消").min_size(vec2(66.0, 32.0)))
            .clicked()
        {
            form.cred_secret_input.clear();
            form.open = false;
        }
    });
}

fn advanced_settings(
    ui: &mut Ui,
    form: &mut AccountForm,
    local: Option<CredentialKind>,
    actions: &mut Vec<Action>,
) {
    let editing = form.editing_id.is_some();
    ui.horizontal_wrapped(|ui| {
        muted_text(ui, "连接方式", 12.0);
        if let Some(kind) = local {
            ui.selectable_value(&mut form.cred_kind, kind, "本机登录");
        }
        if form.provider != "codex" {
            ui.selectable_value(
                &mut form.cred_kind,
                CredentialKind::WindowsCredential,
                "密钥",
            );
        }
        ui.selectable_value(&mut form.cred_kind, CredentialKind::Environment, "环境变量");
        if form.provider == "codex" {
            ui.selectable_value(&mut form.cred_kind, CredentialKind::ProfilePath, "独立目录");
        }
        ui.selectable_value(&mut form.cred_kind, CredentialKind::None, "无");
    });
    if form.harness_kind == HarnessKind::None {
        match form.cred_kind {
            CredentialKind::Environment => {
                let hint = match form.provider.as_str() {
                    "opendesign" => "OPENDESIGN_CONTROL_KEY",
                    "opencode-go" => "OpenCodeGoKeyG",
                    _ => "DEEPSEEK_API_KEY",
                };
                form_field(ui, "环境变量名", &mut form.cred_env_var, hint, false);
            }
            CredentialKind::ProfilePath => form_field(
                ui,
                "独立 CODEX_HOME 目录",
                &mut form.cred_profile_path,
                r"例如 C:\CodexProfiles\work",
                false,
            ),
            _ => {}
        }
        if form.supports_base_url() {
            form_field(
                ui,
                "自定义服务地址",
                &mut form.base_url,
                "留空使用官方地址",
                false,
            );
        }
    }

    ui.add_space(4.0);
    section_title(ui, "外部用量来源（Harness）", 13.0);
    muted_text(
        ui,
        "如果你有自己的用量工具，可以让它把额度交给这里显示。",
        12.0,
    );
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(&mut form.harness_kind, HarnessKind::None, "关闭");
        ui.selectable_value(&mut form.harness_kind, HarnessKind::File, "本地文件");
        ui.selectable_value(&mut form.harness_kind, HarnessKind::Cli, "本地命令");
        ui.selectable_value(&mut form.harness_kind, HarnessKind::Http, "Web 地址");
    });
    harness_fields(ui, form, actions);
    polling_fields(ui, form);
    ui.add_space(4.0);
    ui.add_enabled_ui(!editing, |ui| {
        form_field(ui, "账号 ID（选填）", &mut form.id, "留空自动生成", false);
    });
    form_field(
        ui,
        "详情显示名（选填）",
        &mut form.name,
        "留空使用昵称",
        false,
    );
}

fn harness_fields(ui: &mut Ui, form: &mut AccountForm, actions: &mut Vec<Action>) {
    match form.harness_kind {
        HarnessKind::Cli => {
            form_field(
                ui,
                "返回用量 JSON 的程序",
                &mut form.harness_executable,
                r"C:\tools\quota.exe",
                false,
            );
            browse_button(ui, "浏览 .exe", AccountFile::HarnessCli, actions);
            form_field(
                ui,
                "命令参数（选填，JSON 数组）",
                &mut form.harness_args,
                r#"["--usage", "work account"]"#,
                false,
            );
        }
        HarnessKind::Http => {
            form_field(
                ui,
                "返回用量 JSON 的网址",
                &mut form.harness_url,
                "https://…",
                false,
            );
            form_field(
                ui,
                "授权请求头环境变量（选填）",
                &mut form.harness_auth_env,
                "",
                false,
            );
        }
        HarnessKind::File => {
            form_field(
                ui,
                "用量 JSON 文件",
                &mut form.harness_file,
                r"C:\tools\quota.json",
                false,
            );
            browse_button(ui, "选择 JSON 文件", AccountFile::HarnessJson, actions);
        }
        HarnessKind::None => {}
    }
}

fn polling_fields(ui: &mut Ui, form: &mut AccountForm) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        muted_text(ui, "刷新间隔（秒）", 12.0);
        ui.add(egui::TextEdit::singleline(&mut form.poll_seconds).desired_width(55.0));
        muted_text(ui, "数据有效期（秒）", 12.0);
        ui.add(egui::TextEdit::singleline(&mut form.ttl_seconds).desired_width(55.0));
        ui.checkbox(&mut form.enabled, "自动刷新");
    });
}
