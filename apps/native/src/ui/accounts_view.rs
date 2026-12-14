use egui::{pos2, vec2, Align, Align2, Frame, Layout, Margin, Rect, RichText, ScrollArea, Sense, Stroke, Ui};
use quota_adapters::{
    antigravity, codex,
    local::{default_key_env, BUILTIN_PROVIDERS},
    opendesign,
};
use quota_core::{
    config::{AccountConfig, CredentialRef, HarnessConfig},
    format::{percentage, provider_meta},
    QuotaSnapshot, Status,
};

use super::{
    chrome::{at, hit, label_button, px, rule, text},
    ledger::{self, observed_label, short_time, status_label, RowStyle},
    tokens::{font, number, semibold, Palette},
    widgets::{draw_notice, muted_text, problem_hint, section_title},
    AccountFile, Action,
};
use crate::{
    agent_source, i18n,
    model::{AccountForm, CredentialKind, HarnessKind, Model},
};

pub fn draw(ui: &mut Ui, model: &mut Model, actions: &mut Vec<Action>) {
    let p = Palette::new(&model.theme);
    let wide = ui.available_width() >= 900.0;
    let width = ui.available_width();
    let english = crate::i18n::english();
    let local_button_width = if english { 138.0 } else { 98.0 };
    let narrow_header = width < 760.0;
    let header_height = if narrow_header { 74.0 } else { 34.0 };
    let header = ui.allocate_exact_size(vec2(width, header_height), Sense::hover()).0;
    let title = crate::i18n::tr("账号与连接");
    let title_width = ui
        .painter()
        .layout_no_wrap(title.into(), semibold(18.0), p.ink)
        .size()
        .x
        .ceil();
    let back_label = crate::i18n::text("返回总览", "Back to overview");
    let back_width = (ui
        .painter()
        .layout_no_wrap(back_label.into(), semibold(13.0), p.ink)
        .size()
        .x
        .ceil()
        + 18.0)
        .clamp(96.0, 150.0);
    let back_x = if narrow_header {
        width - back_width
    } else {
        title_width + 16.0
    };
    text(
        ui,
        at(
            header,
            0.0,
            0.0,
            if narrow_header {
                (back_x - 8.0).max(40.0)
            } else {
                260.0
            },
            34.0,
        ),
        Align2::LEFT_CENTER,
        title,
        semibold(18.0),
        p.ink,
    );
    if label_button(
        ui,
        at(header, back_x, 1.0, back_width, 32.0),
        "accounts-back-overview",
        back_label,
        p,
        false,
    )
    .clicked()
    {
        actions.push(Action::Show(quota_win::ipc::View::Dashboard));
    }
    let enter_demo = !model.is_demo();
    let demo_label = if enter_demo {
        crate::i18n::tr("查看演示")
    } else {
        crate::i18n::tr("退出演示")
    };
    let measure = |label: &str| {
        ui.painter()
            .layout_no_wrap(label.into(), semibold(13.0), p.ink)
            .size()
            .x
            .ceil()
            + 18.0
    };
    let demo_width = if narrow_header {
        measure(demo_label).clamp(72.0, 98.0)
    } else {
        98.0
    };
    let local_width = if narrow_header {
        measure(crate::i18n::tr("接入本机")).clamp(98.0, local_button_width)
    } else {
        local_button_width
    };
    let add_width = if narrow_header {
        measure(crate::i18n::tr("添加账号")).clamp(90.0, 106.0)
    } else {
        106.0
    };
    let row_y = if narrow_header { 38.0 } else { 1.0 };
    let add_x = width - add_width;
    let local_x = if narrow_header {
        add_x - 8.0 - local_width
    } else {
        width - 116.0 - local_button_width
    };
    let demo_x = if narrow_header {
        (local_x - 8.0 - demo_width).max(0.0)
    } else {
        local_x - 101.0
    };
    if label_button(
        ui,
        at(header, demo_x, row_y, demo_width, 32.0),
        "accounts-demo",
        demo_label,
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
        at(header, local_x, row_y, local_width, 32.0),
        "discover-local",
        crate::i18n::tr("接入本机"),
        p,
        false,
    )
    .on_hover_text(crate::i18n::text(
        "复用其他 AI 工具在这台电脑上的登录和已配置的密钥",
        "Reuse supported sign-ins and credentials on this computer",
    ))
    .clicked()
    {
        actions.push(Action::ConnectLocal);
    }
    if label_button(
        ui,
        at(header, add_x, row_y, add_width, 32.0),
        "add-account",
        crate::i18n::tr("添加账号"),
        p,
        true,
    )
    .clicked()
    {
        start_form(model, "opencode-go");
    }

    let explanation = if model.is_demo() {
        crate::i18n::tr("演示期间已暂停采集。")
    } else {
        crate::i18n::tr(
            "这台电脑已登录的工具可以直接接入。第一次连接可选择平台，按步骤登录或获取密钥。",
        )
    };
    ui.label(
        RichText::new(explanation)
            .font(font(12.0))
            .color(p.secondary),
    );
    if model.profile_isolated {
        ui.label(
            RichText::new(crate::i18n::tr(
                "独立配置档 · 日常账号请从开始菜单打开 QuotaMochi。",
            ))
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
        if ui.button(crate::i18n::tr("返回连接列表")).clicked() {
            dismiss_form(&mut model.account_form);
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
        if ui.button(crate::i18n::tr("显示所有提供方")).clicked() {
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
            at(header, 28.0, 0.0, header.width() - 182.0, 32.0),
            Align2::LEFT_CENTER,
            crate::i18n::tr(&provider.name),
            semibold(14.0),
            p.ink,
        );
        let capability = match id {
            "opendesign" => crate::i18n::tr("账号授权"),
            "codex" => crate::i18n::tr("本机登录"),
            antigravity::PROVIDER => crate::i18n::tr("本机登录"),
            id if !BUILTIN_PROVIDERS.contains(&id) => crate::i18n::tr("外部用量"),
            _ => crate::i18n::tr("密钥连接"),
        };
        text(
            ui,
            at(header, header.width() - 150.0, 0.0, 116.0, 32.0),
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
        .on_hover_text(crate::i18n::text(
            "为此提供方添加账号",
            "Add an account for this provider",
        ))
        .clicked()
        {
            start_form(model, id);
        }
        rule(ui, header, p.line);

        if group.is_empty() {
            let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 40.0), Sense::hover());
            let message = crate::i18n::tr("未连接 · 添加账号");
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
                crate::i18n::account_label(id, &account.account.alias),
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
                dismiss_form(&mut model.account_form);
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
                    RichText::new(crate::i18n::tr("暂无连接账号"))
                        .font(semibold(18.0))
                        .color(p.ink),
                );
                ui.add_space(6.0);
                muted_text(
                    ui,
                    crate::i18n::tr("已在这台电脑登录过 AI 工具？点「接入本机」。"),
                    13.0,
                );
                muted_text(
                    ui,
                    crate::i18n::tr("第一次用？在左边选平台，跟着登录或获取密钥。"),
                    13.0,
                );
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
                crate::i18n::account_label(&account.account.id, &account.account.alias),
                semibold(18.0),
                p.ink,
            );
            text(
                ui,
                at(header, 48.0, 26.0, header.width() - 156.0, 22.0),
                Align2::LEFT_CENTER,
                crate::i18n::tr(&meta.name),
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
                        crate::i18n::tr("测试连接"),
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
                (
                    crate::i18n::tr("连接状态"),
                    status_label(account).to_owned(),
                ),
                (crate::i18n::tr("最近检查"), checked),
                (
                    crate::i18n::tr("用量窗口"),
                    if antigravity && !windows.is_empty() {
                        crate::i18n::format!("{} 项", "{} items", account.meters.len())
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
                    meter_readings(ui, account, model, p);
                } else {
                    ui.horizontal_wrapped(|ui| {
                        muted_text(ui, crate::i18n::tr("连接方式"), 12.0);
                        ui.label(
                            RichText::new(connection_summary(&config)).color(p.ink),
                        );
                        ui.add_space(20.0);
                        muted_text(ui, i18n::text("采样周期", "Sampling interval"), 12.0);
                        ui.label(
                            RichText::new(i18n::format!(
                                "全局 {} 秒",
                                "Global {} s",
                                model.appearance.sample_interval_seconds
                            ))
                            .color(p.ink),
                        );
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
                                    .button(i18n::text("仅在 CLI 未登录时：打开 Antigravity 登录", "Open Antigravity if the CLI is signed out"))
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
                section_title(ui, crate::i18n::tr("最近采集记录"), 14.0);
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
                    muted_text(ui, crate::i18n::tr("暂无采集记录"), 12.0);
                }
                ui.add_space(18.0);
                ui.horizontal_wrapped(|ui| {
                    if ui.button(crate::i18n::tr("编辑账号")).clicked() {
                        model.account_form = AccountForm::from_config(&config);
                    }
                    if ui
                        .button(if config.enabled {
                            crate::i18n::tr("停用")
                        } else {
                            crate::i18n::tr("启用")
                        })
                        .clicked()
                    {
                        actions.push(Action::ToggleAccountEnabled {
                            id: config.account.id.clone(),
                            enabled: !config.enabled,
                        });
                    }
                    ui.menu_button(
                        RichText::new(crate::i18n::tr("更多")).color(p.secondary),
                        |ui| {
                            if ui
                                .button(
                                    RichText::new(if antigravity {
                                        crate::i18n::tr("断开并移除")
                                    } else {
                                        crate::i18n::tr("确认删除账号")
                                    })
                                    .color(p.critical),
                                )
                                .clicked()
                            {
                                actions.push(Action::DeleteAccount(config.account.id.clone()));
                                ui.close_menu();
                            }
                        },
                    );
                });
            } else {
                meter_readings(ui, account, model, p);
                ui.add_space(12.0);
                if ui.button(crate::i18n::tr("连接此提供方")).clicked() {
                    start_form(model, &account.account.provider);
                }
            }
        });
}

/// Every window this account reports, as the same ring the widget and the
/// overview draw, so one reading looks the same on every screen.
fn meter_readings(ui: &mut Ui, account: &QuotaSnapshot, model: &Model, p: Palette) {
    let style = RowStyle {
        p,
        theme: &model.theme,
        appearance: &model.appearance,
        now: chrono::Utc::now(),
        show_used: false,
        compact: false,
        show_reset: true,
        recent: None,
        show_recent: false,
        heat: None,
        preview: None,
        reduce_motion: model.reduce_motion(),
        balance_debits: None,
    };
    let width = ui.available_width();
    for meter in &account.meters {
        let (row, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
        // The window's own line: its name, the reading, when it comes back, and
        // a thin bar carrying the share that is left. A ring would spend the
        // row's height on a shape and leave the number small.
        let bar = super::meter::aligned(
            ui,
            Rect::from_min_max(
                pos2(row.left(), row.bottom() - 4.0),
                pos2(row.right(), row.bottom() - 1.0),
            ),
        );
        let head = Rect::from_min_max(pos2(row.left(), row.top()), pos2(row.right(), row.center().y));
        let foot = Rect::from_min_max(
            pos2(row.left(), row.center().y),
            pos2(row.right(), row.bottom() - 6.0),
        );
        text(
            ui,
            head,
            Align2::LEFT_CENTER,
            &meter.label,
            semibold(12.5),
            p.ink,
        );
        let cached = account.status != Status::Healthy;
        let remaining = percentage(&meter.limit);
        super::meter::paint_track(ui, bar, p, false);
        if let Some(left) = remaining {
            let fill = if cached {
                p.tertiary
            } else {
                style.quota_color(left)
            };
            super::meter::paint_fill(ui, bar, left, fill, false);
            if !cached {
                super::meter::paint_edge(ui, bar, left, fill, 2.0);
            }
        } else {
            super::meter::paint_absent(ui, bar, p.tertiary);
        }
        let reset = match meter.reset {
            quota_core::Reset::At { at } if at > style.now => crate::i18n::format!(
                "{} 后恢复",
                "resets in {}",
                ledger::compact_time((at - style.now).num_seconds())
            ),
            quota_core::Reset::At { at } => short_time(at),
            quota_core::Reset::Unknown => crate::i18n::tr("时间未知").to_owned(),
            quota_core::Reset::None => String::new(),
        };
        text(
            ui,
            foot,
            Align2::LEFT_CENTER,
            ledger::value(meter, &model.theme, false),
            number(12.0),
            p.secondary,
        );
        if !reset.is_empty() {
            text(
                ui,
                foot,
                Align2::RIGHT_CENTER,
                reset,
                font(11.5),
                p.tertiary,
            );
        }
    }
}

fn connection_summary(config: &AccountConfig) -> &'static str {
    if let Some(harness) = &config.harness {
        return source_kind(harness);
    }
    match &config.credential {
        CredentialRef::WindowsCredential { .. } => crate::i18n::tr("密钥（Windows 安全存储）"),
        CredentialRef::Environment { .. } => crate::i18n::tr("环境变量"),
        CredentialRef::ProfilePath { .. } => crate::i18n::tr("Codex 独立目录"),
        CredentialRef::LocalCodex => crate::i18n::tr("本机 Codex 登录"),
        CredentialRef::LocalOpenCodeGo => crate::i18n::tr("本机 OpenCode Go"),
        CredentialRef::LocalOpenDesign => crate::i18n::tr("OpenDesign 登录"),
        CredentialRef::None => crate::i18n::tr("无"),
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
        crate::i18n::tr("编辑账号")
    } else {
        crate::i18n::tr("添加账号")
    };
    ui.spacing_mut().item_spacing.y = 7.0;
    section_title(ui, title, 20.0);
    ui.add_space(5.0);
    if form.probe_id.is_some() {
        if let Some(login) = &form.browser_login {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(if login.approval.is_some() {
                    i18n::text("等待浏览器授权", "Waiting for browser approval")
                } else {
                    i18n::text("正在准备授权链接…", "Preparing the approval link…")
                });
            });
            if let Some((_, code)) = &login.approval {
                muted_text(ui, i18n::text(
                    "在浏览器选择账号和工作区并批准。若页面要求验证码，请输入下面这串字符。通过后会自动验证并连接。",
                    "Approve in your browser with the account and workspace you want. If asked, enter the code below. QuotaMochi then verifies quota and connects automatically.",
                ), 13.0);
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(code).monospace().strong());
                    if ui.button(i18n::text("复制验证码", "Copy code")).clicked() {
                        ui.ctx().copy_text(code.clone());
                    }
                    if browser_link(ui, i18n::text("重新打开授权页", "Reopen approval page")) {
                        actions.push(Action::ReopenOpenDesignApproval);
                    }
                });
            }
            if ui.button(i18n::text("取消授权", "Cancel approval")).clicked() {
                form.probe_id = None;
                form.browser_login = None;
            }
            return;
        }
        ui.horizontal(|ui| {
            ui.spinner();
            ui.label(i18n::text("正在测试连接…", "Testing the connection…"));
        });
        if ui.button(i18n::text("取消", "Cancel")).clicked() {
            dismiss_form(form);
        }
        return;
    }
    section_title(ui, crate::i18n::tr("平台"), 13.0);
    if editing {
        ui.label(crate::i18n::tr(&provider_meta(&form.provider).name));
    } else {
        let mut provider = form.provider.clone();
        egui::ComboBox::from_id_salt("form_provider")
            .width(220.0)
            .height(275.0)
            .selected_text(crate::i18n::tr(&provider_meta(&provider).name))
            .show_ui(ui, |ui| {
                for &id in BUILTIN_PROVIDERS {
                    ui.selectable_value(
                        &mut provider,
                        id.to_owned(),
                        crate::i18n::tr(&provider_meta(id).name),
                    );
                }
                ui.selectable_value(
                    &mut provider,
                    "harness".into(),
                    crate::i18n::tr("自定义来源 · 文件 / 接口 / 命令"),
                );
            });
        if provider != form.provider {
            *form = AccountForm::for_add(&provider, existing);
        }
    }

    if form.is_external() {
        draw_external_form(ui, form, existing, p, actions);
        return;
    }

    if form.provider == antigravity::PROVIDER {
        let pending = form.antigravity_pending.is_some();
        let located = antigravity::locate_binary(form.tool_path()).is_some();
        ui.add_space(6.0);
        if located {
            muted_text(ui, i18n::text("App 或 CLI 已登录？直接测试并连接。", "Signed in through the app or CLI? Test and connect."), 13.0);
        } else {
            muted_text(
                ui,
                i18n::text("读取额度需要官方 Antigravity CLI，并会复用 App 的登录。", "Reading quota requires the official Antigravity CLI, which can reuse your app sign-in."),
                13.0,
            );
            ui.horizontal_wrapped(|ui| {
                antigravity_install(ui, actions);
            });
        }
        ui.add_enabled_ui(!pending, |ui| {
            cli_path_field(ui, form, !located, actions);
            form_field(
                ui,
                crate::i18n::tr("账号昵称（选填）"),
                &mut form.alias,
                "Antigravity",
                false,
            );
        });
        if pending {
            ui.horizontal(|ui| {
                ui.spinner();
                muted_text(ui, i18n::text("正在通过本机 Antigravity 登录只读验证额度…", "Reading quota through your local Antigravity sign-in…"), 12.0);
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
                    muted_text(ui, i18n::text("CLI 未登录时：", "If the CLI is signed out:"), 12.0);
                    if ui.link(crate::i18n::tr("打开 Antigravity 登录")).clicked() {
                        actions.push(Action::OpenAntigravity);
                    }
                });
            }
        }
        if editing {
            antigravity_form_buttons(ui, p, form, actions, crate::i18n::tr("保存设置"), Action::SaveAccountForm);
        } else {
            antigravity_form_buttons(
                ui,
                p,
                form,
                actions,
                i18n::text("测试并连接 Antigravity", "Test & connect Antigravity"),
                Action::ConnectAntigravity,
            );
        }
        return;
    }

    ui.add_space(5.0);
    form_field(
        ui,
        crate::i18n::tr("账号昵称（选填）"),
        &mut form.alias,
        crate::i18n::tr("例如 工作账号"),
        false,
    );
    ui.add_space(6.0);
    if form.provider == "opendesign" {
        section_title(ui, i18n::text("通过浏览器连接", "Connect in your browser"), 13.0);
        muted_text(ui, i18n::text(
            "登录 OpenDesign，选中要看的工作区并批准授权。额度验证通过后会自动连接。",
            "Sign in to OpenDesign, choose the workspace you want to track, and approve. The account connects automatically once quota is verified.",
        ), 13.0);
        if editing && ui.button(i18n::text("保存账号设置", "Save account settings")).clicked() {
            actions.push(Action::SaveAccountForm);
        }
        form_buttons(
            ui, p, form, actions,
            if editing {
                i18n::text("在浏览器重新授权", "Reconnect in browser")
            } else {
                i18n::text("在浏览器授权并连接", "Authorize & connect")
            },
            Some(Action::StartOpenDesignLogin),
        );
        if form.open {
            egui::CollapsingHeader::new(i18n::text("其他连接方式", "Other connection methods"))
                .id_salt("opendesign-alternative-connection")
                .show(ui, |ui| {
                    muted_text(ui, i18n::text(
                        "已经有额度授权密钥时，可以直接使用。开通模型调用时创建的 API 密钥用途不同。",
                        "Use a quota grant here if you already have one. The API key created for model calls serves a different purpose.",
                    ), 12.0);
                    draw_credential_form(ui, form, existing, p, actions);
                });
        }
        return;
    }
    draw_credential_form(ui, form, existing, p, actions);
}

fn draw_credential_form(
    ui: &mut Ui,
    form: &mut AccountForm,
    existing: &[AccountConfig],
    p: Palette,
    actions: &mut Vec<Action>,
) {
    let editing = form.editing_id.is_some();
    section_title(ui, crate::i18n::tr("怎么连接"), 13.0);
    let already_connected = |credential: CredentialRef| {
        existing.iter().any(|config| {
            config.account.provider == form.provider
                && config.credential == credential
                && config.harness.is_none()
                && Some(config.account.id.as_str()) != form.editing_id.as_deref()
        })
    };
    let local = match form.provider.as_str() {
        "codex" => Some(CredentialKind::LocalCodex),
        "opencode-go" if !already_connected(CredentialRef::LocalOpenCodeGo) => {
            Some(CredentialKind::LocalOpenCodeGo)
        }
        "opendesign"
            if !already_connected(CredentialRef::LocalOpenDesign)
                && (form.cred_kind == CredentialKind::LocalOpenDesign
                    || opendesign::local_authorization_available()) =>
        {
            Some(CredentialKind::LocalOpenDesign)
        }
        _ => None,
    };
    let suggested_env = default_key_env(&form.provider);
    let uses_suggested_env = |form: &AccountForm| {
        form.cred_kind == CredentialKind::Environment
            && suggested_env.is_some_and(|name| name == form.cred_env_var.trim())
    };
    let advanced_connection = |form: &AccountForm| {
        form.harness_kind != HarnessKind::None
            || (form.cred_kind == CredentialKind::Environment && !uses_suggested_env(form))
            || matches!(
                form.cred_kind,
                CredentialKind::ProfilePath | CredentialKind::None
            )
    };
    let was_advanced = advanced_connection(form);
    ui.horizontal_wrapped(|ui| {
        if let Some(kind) = local {
            let label = match kind {
                CredentialKind::LocalOpenDesign => {
                    i18n::text("复用本机额度授权", "Use existing usage grant")
                }
                CredentialKind::LocalOpenCodeGo => {
                    i18n::text("复用本机 OpenCode Go", "Use existing OpenCode Go")
                }
                _ => i18n::tr("使用本机登录"),
            };
            if ui
                .selectable_label(!was_advanced && form.cred_kind == kind, label)
                .clicked()
            {
                form.cred_kind = kind;
                form.harness_kind = HarnessKind::None;
                form.cred_secret_input.clear();
            }
        }
        if let Some(name) = suggested_env {
            if ui
                .selectable_label(
                    !was_advanced && uses_suggested_env(form),
                    i18n::text(
                        "使用已设置的环境变量",
                        "Use configured environment variable",
                    ),
                )
                .clicked()
            {
                form.cred_kind = CredentialKind::Environment;
                form.cred_env_var = name.into();
                form.harness_kind = HarnessKind::None;
                form.cred_secret_input.clear();
            }
        }
        if form.provider == "codex"
            && ui
                .selectable_label(
                    form.cred_kind == CredentialKind::ProfilePath,
                    crate::i18n::tr("选择其他登录目录"),
                )
                .clicked()
        {
            form.cred_kind = CredentialKind::ProfilePath;
            form.harness_kind = HarnessKind::None;
            form.cred_secret_input.clear();
        }
        if form.provider != "codex" || form.cred_kind == CredentialKind::WindowsCredential {
            let label = if form.provider == "opendesign" {
                crate::i18n::tr("粘贴额度授权密钥")
            } else {
                crate::i18n::tr("粘贴 API 密钥")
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
            muted_text(ui, crate::i18n::tr("当前使用高级连接方式"), 12.0);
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
                    crate::i18n::tr("密钥已保存 · 留空保留")
                } else if form.provider == "opendesign" {
                    "vela_ctrl_…"
                } else {
                    crate::i18n::tr("粘贴平台提供的 API 密钥")
                };
                form_field(
                    ui,
                    crate::i18n::tr("密钥"),
                    &mut form.cred_secret_input,
                    placeholder,
                    true,
                );
                key_guide(ui, &form.provider, actions);
                muted_text(
                    ui,
                    crate::i18n::tr("密钥由 Windows 凭据管理器保管，保存后只显示已保存状态。"),
                    12.0,
                );
            }
            CredentialKind::LocalOpenCodeGo => {
                muted_text(
                    ui,
                    i18n::text(
                        "在 OpenCode 里用 /connect 连接 Go 或 Go Plus 后，可复用该工作区登录。其他工作区请分别添加密钥。",
                        "After connecting Go or Go Plus with /connect in OpenCode, reuse that workspace sign-in. Add a separate key for each other workspace.",
                    ),
                    12.0,
                );
                help_link(
                    ui,
                    i18n::text("OpenCode Go / Go Plus 接入说明", "OpenCode Go and Go Plus setup"),
                    "https://opencode.ai/docs/console/go/",
                    actions,
                );
            }
            CredentialKind::LocalOpenDesign => {
                muted_text(
                    ui,
                    i18n::text(
                        "测试会检查本机保存的工作区授权和用量读取权限。",
                        "The test checks the workspace grant saved on this computer and its usage permissions.",
                    ),
                    12.0,
                );
            }
            CredentialKind::Environment => {
                let note = i18n::format!(
                    "测试时读取环境变量 {} 中的密钥。",
                    "The test reads the key from the {} environment variable.",
                    form.cred_env_var,
                );
                muted_text(ui, &note, 12.0);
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
                crate::i18n::tr("Codex 登录目录"),
                &mut form.cred_profile_path,
                r"C:\…\codex-work",
                false,
            );
            browse_button(
                ui,
                crate::i18n::tr("选择已有的 auth.json"),
                AccountFile::CodexLogin,
                actions,
            );
            muted_text(
                ui,
                i18n::text(
                    "选择其他账号的登录目录。它与下面的 Codex CLI 程序位置分开。",
                    "Select the sign-in folder for the other account. The Codex CLI executable path is a separate setting below.",
                ),
                12.0,
            );
        } else {
            muted_text(
                ui,
                crate::i18n::tr("已登录过 Codex CLI 可直接连接。首次使用先登录 ChatGPT 账号。"),
                12.0,
            );
        }
        let found = codex::locate_binary(form.tool_path()).is_some();
        ui.horizontal_wrapped(|ui| {
            if ui
                .add_enabled(found, egui::Button::new(crate::i18n::tr("打开 Codex 登录")))
                .clicked()
            {
                actions.push(Action::OpenCodexLogin);
            }
            help_link(
                ui,
                crate::i18n::tr("Codex 安装与登录"),
                "https://developers.openai.com/codex/auth",
                actions,
            );
        });
        cli_path_field(ui, form, !found, actions);
    }

    ui.add_space(5.0);
    egui::CollapsingHeader::new(crate::i18n::tr("高级设置"))
        .id_salt(("account-advanced", &form.provider))
        .default_open(advanced_connection(form) && form.cred_kind != CredentialKind::ProfilePath)
        .show(ui, |ui| advanced_settings(ui, form, local, actions));

    form_buttons(
        ui,
        p,
        form,
        actions,
        if editing {
            crate::i18n::tr("保存设置")
        } else {
            i18n::text("测试并连接", "Test & Connect")
        },
        Some(Action::SaveAccountForm),
    );
}

fn help_link(ui: &mut Ui, label: &str, url: &'static str, actions: &mut Vec<Action>) {
    if browser_link(ui, label) {
        actions.push(Action::OpenHelp(url));
    }
}

fn browser_link(ui: &mut Ui, label: &str) -> bool {
    let color = if ui.visuals().dark_mode {
        egui::Color32::from_rgb(124, 186, 255)
    } else {
        egui::Color32::from_rgb(0, 81, 180)
    };
    ui.scope(|ui| {
        ui.style_mut().visuals.hyperlink_color = color;
        ui.link(RichText::new(label).color(color).underline()).clicked()
    }).inner
}

fn antigravity_install(ui: &mut Ui, actions: &mut Vec<Action>) {
    help_link(
        ui,
        crate::i18n::tr("安装 Antigravity CLI"),
        "https://antigravity.google/docs/getting-started?tab=cli",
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
        let text = if pending { i18n::text("正在验证…", "Verifying…") } else { label };
        let button = egui::Button::new(RichText::new(text).font(semibold(13.0)).color(p.on_accent))
            .fill(p.accent)
            .min_size(vec2(110.0, 32.0));
        if ui.add_enabled(!pending, button).clicked() {
            actions.push(submit);
        }
        if ui
            .add(egui::Button::new(crate::i18n::tr("取消")).min_size(vec2(66.0, 32.0)))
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
            muted_text(ui, i18n::text(
                "额度授权以 vela_ctrl_ 开头，并需要用量查看权限。Cloud API 密钥用于模型调用。",
                "A usage grant starts with vela_ctrl_ and needs usage-read access. Cloud API keys are for model calls.",
            ), 12.0);
            help_link(
                ui,
                i18n::tr("查看额度与权限说明"),
                "https://open-design.ai/help/billing/",
                actions,
            );
        }
        "opencode-go" => {
            muted_text(
                ui,
                i18n::text(
                    "登录 Console，进入 Account → Personal API keys。创建时选择订阅了 Go 或 Go Plus 的工作区，复制后贴到这里。",
                    "Sign in to the Console and go to Account → Personal API keys. Choose the workspace subscribed to Go or Go Plus, then copy and paste the key here.",
                ),
                12.0,
            );
            ui.horizontal_wrapped(|ui| {
                help_link(
                    ui,
                    i18n::tr("打开 OpenCode Console"),
                    "https://opencode.ai/console",
                    actions,
                );
                help_link(
                    ui,
                    i18n::text("获取个人密钥的步骤", "Personal key instructions"),
                    "https://opencode.ai/docs/console/api/#personal-api-keys",
                    actions,
                );
            });
        }
        "command-code" => {
            muted_text(
                ui,
                i18n::text(
                    "登录 Command Code Studio，打开 API keys，生成并复制密钥。",
                    "Sign in to Command Code Studio, open API keys, then generate and copy a key.",
                ),
                12.0,
            );
            ui.horizontal_wrapped(|ui| {
                help_link(
                    ui,
                    i18n::text("打开 Command Code Studio", "Open Command Code Studio"),
                    "https://commandcode.ai/studio/",
                    actions,
                );
                help_link(
                    ui,
                    i18n::text("获取密钥的步骤", "Key instructions"),
                    "https://commandcode.ai/docs/studio#api-keys",
                    actions,
                );
            });
        }
        "deepseek" => {
            muted_text(
                ui,
                crate::i18n::tr("在 DeepSeek 开放平台创建 API 密钥，复制后粘贴到这里。"),
                12.0,
            );
            help_link(
                ui,
                crate::i18n::tr("前往 DeepSeek 创建 API 密钥"),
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

fn cli_path_field(ui: &mut Ui, form: &mut AccountForm, not_found: bool, actions: &mut Vec<Action>) {
    if not_found {
        muted_text(
            ui,
            i18n::text(
                "若已安装，可手动选择 CLI 程序文件。",
                "If the CLI is installed, select its program file manually.",
            ),
            12.0,
        );
    }
    egui::CollapsingHeader::new(i18n::text(
        "手动指定 CLI 程序",
        "Choose a CLI program manually",
    ))
    .default_open(not_found || !form.cli_path.is_empty())
    .show(ui, |ui| {
        form_field(
            ui,
            crate::i18n::tr("CLI 路径"),
            &mut form.cli_path,
            crate::i18n::tr("留空会自动查找"),
            false,
        );
        browse_button(
            ui,
            crate::i18n::tr("浏览 .exe"),
            AccountFile::ProviderCli,
            actions,
        );
    });
}

fn draw_external_form(
    ui: &mut Ui,
    form: &mut AccountForm,
    existing: &[AccountConfig],
    p: Palette,
    actions: &mut Vec<Action>,
) {
    if form.editing_id.is_none() && form.provider == "harness" {
        ui.horizontal_wrapped(|ui| {
            ui.selectable_value(
                &mut form.manual_source,
                false,
                i18n::text("从 Agent 导入", "Import from Agent"),
            );
            ui.selectable_value(
                &mut form.manual_source,
                true,
                i18n::text("手动配置", "Configure manually"),
            );
        });
        if !form.manual_source {
            draw_agent_source(ui, form, existing, p, actions);
            return;
        }
    }
    muted_text(
        ui,
        crate::i18n::tr("连接任意能输出用量 JSON 的工具。选择一种模板开始。"),
        13.0,
    );
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(
            &mut form.harness_kind,
            HarnessKind::File,
            crate::i18n::tr("JSON 文件"),
        );
        ui.selectable_value(
            &mut form.harness_kind,
            HarnessKind::Http,
            crate::i18n::tr("HTTP 接口"),
        );
        ui.selectable_value(
            &mut form.harness_kind,
            HarnessKind::Cli,
            crate::i18n::tr("CLI 命令"),
        );
    });
    harness_fields(ui, form, actions);
    form_field(
        ui,
        crate::i18n::tr("账号昵称"),
        &mut form.alias,
        crate::i18n::tr("例如 我的用量"),
        false,
    );
    if form.editing_id.is_none() {
        form_field(
            ui,
            crate::i18n::tr("账号 ID"),
            &mut form.id,
            crate::i18n::tr("对应 JSON 的 account.id"),
            false,
        );
        form_field(
            ui,
            crate::i18n::tr("来源 ID（选填）"),
            &mut form.custom_provider,
            crate::i18n::tr("对应 account.provider，默认 harness"),
            false,
        );
    }
    egui::CollapsingHeader::new(crate::i18n::tr("刷新与数据有效期"))
        .show(ui, |ui| polling_fields(ui, form));
    let label = if form.editing_id.is_some() {
        i18n::tr("保存来源")
    } else {
        i18n::text("测试并连接", "Test & Connect")
    };
    form_buttons(ui, p, form, actions, label, Some(Action::SaveAccountForm));
}

fn draw_agent_source(
    ui: &mut Ui,
    form: &mut AccountForm,
    existing: &[AccountConfig],
    p: Palette,
    actions: &mut Vec<Action>,
) {
    muted_text(ui, i18n::text(
        "请 Agent 生成配置，贴回这里核对，再连接额度。",
        "Ask your agent to generate a configuration, paste it here, then verify the connection.",
    ), 13.0);
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(i18n::text("复制给 Agent", "Copy for Agent"))
            .clicked()
        {
            ui.ctx().copy_text(agent_source::instructions());
        }
        if ui.button(i18n::text("使用示例", "Use example")).clicked() {
            form.agent_source = agent_source::EXAMPLE.into();
        }
    });
    section_title(
        ui,
        i18n::text("粘贴 Agent 返回的配置", "Paste the Agent's configuration"),
        13.0,
    );
    egui::ScrollArea::vertical()
        .id_salt("agent-source-scroll")
        .max_height(150.0)
        .auto_shrink([false, true])
        .show(ui, |ui| {
            ui.add(
                egui::TextEdit::multiline(&mut form.agent_source)
                    .id_salt("agent-source-json")
                    .desired_rows(5)
                    .desired_width(ui.available_width())
                    .char_limit(agent_source::MAX_BYTES)
                    .hint_text(i18n::text("按 Ctrl + V 粘贴 JSON", "Press Ctrl + V to paste JSON"))
                    .code_editor(),
            );
        });
    ui.horizontal_wrapped(|ui| {
        if ui
            .button(i18n::text("从剪贴板粘贴", "Paste from clipboard"))
            .clicked()
        {
            actions.push(Action::PasteAgentSource);
        }
        browse_button(
            ui,
            i18n::text("打开配置文件…", "Open configuration file…"),
            AccountFile::AgentSource,
            actions,
        );
    });

    let mut can_submit = false;
    let mut submit_label = i18n::text("测试并连接", "Test & Connect");
    if !form.agent_source.trim().is_empty() {
        match agent_source::parse(&form.agent_source, existing) {
            Ok(config) => {
                can_submit = !existing
                    .iter()
                    .any(|old| old.account.id == config.account.id);
                if !can_submit {
                    ui.label(
                        RichText::new(i18n::text(
                            "相同来源 ID 已接入。可在账号列表编辑它。",
                            "This source ID is already connected. Edit it from the account list.",
                        ))
                        .color(p.warning),
                    );
                }
                if matches!(config.harness, Some(HarnessConfig::Cli { .. })) {
                    submit_label = i18n::text("运行命令并测试", "Run command & test");
                }
                draw_source_preview(ui, &config, p);
            }
            Err(message) => {
                ui.label(RichText::new(message).color(p.warning));
            }
        }
    }
    muted_text(
        ui,
        i18n::text(
            "测试通过后保存来源。",
            "The source is saved after the test succeeds.",
        ),
        12.0,
    );
    form_buttons(
        ui,
        p,
        form,
        actions,
        submit_label,
        can_submit.then_some(Action::SaveAccountForm),
    );
}

fn source_kind(harness: &HarnessConfig) -> &'static str {
    match harness {
        HarnessConfig::File { .. } => i18n::text("本地文件", "Local file"),
        HarnessConfig::Http { .. } => i18n::text("HTTP 接口", "HTTP endpoint"),
        HarnessConfig::Cli { .. } => i18n::text("本地命令", "Local command"),
    }
}

fn draw_source_preview(ui: &mut Ui, config: &AccountConfig, p: Palette) {
    let Some(harness) = &config.harness else {
        return;
    };
    let kind = source_kind(harness);
    let location = match harness {
        HarnessConfig::File { path } => path.display().to_string(),
        HarnessConfig::Http { url, .. } => url.clone(),
        HarnessConfig::Cli { executable, .. } => executable.display().to_string(),
    };
    Frame::new().fill(p.raised).stroke(Stroke::new(px(ui), p.line))
        .corner_radius(5).inner_margin(Margin::same(10)).show(ui, |ui| {
            ui.set_width(ui.available_width());
            section_title(ui, i18n::text("连接预览", "Connection preview"), 13.0);
            let name = i18n::format!("来源 {} · {kind}", "Source {} · {kind}", config.account.name);
            muted_text(ui, &name, 12.0);
            ui.label(RichText::new(location).size(12.0));
            if let HarnessConfig::Cli { args, .. } = harness {
                let args = serde_json::to_string(args).unwrap_or_else(|_| "[]".into());
                let argument_list = i18n::format!("参数 {args}", "Arguments {args}");
                muted_text(ui, &argument_list, 12.0);
                muted_text(ui, i18n::text(
                    "测试会运行上面的程序。请核对程序路径和参数。",
                    "The test runs the program shown here. Check its path and arguments before continuing.",
                ), 12.0);
            }
        });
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
    submit: Option<Action>,
) {
    ui.add_space(9.0);
    ui.horizontal(|ui| {
        let button =
            egui::Button::new(RichText::new(label).font(semibold(13.0)).color(p.on_accent))
                .fill(p.accent)
                .min_size(vec2(110.0, 32.0));
        if ui.add_enabled(submit.is_some(), button).clicked() {
            actions.extend(submit);
        }
        if ui
            .add(egui::Button::new(crate::i18n::tr("取消")).min_size(vec2(66.0, 32.0)))
            .clicked()
        {
            dismiss_form(form);
        }
    });
}

fn dismiss_form(form: &mut AccountForm) {
    form.cred_secret_input.clear();
    form.agent_source.clear();
    form.probe_id = None;
    form.browser_login = None;
    form.open = false;
}

fn advanced_settings(
    ui: &mut Ui,
    form: &mut AccountForm,
    local: Option<CredentialKind>,
    actions: &mut Vec<Action>,
) {
    let editing = form.editing_id.is_some();
    ui.horizontal_wrapped(|ui| {
        muted_text(ui, crate::i18n::tr("连接方式"), 12.0);
        if let Some(kind) = local {
            ui.selectable_value(&mut form.cred_kind, kind, crate::i18n::tr("本机登录"));
        }
        if form.provider != "codex" {
            ui.selectable_value(
                &mut form.cred_kind,
                CredentialKind::WindowsCredential,
                crate::i18n::tr("密钥"),
            );
        }
        ui.selectable_value(
            &mut form.cred_kind,
            CredentialKind::Environment,
            crate::i18n::tr("环境变量"),
        );
        if form.provider == "codex" {
            ui.selectable_value(
                &mut form.cred_kind,
                CredentialKind::ProfilePath,
                crate::i18n::tr("独立目录"),
            );
        }
        ui.selectable_value(
            &mut form.cred_kind,
            CredentialKind::None,
            crate::i18n::tr("无"),
        );
    });
    if form.harness_kind == HarnessKind::None {
        match form.cred_kind {
            CredentialKind::Environment => {
                let hint = match form.provider.as_str() {
                    "opendesign" => "OPENDESIGN_CONTROL_KEY",
                    "opencode-go" => "OpenCodeGoKeyG",
                    "command-code" => "COMMAND_CODE_API_KEY",
                    _ => "DEEPSEEK_API_KEY",
                };
                form_field(
                    ui,
                    crate::i18n::tr("环境变量名"),
                    &mut form.cred_env_var,
                    hint,
                    false,
                );
            }
            CredentialKind::ProfilePath => form_field(
                ui,
                crate::i18n::tr("独立 CODEX_HOME 目录"),
                &mut form.cred_profile_path,
                crate::i18n::tr(r"例如 C:\CodexProfiles\work"),
                false,
            ),
            _ => {}
        }
        if form.supports_base_url() {
            form_field(
                ui,
                crate::i18n::tr("自定义服务地址"),
                &mut form.base_url,
                crate::i18n::tr("留空使用官方地址"),
                false,
            );
        }
    }

    ui.add_space(4.0);
    section_title(ui, crate::i18n::tr("外部用量来源（Harness）"), 13.0);
    muted_text(
        ui,
        crate::i18n::tr("如果你有自己的用量工具，可以让它把额度交给这里显示。"),
        12.0,
    );
    ui.horizontal_wrapped(|ui| {
        ui.selectable_value(
            &mut form.harness_kind,
            HarnessKind::None,
            crate::i18n::tr("关闭"),
        );
        ui.selectable_value(
            &mut form.harness_kind,
            HarnessKind::File,
            crate::i18n::tr("本地文件"),
        );
        ui.selectable_value(
            &mut form.harness_kind,
            HarnessKind::Cli,
            crate::i18n::tr("本地命令"),
        );
        ui.selectable_value(
            &mut form.harness_kind,
            HarnessKind::Http,
            crate::i18n::tr("Web 地址"),
        );
    });
    harness_fields(ui, form, actions);
    polling_fields(ui, form);
    ui.add_space(4.0);
    ui.add_enabled_ui(!editing, |ui| {
        form_field(
            ui,
            crate::i18n::tr("账号 ID（选填）"),
            &mut form.id,
            crate::i18n::tr("留空自动生成"),
            false,
        );
    });
    form_field(
        ui,
        crate::i18n::tr("详情显示名（选填）"),
        &mut form.name,
        crate::i18n::tr("留空使用昵称"),
        false,
    );
}

fn harness_fields(ui: &mut Ui, form: &mut AccountForm, actions: &mut Vec<Action>) {
    match form.harness_kind {
        HarnessKind::Cli => {
            form_field(
                ui,
                crate::i18n::tr("返回用量 JSON 的程序"),
                &mut form.harness_executable,
                r"C:\tools\quota.exe",
                false,
            );
            browse_button(
                ui,
                crate::i18n::tr("浏览 .exe"),
                AccountFile::HarnessCli,
                actions,
            );
            form_field(
                ui,
                crate::i18n::tr("命令参数（选填，JSON 数组）"),
                &mut form.harness_args,
                r#"["--usage", "work account"]"#,
                false,
            );
        }
        HarnessKind::Http => {
            form_field(
                ui,
                crate::i18n::tr("返回用量 JSON 的网址"),
                &mut form.harness_url,
                "https://…",
                false,
            );
            form_field(
                ui,
                crate::i18n::tr("授权请求头环境变量（选填）"),
                &mut form.harness_auth_env,
                "",
                false,
            );
        }
        HarnessKind::File => {
            form_field(
                ui,
                crate::i18n::tr("用量 JSON 文件"),
                &mut form.harness_file,
                r"C:\tools\quota.json",
                false,
            );
            browse_button(
                ui,
                crate::i18n::tr("选择 JSON 文件"),
                AccountFile::HarnessJson,
                actions,
            );
        }
        HarnessKind::None => {}
    }
}

fn polling_fields(ui: &mut Ui, form: &mut AccountForm) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        muted_text(ui, crate::i18n::tr("数据有效期（秒）"), 12.0);
        ui.add(egui::TextEdit::singleline(&mut form.ttl_seconds).desired_width(55.0));
        ui.checkbox(&mut form.enabled, crate::i18n::tr("自动刷新"));
    });
    muted_text(
        ui,
        i18n::text(
            "采样周期在「外观与设置 → 设置」统一调整",
            "Edit the sampling interval in Appearance & settings → Settings",
        ),
        12.0,
    );
}
