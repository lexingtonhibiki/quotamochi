use chrono::{DateTime, Utc};
use egui::{pos2, vec2, Align2, Rect, Sense, Stroke, StrokeKind, Ui};
use quota_core::{
    display::{resolve_display_items, DisplayMetric, DisplayScope, ResolvedDisplayItem, WindowKey},
    format::{percentage, provider_meta},
    Density, QuotaSnapshot, Status,
};
use quota_win::ipc::View;

use crate::{
    appearance::DashboardComponent,
    model::{AccountFilter, Model},
};

use super::{
    chrome::{at, hit, icon_button, label_button, pill, px, rule, text, Icon},
    display_drag, display_picker,
    ledger::{
        self, item_severity, observed_label, reset_caption, short_time, status_label, Focus,
        RowStyle, Severity,
    },
    tokens::{font, number, semibold, Palette},
    widgets::problem_hint,
    Action,
};

const SCROLL_TO_ACCOUNT: &str = "scroll-to-ledger-account";

#[derive(Clone, Copy)]
struct Columns {
    names: f32,
    gap: f32,
    meter: f32,
    status: f32,
}

impl Columns {
    fn new(width: f32, windows: usize) -> Self {
        let windows = windows as f32;
        if width >= 1024.0 {
            let unit = (width - 220.0) / 12.0;
            let outer = unit * 3.0 + 40.0;
            Self {
                names: outer,
                gap: 20.0,
                meter: (width - 2.0 * outer - (windows + 1.0) * 20.0) / windows,
                status: outer,
            }
        } else {
            let gap = 12.0;
            let status = if width >= 852.0 { 144.0 } else { 0.0 };
            let names = if status > 0.0 { 160.0 } else { 140.0 };
            let gaps = windows + if status > 0.0 { 1.0 } else { 0.0 };
            Self {
                names,
                gap,
                meter: (width - names - status - gaps * gap) / windows,
                status,
            }
        }
    }

    fn cell(self, row: Rect, index: usize) -> Rect {
        at(
            row,
            self.names + self.gap + index as f32 * (self.meter + self.gap),
            0.0,
            self.meter,
            row.height(),
        )
    }

    fn status(self, row: Rect) -> Rect {
        at(
            row,
            row.width() - self.status,
            0.0,
            self.status,
            row.height(),
        )
    }
}

#[derive(Clone, Copy)]
struct Counts {
    all: usize,
    low: usize,
    attention: usize,
    healthy: usize,
}

impl Counts {
    fn new(items: &[ResolvedDisplayItem<'_>], threshold: u8) -> Self {
        let count = |filter| {
            items
                .iter()
                .filter(|item| {
                    item.selection.enabled && ledger::item_matches(item, filter, threshold)
                })
                .count()
        };
        Self {
            all: count(AccountFilter::All),
            low: count(AccountFilter::Low),
            attention: count(AccountFilter::Attention),
            healthy: count(AccountFilter::Healthy),
        }
    }
}

pub fn draw(ui: &mut Ui, model: &mut Model, actions: &mut Vec<Action>) {
    ui.spacing_mut().item_spacing.y = 0.0;
    ui.add_space(16.0);
    let p = Palette::new(&model.theme);
    let now = Utc::now();
    let accounts = model.visible_accounts();
    let config = model.active_display_config().clone();
    let catalog = model.display_catalog(&accounts);
    let items = resolve_display_items(&accounts, &catalog, &config);
    let counts = Counts::new(&items, model.theme.low_threshold);
    let first_run = !model.is_demo() && accounts.is_empty();
    let narrow = ui.available_width() < 852.0;

    if first_run {
        let band = full_row(ui, 96.0);
        ui.painter().rect_filled(band, 6.0, p.surface);
        onboarding(ui, band, p, actions);
        ui.add_space(16.0);
    }
    for component in model.appearance.dashboard.clone() {
        match component {
            DashboardComponent::Focus if !first_run => {
                let meters = items
                    .iter()
                    .filter(|item| item.selection.enabled)
                    .flat_map(|item| item.meters().map(move |meter| (item.snapshot, meter)));
                let focus = ledger::focus_for(meters, &model.theme, now);
                let band = full_row(ui, if narrow { 164.0 } else { 128.0 });
                ui.painter().rect_filled(band, 6.0, p.surface);
                ui.painter().rect_stroke(
                    band,
                    6.0,
                    Stroke::new(px(ui), p.line),
                    StrokeKind::Inside,
                );
                focus_band(ui, band, model, counts, focus.as_ref(), now, narrow);
                ui.add_space(18.0);
            }
            DashboardComponent::Focus => {}
            DashboardComponent::Accounts => accounts_section(
                ui,
                model,
                &accounts,
                &items,
                config.revision,
                counts,
                now,
                p,
                actions,
            ),
        }
    }
}

fn accounts_section(
    ui: &mut Ui,
    model: &mut Model,
    accounts: &[QuotaSnapshot],
    items: &[ResolvedDisplayItem<'_>],
    revision: u64,
    counts: Counts,
    now: DateTime<Utc>,
    p: Palette,
    actions: &mut Vec<Action>,
) {
    let toolbar = full_row(ui, 28.0);
    let choosing = draw_toolbar(ui, toolbar, model, counts, p, actions);
    if choosing {
        ui.add_space(6.0);
        display_picker::draw(
            ui,
            items,
            DisplayScope::Global,
            revision,
            &model.appearance,
            p,
            actions,
        );
    }
    if let Some(notice) = &model.display_notice {
        ui.label(egui::RichText::new(notice).color(p.warning));
    }
    if let Some(notice) = &model.layout_notice {
        ui.label(egui::RichText::new(&notice.text).color(p.warning));
    }
    ui.add_space(10.0);

    let windows = model.appearance.window_count();
    let columns = Columns::new(ui.available_width(), windows);
    let row_height = match model.theme.density {
        Density::Comfortable => 43.0,
        Density::Compact => 36.0,
    };
    let threshold = model.theme.low_threshold;
    let style = RowStyle {
        p,
        theme: &model.theme,
        appearance: &model.appearance,
        now,
        show_used: model.show_used,
        compact: false,
        show_reset: true,
        recent: model.recent_snapshots(),
        show_recent: model.appearance.recent_usage,
        heat: model.visible_heat(),
    };
    let head = full_row(ui, 24.0);
    text(
        ui,
        at(head, 22.0, 0.0, columns.names - 26.0, head.height()),
        Align2::CENTER_CENTER,
        "账号 / 额度组",
        font(12.0),
        p.secondary,
    );
    for (index, key) in WindowKey::ALL.into_iter().take(windows).enumerate() {
        text(
            ui,
            columns.cell(head, index),
            Align2::CENTER_CENTER,
            key.label(),
            font(12.0),
            p.secondary,
        );
    }
    if columns.status > 0.0 {
        text(
            ui,
            columns.status(head),
            Align2::LEFT_CENTER,
            "采集",
            font(12.0),
            p.secondary,
        );
    }
    rule(ui, head, p.line);

    let mut rows: Vec<_> = items
        .iter()
        .filter(|item| item.selection.enabled)
        .filter(|item| ledger::item_matches(item, model.account_filter, threshold))
        .collect();
    let empty = rows.is_empty();
    let rects: Vec<_> = (0..rows.len()).map(|_| full_row(ui, row_height)).collect();
    let dragging = display_drag::preview(ui, "dashboard-order", &mut rows, &rects, actions);
    for (item, rect) in rows.into_iter().zip(rects) {
        account_row(
            ui,
            rect,
            columns,
            item,
            &style,
            model.selected.as_deref(),
            dragging.as_ref() == Some(&item.item.id),
            actions,
        );
        display_drag::handle(ui, rect, "dashboard-order", &item.item.id, revision, p);
        let requested = ui
            .ctx()
            .data(|data| data.get_temp::<String>(egui::Id::new(SCROLL_TO_ACCOUNT)));
        if requested.as_deref() == Some(&item.snapshot.account.id) {
            ui.scroll_to_rect(rect, None);
            ui.ctx()
                .data_mut(|data| data.remove::<String>(egui::Id::new(SCROLL_TO_ACCOUNT)));
        }
    }
    if empty {
        ui.add_space(16.0);
        ui.label(
            egui::RichText::new("没有符合此筛选的额度项")
                .size(13.0)
                .color(p.secondary),
        );
    }

    if let Some(account) = accounts
        .iter()
        .find(|a| Some(a.account.id.as_str()) == model.selected.as_deref())
    {
        ui.add_space(20.0);
        details(ui, account, &style, actions);
    }
    ui.add_space(20.0);
}

pub fn scroll_to_account(ctx: &egui::Context, id: &str) {
    ctx.data_mut(|data| data.insert_temp(egui::Id::new(SCROLL_TO_ACCOUNT), id.to_owned()));
}

fn full_row(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover())
        .0
}

fn onboarding(ui: &Ui, rect: Rect, p: Palette, actions: &mut Vec<Action>) {
    text(
        ui,
        at(rect, 20.0, 14.0, rect.width() - 250.0, 30.0),
        Align2::LEFT_CENTER,
        "连接账号，开始查看用量",
        semibold(18.0),
        p.ink,
    );
    text(
        ui,
        at(rect, 20.0, 49.0, rect.width() - 250.0, 23.0),
        Align2::LEFT_CENTER,
        "添加账号后，总览会显示用量与重置时间。",
        font(12.0),
        p.secondary,
    );
    let x = rect.width() - 218.0;
    if label_button(
        ui,
        at(rect, x, 16.0, 196.0, 28.0),
        "onboarding-accounts",
        "连接账号",
        p,
        true,
    )
    .clicked()
    {
        actions.push(Action::Show(View::Accounts));
    }
    if label_button(
        ui,
        at(rect, x, 49.0, 196.0, 28.0),
        "onboarding-demo",
        "查看演示",
        p,
        false,
    )
    .clicked()
    {
        actions.push(Action::SetDemo(true));
    }
}

fn focus_band(
    ui: &Ui,
    rect: Rect,
    model: &mut Model,
    counts: Counts,
    focus: Option<&Focus<'_>>,
    now: DateTime<Utc>,
    narrow: bool,
) {
    let p = Palette::new(&model.theme);
    let main_w = if narrow {
        rect.width()
    } else {
        (rect.width() * 0.67).round()
    };
    let tone = focus
        .map(|entry| entry.severity.color(p))
        .unwrap_or(p.strong);
    ui.painter().rect_filled(
        at(rect, 1.0, 10.0, 3.0, if narrow { 104.0 } else { 108.0 }),
        1.0,
        tone,
    );
    let target = at(rect, 4.0, 4.0, main_w - 8.0, 116.0);
    if let Some(focus) = focus {
        let heading = if focus.reset_first {
            "最近重置"
        } else {
            "下一个瓶颈"
        };
        let click = hit(ui, target, "focus-ledger-item", "定位到账本账号");
        if click.clicked() {
            model.account_filter = AccountFilter::All;
            model.selected = Some(focus.account.account.id.clone());
            scroll_to_account(ui.ctx(), &focus.account.account.id);
            ui.ctx().request_repaint();
        }
        text(
            ui,
            at(rect, 20.0, 13.0, main_w - 40.0, 18.0),
            Align2::LEFT_CENTER,
            heading,
            font(12.0),
            p.secondary,
        );
        let numerical = if focus.reset_first {
            reset_caption(focus.meter, &model.theme, now)
        } else {
            ledger::value(focus.meter, &model.theme, false)
        };
        let number_font = if focus.reset_first {
            semibold(29.0)
        } else {
            number(40.0)
        };
        let actual = ui
            .painter()
            .layout_no_wrap(numerical.clone(), number_font.clone(), tone)
            .size()
            .x;
        let number_width = actual.ceil() + 8.0;
        let caption_x = (20.0 + number_width + 16.0).min(main_w * 0.65);
        text(
            ui,
            at(rect, 20.0, 31.0, number_width, 48.0),
            Align2::LEFT_CENTER,
            numerical,
            number_font,
            tone,
        );
        let provider = provider_meta(&focus.account.account.provider);
        text(
            ui,
            at(rect, caption_x, 32.0, main_w - caption_x - 12.0, 22.0),
            Align2::LEFT_CENTER,
            format!(
                "{} · {} · {}",
                provider.name, focus.account.account.alias, focus.meter.label
            ),
            semibold(14.0),
            p.ink,
        );
        let reset = reset_caption(focus.meter, &model.theme, now);
        let state = if focus.account.status != Status::Healthy {
            status_label(focus.account).to_owned()
        } else if focus.severity != Severity::Healthy {
            focus.severity.label().to_owned()
        } else {
            format!("采样 {}", observed_label(focus.account))
        };
        text(
            ui,
            at(rect, caption_x, 55.0, main_w - caption_x - 12.0, 20.0),
            Align2::LEFT_CENTER,
            if reset.is_empty() || focus.reset_first {
                state
            } else {
                format!("{state} · {reset}")
            },
            font(12.0),
            p.secondary,
        );
        let bar = at(rect, 20.0, 94.0, main_w - 40.0, 6.0);
        if let Some(ratio) = percentage(&focus.meter.limit) {
            let style = RowStyle {
                p,
                theme: &model.theme,
                appearance: &model.appearance,
                now,
                show_used: false,
                compact: false,
                show_reset: true,
                recent: model.recent_snapshots(),
                show_recent: model.appearance.recent_usage,
                heat: model.visible_heat(),
            };
            style.bar(ui, bar, focus.account, focus.meter, ratio, tone);
            let x = bar.left() + bar.width() * f32::from(model.theme.low_threshold) / 100.0;
            ui.painter().line_segment(
                [pos2(x, bar.top() - 3.0), pos2(x, bar.bottom() + 3.0)],
                Stroke::new(px(ui), p.strong),
            );
        }
    } else {
        let message = if counts.all == 0 {
            "暂无用量"
        } else {
            "没有可用的最新采样"
        };
        text(
            ui,
            at(rect, 20.0, 26.0, main_w - 40.0, 28.0),
            Align2::LEFT_CENTER,
            message,
            semibold(18.0),
            p.ink,
        );
        text(
            ui,
            at(rect, 20.0, 54.0, main_w - 40.0, 24.0),
            Align2::LEFT_CENTER,
            "连接账号后，用量和重置时间会显示在这里。",
            font(13.0),
            p.secondary,
        );
        ledger::dash(ui, at(rect, 20.0, 94.0, main_w - 40.0, 1.0), p.strong);
    }

    let stats = [
        ("健康", counts.healthy, AccountFilter::Healthy, p.ink),
        (
            "紧迫",
            counts.low,
            AccountFilter::Low,
            if counts.low > 0 { p.warning } else { p.ink },
        ),
        (
            "需处理",
            counts.attention,
            AccountFilter::Attention,
            if counts.attention > 0 {
                p.critical
            } else {
                p.ink
            },
        ),
    ];
    if !narrow {
        let x = rect.left() + main_w;
        ui.painter().line_segment(
            [pos2(x, rect.top() + 12.0), pos2(x, rect.bottom() - 12.0)],
            Stroke::new(px(ui), p.line),
        );
    }
    for (index, (label, count, filter, color)) in stats.into_iter().enumerate() {
        let cell = if narrow {
            let width = (rect.width() - 40.0) / 3.0;
            at(rect, 20.0 + index as f32 * width, 122.0, width - 8.0, 26.0)
        } else {
            at(
                rect,
                main_w + 12.0,
                10.0 + index as f32 * 36.0,
                rect.width() - main_w - 27.0,
                35.0,
            )
        };
        let click = hit(ui, cell, ("focus-stat", index), label);
        if click.hovered() || model.account_filter == filter {
            ui.painter().rect_filled(cell, 4.0, p.raised);
        }
        text(
            ui,
            cell.shrink2(vec2(8.0, 0.0)),
            Align2::LEFT_CENTER,
            label,
            font(13.0),
            p.secondary,
        );
        text(
            ui,
            cell.shrink2(vec2(8.0, 0.0)),
            Align2::RIGHT_CENTER,
            count,
            number(16.0),
            color,
        );
        if !narrow && index < 2 {
            rule(ui, cell, p.row);
        }
        if click.clicked() {
            model.account_filter = if model.account_filter == filter {
                AccountFilter::All
            } else {
                filter
            };
            ui.ctx().request_repaint();
        }
    }
}

fn draw_toolbar(
    ui: &Ui,
    rect: Rect,
    model: &mut Model,
    counts: Counts,
    p: Palette,
    actions: &mut Vec<Action>,
) -> bool {
    text(
        ui,
        at(rect, 0.0, 0.0, 80.0, 28.0),
        Align2::LEFT_CENTER,
        "额度账本",
        semibold(14.0),
        p.ink,
    );
    let filters = [
        ("全部", counts.all, AccountFilter::All),
        ("紧迫", counts.low, AccountFilter::Low),
        ("需处理", counts.attention, AccountFilter::Attention),
    ];
    for (index, (label, count, filter)) in filters.into_iter().enumerate() {
        let cell = at(rect, 88.0 + index as f32 * 71.0, 2.0, 65.0, 24.0);
        let caption = format!("{label} {count}");
        let hit = hit(ui, cell, ("ledger-filter", index), &caption);
        let selected = model.account_filter == filter;
        if selected {
            pill(ui, cell, &caption, p.canvas, p.ink);
        } else {
            ui.painter().rect_stroke(
                cell,
                12.0,
                Stroke::new(px(ui), if hit.hovered() { p.secondary } else { p.strong }),
                StrokeKind::Inside,
            );
            text(
                ui,
                cell,
                Align2::CENTER_CENTER,
                &caption,
                font(12.0),
                p.secondary,
            );
        }
        if hit.clicked() {
            model.account_filter = filter;
            ui.ctx().request_repaint();
        }
    }
    let right = rect.right();
    let left = rect.left();
    if label_button(
        ui,
        at(rect, right - left - 283.0, 0.0, 70.0, 28.0),
        "dashboard-month",
        if model.appearance.show_monthly {
            "1m −"
        } else {
            "1m +"
        },
        p,
        model.appearance.show_monthly,
    )
    .clicked()
    {
        actions.push(Action::ToggleMonthly);
    }
    let measure = at(rect, right - left - 205.0, 0.0, 96.0, 28.0);
    if segment(
        ui,
        measure,
        "quota-measure",
        ["剩余", "已用"],
        model.show_used,
        p,
    ) {
        model.show_used = !model.show_used;
        ui.ctx().request_repaint();
    }
    let choices = at(rect, right - left - 94.0, 0.0, 94.0, 28.0);
    let id = egui::Id::new("ledger-choose");
    let mut open = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(id))
        .unwrap_or(false);
    if label_button(ui, choices, id, "选择额度", p, open).clicked() {
        open = !open;
        ui.ctx().data_mut(|data| data.insert_temp(id, open));
        ui.ctx().request_repaint();
    }
    open
}

pub fn segment(ui: &Ui, rect: Rect, id: &str, labels: [&str; 2], second: bool, p: Palette) -> bool {
    ui.painter().rect_filled(rect, 4.0, p.sunken);
    ui.painter()
        .rect_stroke(rect, 4.0, Stroke::new(px(ui), p.line), StrokeKind::Inside);
    let split = (rect.width() - 4.0) / 2.0;
    let mut changed = false;
    for (index, label) in labels.into_iter().enumerate() {
        let cell = at(
            rect,
            2.0 + split * index as f32,
            2.0,
            split,
            rect.height() - 4.0,
        );
        let is_active = (index == 1) == second;
        let hit = hit(ui, cell, (id, index), label);
        if is_active || hit.hovered() {
            ui.painter()
                .rect_filled(cell, 3.0, if is_active { p.track } else { p.hover });
        }
        text(
            ui,
            cell,
            Align2::CENTER_CENTER,
            label,
            font(12.0),
            if is_active { p.ink } else { p.secondary },
        );
        changed |= hit.clicked() && !is_active;
    }
    changed
}

fn account_row(
    ui: &Ui,
    rect: Rect,
    columns: Columns,
    item: &ResolvedDisplayItem<'_>,
    style: &RowStyle<'_>,
    selected: Option<&str>,
    dragging: bool,
    actions: &mut Vec<Action>,
) {
    let p = style.p;
    let account = item.snapshot;
    let id = account.account.id.as_str();
    let is_selected = selected == Some(id);
    let row = hit(
        ui,
        at(rect, 20.0, 0.0, rect.width() - 20.0, rect.height()),
        ("ledger-account", &item.item.id),
        item.label(false),
    );
    let hovered = ui.rect_contains_pointer(rect);
    if dragging || is_selected || hovered {
        let fill = if dragging {
            p.accent_tint
        } else if is_selected {
            p.raised
        } else {
            p.hover
        };
        ui.painter().rect_filled(rect, 4.0, fill);
    }
    if is_selected || row.has_focus() {
        let stroke = if row.has_focus() {
            p.secondary
        } else {
            p.strong
        };
        ui.painter()
            .rect_stroke(rect, 4.0, Stroke::new(px(ui), stroke), StrokeKind::Inside);
    }
    let severity = item_severity(item, style.theme.low_threshold);
    if let Some(mark) = style.row_marker(account, severity) {
        ui.painter()
            .rect_filled(at(rect, 0.0, 4.0, 3.0, rect.height() - 8.0), 0.0, mark);
    }
    text(
        ui,
        at(rect, 22.0, 4.0, columns.names - 26.0, 20.0),
        Align2::CENTER_CENTER,
        item.label(false),
        semibold(13.0),
        p.ink,
    );
    let subtitle = if columns.status == 0.0 {
        observed_label(account)
    } else if account.account.name != account.account.alias {
        account.account.name.clone()
    } else {
        String::new()
    };
    text(
        ui,
        at(rect, 22.0, 22.0, columns.names - 26.0, 15.0),
        Align2::CENTER_CENTER,
        subtitle,
        font(12.0),
        if severity <= Severity::Low && account.status != Status::Healthy {
            severity.color(p)
        } else {
            p.secondary
        },
    );

    if matches!(item.item.metric, DisplayMetric::Group { .. }) {
        for (index, meter) in item
            .windows
            .into_iter()
            .take(style.appearance.window_count())
            .enumerate()
        {
            style.cell(ui, columns.cell(rect, index), account, meter);
        }
    } else {
        let width = rect.width() - columns.names - columns.gap - columns.status - columns.gap;
        let left = columns.names + columns.gap;
        ui.painter().rect_filled(
            at(rect, left - 6.0, 3.0, width + 6.0, rect.height() - 6.0),
            3.0,
            p.surface,
        );
        let kind = if matches!(item.item.metric, DisplayMetric::Balance { .. }) {
            "余额"
        } else {
            "其他指标"
        };
        text(
            ui,
            at(rect, left, 0.0, 60.0, rect.height()),
            Align2::LEFT_CENTER,
            kind,
            font(12.0),
            p.secondary,
        );
        style.cell(
            ui,
            at(
                rect,
                left + 62.0,
                0.0,
                (width - 68.0).max(0.0),
                rect.height(),
            ),
            account,
            item.scalar,
        );
    }
    if columns.status > 0.0 {
        let cell = columns.status(rect);
        let buttons = if hovered || is_selected { 57.0 } else { 0.0 };
        let dot = if account.status == Status::Healthy {
            p.live
        } else {
            severity.color(p)
        };
        ui.painter()
            .circle_filled(pos2(cell.left() + 3.0, cell.top() + 13.0), 2.5, dot);
        text(
            ui,
            at(cell, 12.0, 4.0, cell.width() - 12.0 - buttons, 19.0),
            Align2::LEFT_CENTER,
            observed_label(account),
            font(13.0),
            p.ink,
        );
        let sub = status_label(account);
        text(
            ui,
            at(cell, 12.0, 22.0, cell.width() - 12.0 - buttons, 16.0),
            Align2::LEFT_CENTER,
            sub,
            font(12.0),
            p.tertiary,
        );
    }
    let has_actions = (hovered || is_selected) && columns.status > 0.0;
    if has_actions {
        let x = rect.width() - 54.0;
        if icon_button(
            ui,
            at(rect, x, 7.0, 24.0, 24.0),
            ("account-refresh", &item.item.id),
            "刷新账号",
            Icon::Refresh,
            p,
            false,
        )
        .clicked()
        {
            actions.push(Action::RefreshAccount(id.into()));
        }
        if icon_button(
            ui,
            at(rect, x + 28.0, 7.0, 24.0, 24.0),
            ("account-details", &item.item.id),
            "查看账号详情",
            Icon::More,
            p,
            false,
        )
        .clicked()
        {
            actions.push(Action::Select(Some(id.into())));
            ui.ctx().data_mut(|data| {
                data.insert_temp(egui::Id::new("ledger-open-details"), id.to_owned())
            });
        }
    }
    if row.clicked()
        && !ui.input(|input| {
            has_actions
                && input
                    .pointer
                    .interact_pos()
                    .is_some_and(|point| point.x > rect.right() - 55.0)
        })
    {
        actions.push(Action::Select((!is_selected).then(|| id.into())));
    }
    if !is_selected {
        rule(ui, rect, p.row);
    }
}

fn details(ui: &mut Ui, account: &QuotaSnapshot, style: &RowStyle<'_>, actions: &mut Vec<Action>) {
    let p = style.p;
    let frame = egui::Frame::new()
        .fill(p.surface)
        .stroke(Stroke::new(px(ui), p.line))
        .corner_radius(6)
        .inner_margin(egui::Margin::same(16));
    let response = frame
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 5.0;
            ui.horizontal(|ui| {
                ui.label(
                    egui::RichText::new(&account.account.name)
                        .font(semibold(18.0))
                        .color(p.ink),
                );
                if ui.button("管理账号").clicked() {
                    actions.push(Action::ShowProviderAccounts(
                        account.account.provider.clone(),
                    ));
                }
                if ui.button("关闭详情").clicked() {
                    actions.push(Action::Select(None));
                }
            });
            ui.label(egui::RichText::new(observed_label(account)).color(p.secondary));
            if account.status != Status::Healthy {
                ui.label(
                    egui::RichText::new(problem_hint(account.problem.as_deref())).color(p.warning),
                );
            }
            for meter in &account.meters {
                ui.label(egui::RichText::new(style.tooltip(account, meter)).color(p.ink));
            }
            for usage in &account.model_usage {
                ui.label(
                    egui::RichText::new(format!(
                        "{}  {}",
                        usage.model,
                        quota_core::format::amount_text(&usage.amount, usage.unit)
                    ))
                    .color(p.secondary),
                );
            }
        })
        .response;
    let request = ui
        .ctx()
        .data(|data| data.get_temp::<String>(egui::Id::new("ledger-open-details")));
    if request.as_deref() == Some(&account.account.id) {
        response.scroll_to_me(Some(egui::Align::Max));
        ui.ctx()
            .data_mut(|data| data.remove::<String>(egui::Id::new("ledger-open-details")));
    }
}

pub fn footer(ui: &mut Ui, model: &Model, p: Palette) {
    let r = full_row(ui, 28.0);
    let edge = at(r, 0.0, 0.0, r.width(), 1.0);
    rule(ui, edge, p.line);
    let accounts = model.visible_accounts();
    let now = ledger::last_observed(&accounts).map(short_time);
    text(
        ui,
        r.shrink2(vec2(24.0, 0.0)),
        Align2::LEFT_CENTER,
        format!("{} 账号", accounts.len()),
        font(12.0),
        p.secondary,
    );
    text(
        ui,
        r.shrink2(vec2(24.0, 0.0)),
        Align2::RIGHT_CENTER,
        now.map_or_else(
            || "尚无用量采样".into(),
            |clock| format!("最近采样 {clock}"),
        ),
        font(12.0),
        p.secondary,
    );
}
