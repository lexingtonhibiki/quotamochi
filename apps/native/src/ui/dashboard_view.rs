use chrono::{DateTime, Utc};
use egui::{
    pos2, vec2, Align, Align2, CursorIcon, Id, Layout, Rect, RichText, Sense, Stroke, StrokeKind,
    Ui, UiBuilder,
};
use quota_core::{
    display::{resolve_display_items, DisplayMetric, DisplayScope, ResolvedDisplayItem, WindowKey},
    format::percentage,
    Density, Limit, Reset, Status, Unit,
};
use quota_win::ipc::View;

use crate::{
    appearance::DashboardComponent,
    model::{AccountFilter, Model},
};

use super::{
    chrome::{at, hit, icon_button, label_button, pill, px, rule, text, Icon},
    dashboard_insights, display_drag, display_picker,
    ledger::{
        self, item_severity, observed_label, short_time, status_label, RowStyle,
    },
    ring,
    tokens::{font, number, semibold, Palette},
    widgets::problem_hint,
    Action,
};

const SCROLL_TO_ITEM: &str = "scroll-to-ledger-item";
const HIDDEN_OPEN: &str = "dashboard-hidden-open";
const DETAIL_HEIGHT: &str = "dashboard-detail-height";
/// The strip of the row that never claims a swipe: the reorder handle.
const HANDLE: f32 = 22.0;
const STATS_W: f32 = 300.0;

#[derive(Clone, Copy)]
struct Columns {
    names: f32,
    gap: f32,
    meter: f32,
    windows: usize,
}

impl Columns {
    fn new(width: f32, windows: usize) -> Self {
        let gap = if width >= 900.0 { 22.0 } else { 14.0 };
        let names = (width * 0.24).clamp(128.0, 236.0);
        let meter = ((width - names - gap * windows as f32) / windows as f32).max(56.0);
        Self {
            names,
            gap,
            meter,
            windows,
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

    /// Everything to the right of the name column, for rows with a single metric.
    fn lane(self, row: Rect) -> Rect {
        at(
            row,
            self.names + self.gap,
            0.0,
            (row.width() - self.names - self.gap).max(0.0),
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
                    item.visible_in_widget() && ledger::item_matches(item, filter, threshold)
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
    let visible: Vec<_> = items
        .iter()
        .filter(|item| item.visible_in_widget())
        .collect();
    let has_month = visible.iter().any(|item| item.windows[2].is_some());
    let first_run = !model.is_demo() && accounts.is_empty();

    if model.is_demo() {
        let banner = full_row(ui, 32.0);
        ui.painter().rect_filled(banner, 6.0, p.surface);
        ui.painter().rect_stroke(banner, 6.0, Stroke::new(px(ui), p.line), StrokeKind::Inside);
        let tag = at(banner, 8.0, 5.0, 76.0, 22.0);
        pill(ui, tag, crate::i18n::tr("演示数据"), p.demo, p.demo_tint);
        text(
            ui,
            at(banner, 92.0, 0.0, (banner.width() - 196.0).max(40.0), 32.0),
            Align2::LEFT_CENTER,
            crate::i18n::tr("演示期间已暂停采集。"),
            font(12.0),
            p.secondary,
        );
        if label_button(
            ui,
            at(banner, banner.width() - 92.0, 4.0, 84.0, 24.0),
            "demo-exit",
            crate::i18n::tr("退出演示"),
            p,
            false,
        )
        .clicked()
        {
            actions.push(Action::SetDemo(false));
        }
        ui.add_space(10.0);
    }

    if first_run {
        let band = full_row(ui, 120.0);
        ui.painter().rect_filled(band, 6.0, p.surface);
        ui.painter().rect_stroke(band, 6.0, Stroke::new(px(ui), p.line), StrokeKind::Inside);
        onboarding(ui, band, p, actions);
        ui.add_space(16.0);
    }
    for component in model.appearance.dashboard.clone() {
        match component {
            DashboardComponent::Focus if !first_run => {
                let wide = ui.available_width() >= 720.0;
                let band = full_row(ui, if wide { 152.0 } else { 214.0 });
                ui.painter().rect_filled(band, 6.0, p.surface);
                ui.painter().rect_stroke(
                    band,
                    6.0,
                    Stroke::new(px(ui), p.line),
                    StrokeKind::Inside,
                );
                focus_band(ui, band, model, counts, &items, now, wide);
                ui.add_space(14.0);
            }
            DashboardComponent::Focus => {}
            DashboardComponent::Accounts => accounts_section(
                ui,
                model,
                &items,
                config.revision,
                has_month,
                counts,
                now,
                p,
                actions,
            ),
        }
    }
}

#[allow(clippy::too_many_arguments)]
fn accounts_section(
    ui: &mut Ui,
    model: &mut Model,
    items: &[ResolvedDisplayItem<'_>],
    revision: u64,
    has_month: bool,
    counts: Counts,
    now: DateTime<Utc>,
    p: Palette,
    actions: &mut Vec<Action>,
) {
    let toolbar_height = if ui.available_width() < 720.0 { 56.0 } else { 28.0 };
    let toolbar = full_row(ui, toolbar_height);
    let choosing = draw_toolbar(ui, toolbar, model, counts, has_month, p, actions);
    if choosing {
        ui.add_space(6.0);
        display_picker::draw(
            ui,
            items,
            DisplayScope::Widget,
            revision,
            &model.appearance,
            p,
            actions,
        );
    }
    if let Some(notice) = &model.display_notice {
        ui.label(egui::RichText::new(crate::i18n::tr(notice)).color(p.warning));
    }
    if let Some(notice) = &model.layout_notice {
        ui.label(egui::RichText::new(crate::i18n::tr(&notice.text)).color(p.warning));
    }
    ui.add_space(8.0);

    let windows = 2 + usize::from(model.appearance.show_monthly && has_month);
    let columns = Columns::new(ui.available_width(), windows);
    let row_height = match model.theme.density {
        Density::Comfortable => 44.0,
        Density::Compact => 37.0,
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
        preview: None,
        reduce_motion: model.reduce_motion(),
        balance_debits: model.visible_balance_debits(),
    };
    let head = full_row(ui, 22.0);
    text(
        ui,
        at(head, HANDLE + 4.0, 0.0, columns.names - HANDLE - 8.0, head.height()),
        Align2::LEFT_CENTER,
        crate::i18n::tr("账号 / 额度组"),
        font(11.5),
        p.tertiary,
    );
    for (index, key) in WindowKey::ALL
        .into_iter()
        .take(columns.windows)
        .enumerate()
    {
        text(
            ui,
            columns.cell(head, index),
            Align2::CENTER_CENTER,
            key.label(),
            font(11.5),
            p.tertiary,
        );
    }
    rule(ui, head, p.line);

    let mut rows: Vec<_> = items
        .iter()
        .filter(|item| item.visible_in_widget())
        .filter(|item| ledger::item_matches(item, model.account_filter, threshold))
        .collect();
    let empty = rows.is_empty();
    let selected = model.selected.as_deref();
    let selected_visible = selected
        .is_some_and(|id| rows.iter().any(|item| item.item.id.as_str() == id));
    let detail_height = if selected_visible {
        selected
            .and_then(|id| cached_detail_height(ui, id))
            .unwrap_or_else(|| {
                let item = rows
                    .iter()
                    .find(|item| selected == Some(item.item.id.as_str()))
                    .expect("selected row is visible");
                detail_estimate(*item)
            })
    } else {
        0.0
    };
    let placements: Vec<_> = rows
        .iter()
        .map(|item| {
            let opens = selected == Some(item.item.id.as_str());
            let extra = if opens { detail_height } else { 0.0 };
            let block = full_row(ui, row_height + extra);
            let row = Rect::from_min_size(block.min, vec2(block.width(), row_height));
            let detail = opens.then(|| {
                Rect::from_min_size(
                    block.min + vec2(0.0, row_height),
                    vec2(block.width(), detail_height),
                )
            });
            (row, detail)
        })
        .collect();
    let rects: Vec<_> = placements.iter().map(|(rect, _)| *rect).collect();
    let reorder = display_drag::preview(ui, "dashboard-order", &mut rows, &rects, actions);
    let previous_id = Id::new("dashboard-previous-selection");
    let previous = ui
        .ctx()
        .data(|data| data.get_temp::<Option<String>>(previous_id))
        .flatten();
    let just_opened = model.selected.is_some() && previous.as_deref() != model.selected.as_deref();
    let mut opened_detail = None;
    let hide_label = crate::i18n::text("隐藏", "Hide");
    for (item, (rect, detail_rect)) in rows.into_iter().zip(placements) {
        let id = item.item.id.as_str();
        let is_selected = selected == Some(id);
        let claim = at(rect, HANDLE, 0.0, (rect.width() - HANDLE).max(0.0), rect.height());
        let gesture = display_drag::track(ui, "dashboard-swipe", id, claim);
        // Only a leftward swipe hides; the other way slides and springs back.
        let hides = gesture.travels(true);
        let response = ui.interact(
            claim,
            ui.make_persistent_id(("ledger-account", &item.item.id)),
            Sense::click(),
        );
        response.widget_info(|| {
            egui::WidgetInfo::labeled(
                egui::WidgetType::Button,
                true,
                crate::i18n::account_label(
                    item.snapshot.account.id.as_str(),
                    ledger::row_label(item, false),
                ),
            )
        });
        let hovered = ui.rect_contains_pointer(rect);
        let lifted = reorder.as_ref().is_some_and(|reorder| reorder.item == item.item.id);
        if hides {
            display_drag::paint_reveal(ui, rect, gesture, hide_label, p.critical, p);
        }
        let fill = if lifted {
            p.accent_tint
        } else if is_selected {
            p.raised
        } else if hovered || gesture.dragging {
            p.hover
        } else {
            p.canvas
        };
        let mut sheet = ui.new_child(
            UiBuilder::new()
                .id_salt(("ledger-row", id))
                .max_rect(rect)
                .layout(Layout::top_down(Align::Min)),
        );
        sheet.set_clip_rect(ui.clip_rect().intersect(rect));
        display_drag::paint_sheet(&sheet, rect, gesture.offset, fill, p);
        display_drag::paint_lifted(&sheet, rect, reorder.as_ref(), &item.item.id, p);
        let acted = paint_row(
            &sheet,
            rect,
            gesture.offset,
            columns,
            item,
            &style,
            revision,
            is_selected,
            hovered,
            lifted,
            actions,
        );
        let handle = ui
            .interact(
                at(rect, 2.0, 0.0, 16.0, rect.height()),
                ui.make_persistent_id(("ledger-handle", &item.item.id)),
                Sense::drag(),
            )
            .on_hover_cursor(CursorIcon::Grab);
        display_drag::grab(ui, &handle, "dashboard-order", &item.item.id, revision);

        if response.clicked() && !gesture.moved && !lifted && !acted {
            actions.push(Action::Select((!is_selected).then(|| id.to_owned())));
        }
        if gesture.commit && hides {
            actions.push(Action::EditDisplay {
                revision,
                edit: quota_core::display::DisplayEdit::SetEnabled {
                    item: item.item.id.clone(),
                    scope: DisplayScope::Widget,
                    enabled: false,
                },
            });
            if is_selected {
                actions.push(Action::Select(None));
            }
        }
        if let Some(detail_rect) = detail_rect.filter(|_| reorder.is_none()) {
            let height = details(ui, detail_rect, item, revision, model, &style, actions);
            store_detail_height(ui, id, height);
            opened_detail = Some(detail_rect);
        }
        let requested = ui
            .ctx()
            .data(|data| data.get_temp::<String>(Id::new(SCROLL_TO_ITEM)));
        if requested.as_deref() == Some(id) {
            ui.scroll_to_rect(rect, Some(Align::Center));
            ui.ctx()
                .data_mut(|data| data.remove::<String>(Id::new(SCROLL_TO_ITEM)));
        }
    }
    if empty {
        ui.add_space(16.0);
        ui.label(
            egui::RichText::new(crate::i18n::tr("没有符合此筛选的额度项"))
                .size(13.0)
                .color(p.secondary),
        );
    }
    hidden_section(ui, items, revision, row_height, p, actions);
    if just_opened {
        if let Some(detail) = opened_detail {
            if !ui.is_rect_visible(detail) {
                ui.scroll_to_rect(detail, Some(Align::Center));
            }
        }
    }
    ui.ctx()
        .data_mut(|data| data.insert_temp(previous_id, model.selected.clone()));
    ui.add_space(20.0);
}

pub(super) fn scroll_to_account(ctx: &egui::Context, id: &str) {
    ctx.data_mut(|data| data.insert_temp(Id::new(SCROLL_TO_ITEM), id.to_owned()));
}

fn detail_estimate(item: &ResolvedDisplayItem<'_>) -> f32 {
    let problem = if item.snapshot.status == Status::Healthy { 0.0 } else { 24.0 };
    let recovery = if ledger::weekly_exhausted(item) { 22.0 } else { 0.0 };
    32.0 + 26.0 + 78.0 + problem + recovery + 172.0 + 12.0 + 32.0
}

fn cached_detail_height(ui: &Ui, id: &str) -> Option<f32> {
    ui.ctx()
        .data(|data| data.get_temp::<(String, f32)>(Id::new(DETAIL_HEIGHT)))
        .filter(|(key, _)| key.as_str() == id)
        .map(|(_, height)| height)
}

fn store_detail_height(ui: &Ui, id: &str, height: f32) {
    let cached = cached_detail_height(ui, id);
    if cached.is_none_or(|old| (old - height).abs() > 0.5) {
        ui.ctx().data_mut(|data| {
            data.insert_temp(Id::new(DETAIL_HEIGHT), (id.to_owned(), height));
        });
        ui.ctx().request_repaint();
    }
}

fn full_row(ui: &mut Ui, height: f32) -> Rect {
    ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover())
        .0
}

fn onboarding(ui: &Ui, rect: Rect, p: Palette, actions: &mut Vec<Action>) {
    use crate::i18n::text as locale;
    let body_w = (rect.width() - 250.0).max(200.0);
    text(
        ui,
        at(rect, 20.0, 14.0, body_w, 26.0),
        Align2::LEFT_CENTER,
        crate::i18n::tr("连接账号，开始查看用量"),
        semibold(17.0),
        p.ink,
    );
    text(
        ui,
        at(rect, 20.0, 42.0, body_w, 20.0),
        Align2::LEFT_CENTER,
        crate::i18n::tr("添加账号后，总览会显示用量与重置时间。"),
        font(12.0),
        p.secondary,
    );
    let steps = [
        locale("1. 选择平台", "1. Pick a provider"),
        locale("2. 连接账号", "2. Connect account"),
        locale("3. 打开悬浮窗", "3. Open widget"),
    ];
    let step_w = ((body_w - 16.0) / 3.0).max(80.0);
    for (idx, step) in steps.into_iter().enumerate() {
        let cell = at(rect, 20.0 + idx as f32 * (step_w + 8.0), 72.0, step_w, 30.0);
        ui.painter().rect_filled(cell, 5.0, p.canvas);
        ui.painter()
            .rect_stroke(cell, 5.0, Stroke::new(px(ui), p.line), StrokeKind::Inside);
        text(ui, cell, Align2::CENTER_CENTER, step, font(11.5), p.ink);
    }
    let x = rect.width() - 216.0;
    if label_button(
        ui,
        at(rect, x, 14.0, 196.0, 28.0),
        "onboarding-accounts",
        crate::i18n::tr("连接账号"),
        p,
        true,
    )
    .clicked()
    {
        actions.push(Action::Show(View::Accounts));
    }
    if label_button(
        ui,
        at(rect, x, 46.0, 196.0, 28.0),
        "onboarding-widget",
        locale("打开悬浮窗", "Open widget"),
        p,
        false,
    )
    .clicked()
    {
        actions.push(Action::Show(View::Widget));
    }
    if label_button(
        ui,
        at(rect, x, 78.0, 196.0, 26.0),
        "onboarding-demo",
        crate::i18n::tr("查看演示"),
        p,
        false,
    )
    .clicked()
    {
        actions.push(Action::SetDemo(true));
    }
}

/// The top of the overview: the measured pace comparison on the left, and the
/// three health counts as centred groups on the right.
fn focus_band(
    ui: &mut Ui,
    rect: Rect,
    model: &mut Model,
    counts: Counts,
    items: &[ResolvedDisplayItem<'_>],
    now: DateTime<Utc>,
    wide: bool,
) {
    let p = Palette::new(&model.theme);
    let (chart, stats) = if wide {
        let stats = at(rect, rect.width() - STATS_W - 18.0, 16.0, STATS_W, rect.height() - 32.0);
        let chart = at(
            rect,
            18.0,
            16.0,
            (rect.width() - STATS_W - 18.0 - 18.0 - 26.0).max(80.0),
            rect.height() - 32.0,
        );
        ui.painter().line_segment(
            [
                pos2(stats.left() - 13.0, rect.top() + 18.0),
                pos2(stats.left() - 13.0, rect.bottom() - 18.0),
            ],
            Stroke::new(px(ui), p.line),
        );
        (chart, stats)
    } else {
        (
            at(rect, 18.0, 14.0, (rect.width() - 36.0).max(60.0), rect.height() - 86.0),
            at(rect, 18.0, rect.height() - 64.0, (rect.width() - 36.0).max(60.0), 52.0),
        )
    };
    dashboard_insights::pace(ui, chart, model, items, now);

    let stats_def = [
        (
            crate::i18n::tr("健康"),
            counts.healthy,
            AccountFilter::Healthy,
            p.ink,
        ),
        (
            crate::i18n::tr("紧迫"),
            counts.low,
            AccountFilter::Low,
            if counts.low > 0 { p.warning } else { p.ink },
        ),
        (
            crate::i18n::tr("需处理"),
            counts.attention,
            AccountFilter::Attention,
            if counts.attention > 0 { p.critical } else { p.ink },
        ),
    ];
    let tile_w = stats.width() / 3.0;
    for (index, (label, count, filter, color)) in stats_def.into_iter().enumerate() {
        let tile = at(stats, index as f32 * tile_w, 0.0, tile_w, stats.height());
        let active = model.account_filter == filter;
        let response = hit(ui, tile, ("focus-stat", index), label);
        if active || response.hovered() {
            ui.painter().rect_filled(tile.shrink(1.0), 5.0, if active { p.raised } else { p.hover });
        }
        if active {
            ui.painter().rect_stroke(
                tile.shrink(1.0),
                5.0,
                Stroke::new(px(ui), p.accent),
                StrokeKind::Inside,
            );
        }
        // The count and its label travel together, centred as one block.
        let block_h = 44.0_f32.min(tile.height());
        let top = tile.center().y - block_h * 0.5;
        text(
            ui,
            Rect::from_min_max(pos2(tile.left(), top), pos2(tile.right(), top + 26.0)),
            Align2::CENTER_CENTER,
            count,
            number(24.0),
            color,
        );
        text(
            ui,
            Rect::from_min_max(pos2(tile.left(), top + 26.0), pos2(tile.right(), top + block_h)),
            Align2::CENTER_CENTER,
            label,
            font(12.0),
            p.secondary,
        );
        if response.clicked() {
            model.account_filter = if active { AccountFilter::All } else { filter };
            ui.ctx().request_repaint();
        }
    }
    if stats.height() >= 96.0 {
        text(
            ui,
            Rect::from_min_max(
                pos2(stats.left(), stats.bottom() - 16.0),
                pos2(stats.right(), stats.bottom()),
            ),
            Align2::CENTER_CENTER,
            crate::i18n::text("点击按状态筛选", "Click to filter by status"),
            font(11.0),
            p.tertiary,
        );
    }
}

fn draw_toolbar(
    ui: &Ui,
    rect: Rect,
    model: &mut Model,
    counts: Counts,
    has_month: bool,
    p: Palette,
    actions: &mut Vec<Action>,
) -> bool {
    let english = crate::i18n::english();
    let narrow = rect.height() > 40.0;
    let title_width = if english { 94.0 } else { 76.0 };
    text(
        ui,
        at(rect, 0.0, 0.0, title_width, 28.0),
        Align2::LEFT_CENTER,
        crate::i18n::tr("额度账本"),
        semibold(14.0),
        p.ink,
    );
    let filters = [
        (crate::i18n::tr("全部"), counts.all, AccountFilter::All),
        (crate::i18n::tr("紧迫"), counts.low, AccountFilter::Low),
        (
            crate::i18n::tr("需处理"),
            counts.attention,
            AccountFilter::Attention,
        ),
    ];
    let choice_label = crate::i18n::tr("选择额度");
    let choice_w = (ui
        .painter()
        .layout_no_wrap(choice_label.into(), semibold(13.0), p.ink)
        .size()
        .x
        .ceil()
        + 18.0)
        .clamp(86.0, 118.0);
    let measure_w = if english { 128.0 } else { 96.0 };
    let month_w = if has_month { 56.0 } else { 0.0 };
    let choice_x = rect.width() - choice_w;
    let (measure_x, month_x) = if narrow {
        let measure = rect.width() - measure_w;
        (measure, measure - 8.0 - month_w)
    } else {
        let measure = choice_x - 8.0 - measure_w;
        (measure, measure - 8.0 - month_w)
    };
    let controls_left = if has_month { month_x } else { measure_x };
    let filter_start = if narrow { 0.0 } else { title_width + 6.0 };
    let filter_y = if narrow { 31.0 } else { 2.0 };
    let filter_limit = if narrow {
        (controls_left - 12.0).max(0.0)
    } else {
        (controls_left - filter_start - 12.0).max(0.0)
    };
    let mut filter_x = filter_start;
    for (index, (label, count, filter)) in filters.into_iter().enumerate() {
        let caption = format!("{label} {count}");
        let pill_w = ui
            .painter()
            .layout_no_wrap(caption.clone(), font(12.0), p.ink)
            .size()
            .x
            .ceil()
            .max(42.0)
            + 18.0;
        if filter_x + pill_w > filter_start + filter_limit && filter_x > filter_start {
            break;
        }
        let cell = at(rect, filter_x, filter_y, pill_w, 24.0);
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
        filter_x += pill_w + 6.0;
    }
    let second_y = if narrow { 30.0 } else { 0.0 };
    let second_h = if narrow { 26.0 } else { 28.0 };
    if has_month
        && label_button(
            ui,
            at(rect, month_x, second_y, month_w, second_h),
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
        actions.push(Action::ToggleDashboardMonthly);
    }
    let measure = at(rect, measure_x, second_y, measure_w, second_h);
    if segment(
        ui,
        measure,
        "quota-measure",
        [crate::i18n::tr("剩余"), crate::i18n::tr("已用")],
        model.show_used,
        p,
    ) {
        model.show_used = !model.show_used;
        ui.ctx().request_repaint();
    }
    let choices = at(rect, choice_x, 0.0, choice_w, 28.0);
    let id = egui::Id::new("ledger-choose");
    let mut open = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(id))
        .unwrap_or(false);
    if label_button(ui, choices, id, choice_label, p, open).clicked() {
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

/// Paints one ledger row at `offset`, inside a sheet that already clipped it.
/// Returns `true` when one of the row's own buttons took the click.
#[allow(clippy::too_many_arguments)]
fn paint_row(
    ui: &Ui,
    rect: Rect,
    offset: f32,
    columns: Columns,
    item: &ResolvedDisplayItem<'_>,
    style: &RowStyle<'_>,
    revision: u64,
    is_selected: bool,
    hovered: bool,
    lifted: bool,
    actions: &mut Vec<Action>,
) -> bool {
    let p = style.p;
    let account = item.snapshot;
    let id = item.item.id.as_str();
    let account_id = account.account.id.as_str();
    let row = rect.translate(vec2(offset, 0.0));
    let label = crate::i18n::account_label(account_id, ledger::row_label(item, false));
    let severity = item_severity(item, style.theme.low_threshold);
    let recovering = ledger::weekly_exhausted(item);
    let healthy = account.status == Status::Healthy;
    let mut acted = false;

    if is_selected && !lifted {
        ui.painter().rect_stroke(
            row,
            4.0,
            Stroke::new(px(ui), p.strong),
            StrokeKind::Inside,
        );
    } else if !lifted {
        rule(ui, row, p.row);
    }
    let mark = if recovering {
        Some(p.tertiary)
    } else {
        style.row_marker(account, severity)
    };
    if let Some(mark) = mark {
        ui.painter()
            .rect_filled(at(row, HANDLE, 5.0, 3.0, row.height() - 10.0), 1.5, mark);
    }
    display_drag::paint_grip(
        ui,
        at(row, 2.0, 0.0, 16.0, row.height()),
        lifted,
        hovered || lifted,
        p,
    );

    // The row actions live in the name column, so nothing ever covers a reading.
    let show_actions = (hovered || is_selected) && !lifted;
    let action_w = if show_actions { 78.0 } else { 0.0 };
    let name_w = (columns.names - HANDLE - 8.0 - action_w).max(40.0);
    text(
        ui,
        at(row, HANDLE + 6.0, 4.0, name_w, 20.0),
        Align2::LEFT_CENTER,
        label,
        semibold(13.0),
        if recovering { p.secondary } else { p.ink },
    );
    let mut subtitle = if healthy {
        if account.account.name != account.account.alias {
            crate::i18n::account_name(account).to_owned()
        } else {
            observed_label(account)
        }
    } else {
        status_label(account).to_owned()
    };
    if recovering {
        let recovery = crate::i18n::text("周额度恢复中", "Weekly quota recovering");
        subtitle = if subtitle.is_empty() {
            recovery.into()
        } else {
            format!("{subtitle} · {recovery}")
        };
    }
    text(
        ui,
        at(row, HANDLE + 6.0, 23.0, name_w, 15.0),
        Align2::LEFT_CENTER,
        subtitle,
        font(11.5),
        if recovering {
            p.tertiary
        } else if !healthy {
            severity.color(p)
        } else {
            p.secondary
        },
    );

    if show_actions {
        let action_x = columns.names - action_w + 2.0;
        if icon_button(
            ui,
            at(row, action_x, 9.0, 22.0, 22.0),
            ("account-refresh", &item.item.id),
            crate::i18n::tr("刷新账号"),
            Icon::Refresh,
            p,
            false,
        )
        .clicked()
        {
            acted = true;
            actions.push(Action::RefreshAccount(account_id.into()));
        }
        if icon_button(
            ui,
            at(row, action_x + 26.0, 9.0, 22.0, 22.0),
            ("account-details", &item.item.id),
            crate::i18n::tr("查看账号详情"),
            Icon::More,
            p,
            false,
        )
        .clicked()
        {
            acted = true;
            actions.push(Action::Select((!is_selected).then(|| id.to_owned())));
        }
        if icon_button(
            ui,
            at(row, action_x + 52.0, 9.0, 22.0, 22.0),
            ("account-hide", &item.item.id),
            crate::i18n::text("隐藏此项", "Hide this item"),
            Icon::Minimize,
            p,
            false,
        )
        .clicked()
        {
            acted = true;
            actions.push(Action::EditDisplay {
                revision,
                edit: quota_core::display::DisplayEdit::SetEnabled {
                    item: item.item.id.clone(),
                    scope: DisplayScope::Widget,
                    enabled: false,
                },
            });
            if is_selected {
                actions.push(Action::Select(None));
            }
        }
    }

    if matches!(item.item.metric, DisplayMetric::Group { .. }) {
        for (index, meter) in item
            .windows
            .into_iter()
            .take(columns.windows)
            .enumerate()
        {
            style.cell(ui, columns.cell(row, index), account, meter);
        }
    } else {
        let lane = columns.lane(row);
        let lane = at(lane, -6.0, 3.0, lane.width() + 6.0, lane.height() - 6.0);
        ui.painter().rect_filled(lane, 3.0, p.surface);
        if !item.scalar.is_some_and(|meter| style.monetary_balance(ui, lane, account, meter)) {
            let kind = if matches!(item.item.metric, DisplayMetric::Balance { .. }) {
                crate::i18n::tr("余额")
            } else {
                crate::i18n::tr("其他指标")
            };
            text(
                ui,
                at(lane, 6.0, 0.0, 60.0, lane.height()),
                Align2::LEFT_CENTER,
                kind,
                font(12.0),
                p.secondary,
            );
            style.cell(
                ui,
                at(lane, 68.0, 0.0, (lane.width() - 74.0).max(0.0), lane.height()),
                account,
                item.scalar,
            );
        }
    }
    acted
}

/// The expanded row: what each window reads now, when it comes back, and the
/// measured trend underneath. Sampling detail lives here, not in every row.
fn details(
    ui: &mut Ui,
    rect: Rect,
    item: &ResolvedDisplayItem<'_>,
    revision: u64,
    model: &Model,
    style: &RowStyle<'_>,
    actions: &mut Vec<Action>,
) -> f32 {
    let p = style.p;
    let account = item.snapshot;
    ui.scope_builder(UiBuilder::new().max_rect(rect), |ui| {
        egui::Frame::new()
            .fill(p.surface)
            .stroke(Stroke::new(px(ui), p.line))
            .corner_radius(6)
            .inner_margin(egui::Margin::same(16))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.spacing_mut().item_spacing.y = 0.0;
                let width = ui.available_width();
                let title = if ledger::row_label(item, false) == crate::i18n::account_name(account) {
                    crate::i18n::account_name(account).to_owned()
                } else {
                    format!(
                        "{} · {}",
                        crate::i18n::account_name(account),
                        ledger::row_label(item, false)
                    )
                };
                let (head, _) = ui.allocate_exact_size(vec2(width, 30.0), Sense::hover());
                text(
                    ui,
                    at(head, 0.0, 0.0, (width - 260.0).max(60.0), 30.0),
                    Align2::LEFT_CENTER,
                    title,
                    semibold(16.0),
                    p.ink,
                );
                let mut right = head.right();
                for (index, (label, action)) in [
                    (
                        crate::i18n::tr("关闭详情"),
                        Action::Select(None),
                    ),
                    (
                        crate::i18n::text("隐藏此额度", "Hide this item"),
                        Action::EditDisplay {
                            revision,
                            edit: quota_core::display::DisplayEdit::SetEnabled {
                                item: item.item.id.clone(),
                                scope: DisplayScope::Widget,
                                enabled: false,
                            },
                        },
                    ),
                    (
                        crate::i18n::tr("管理账号"),
                        Action::ManageAccount(account.account.id.clone()),
                    ),
                ]
                .into_iter()
                .enumerate()
                {
                    let w = ui
                        .painter()
                        .layout_no_wrap(label.to_owned(), semibold(12.5), p.secondary)
                        .size()
                        .x
                        .ceil()
                        + 22.0;
                    right -= w;
                    if label_button(
                        ui,
                        Rect::from_min_max(pos2(right, head.top() + 2.0), pos2(right + w, head.bottom() - 2.0)),
                        ("detail-action", index),
                        label,
                        p,
                        false,
                    )
                    .clicked()
                    {
                        actions.push(action);
                    }
                    right -= 4.0;
                }
                rule(ui, head, p.line);
                ui.add_space(12.0);

                let (strip, _) = ui.allocate_exact_size(vec2(width, 66.0), Sense::hover());
                paint_glance(ui, strip, item, style);

                if account.status != Status::Healthy {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(problem_hint(account.problem.as_deref()))
                            .font(font(12.0))
                            .color(p.warning),
                    );
                }
                if ledger::weekly_exhausted(item) {
                    ui.add_space(8.0);
                    ui.label(
                        RichText::new(crate::i18n::text(
                            "周额度已用尽，等待恢复。",
                            "Weekly quota is exhausted and waiting to recover.",
                        ))
                        .font(font(12.0))
                        .color(p.tertiary),
                    );
                }
                ui.add_space(12.0);
                dashboard_insights::draw_trends(ui, item, model, style.now, p);
                ui.add_space(4.0);
                text(
                    ui,
                    at(
                        Rect::from_min_size(ui.cursor().min, vec2(width, 16.0)),
                        0.0,
                        0.0,
                        width,
                        16.0,
                    ),
                    Align2::LEFT_CENTER,
                    crate::i18n::format!(
                        "{} · {}",
                        "{} · {}",
                        observed_label(account),
                        status_label(account)
                    ),
                    font(11.0),
                    p.tertiary,
                );
                ui.add_space(16.0);
            })
            .response
            .rect
            .height()
    })
    .inner
}

/// One tile per window: the ring with the share that is left, the reading in
/// full beside it, and when it comes back.
fn paint_glance(ui: &Ui, strip: Rect, item: &ResolvedDisplayItem<'_>, style: &RowStyle<'_>) {
    let p = style.p;
    let account = item.snapshot;
    let tiles: Vec<(WindowKey, Option<&quota_core::Meter>)> = WindowKey::ALL
        .into_iter()
        .take(style.appearance.window_count())
        .enumerate()
        .map(|(index, key)| (key, item.windows[index]))
        .collect();
    let count = tiles.len().max(1);
    let gap = 12.0;
    let tile_w = ((strip.width() - gap * (count - 1) as f32) / count as f32).max(40.0);
    for (index, (key, meter)) in tiles.into_iter().enumerate() {
        let tile = at(strip, index as f32 * (tile_w + gap), 0.0, tile_w, strip.height());
        ui.painter().rect_filled(tile, 5.0, p.canvas);
        ui.painter()
            .rect_stroke(tile, 5.0, Stroke::new(px(ui), p.line), StrokeKind::Inside);
        let side = (tile.height() - 20.0).clamp(24.0, 46.0);
        let ring_rect = Rect::from_min_size(
            pos2(tile.left() + 10.0, tile.center().y - side * 0.5),
            vec2(side, side),
        );
        let text_left = ring_rect.right() + 12.0;
        let text_right = tile.right() - 12.0;
        let head = Rect::from_min_max(
            pos2(text_left, tile.top() + 8.0),
            pos2(text_right.max(text_left + 10.0), tile.top() + 24.0),
        );
        let body = Rect::from_min_max(
            pos2(text_left, tile.top() + 26.0),
            pos2(text_right.max(text_left + 10.0), tile.bottom() - 10.0),
        );
        let tint = ring::window_tint(key, p);
        text(
            ui,
            head,
            Align2::LEFT_CENTER,
            key.label(),
            font(11.5),
            p.secondary,
        );
        let Some(meter) = meter else {
            ring::paint(
                ui,
                ring_rect,
                &ring::Ring {
                    kind: ring::RingKind::Missing,
                    ratio: None,
                    arc: p.tertiary,
                    base: tint.gamma_multiply(0.50),
                    center: "—",
                    center_font: ring::center_font(side, false),
                    center_color: p.tertiary,
                },
            );
            text(
                ui,
                body,
                Align2::LEFT_CENTER,
                "—",
                font(16.0),
                p.tertiary,
            );
            continue;
        };
        let (kind, arc, center, center_color) = style.ring_reading(account, meter);
        let cached = account.status != Status::Healthy;
        ring::paint(
            ui,
            ring_rect,
            &ring::Ring {
                kind,
                ratio: percentage(&meter.limit),
                arc,
                base: if cached {
                    tint.gamma_multiply(0.32)
                } else {
                    tint.gamma_multiply(0.55)
                },
                center: &center,
                center_font: ring::center_font(side, center.is_ascii()),
                center_color,
            },
        );
        // The ring carries the share; the line beside it carries the amount, so
        // a window that reports both never makes the reader choose.
        let numerical = match &meter.limit {
            Limit::Amount {
                remaining,
                total,
                used,
                unit,
            } if *unit != Unit::Credit => {
                let amount = if style.show_used { used } else { remaining };
                format!("{amount}/{}", ledger::amount_text(total, *unit))
            }
            _ => ledger::value(meter, style.theme, style.show_used),
        };
        text(
            ui,
            body,
            Align2::LEFT_CENTER,
            numerical,
            number(17.0),
            if cached { p.secondary } else { p.ink },
        );
        let reset = match meter.reset {
            Reset::At { at } if at > style.now => crate::i18n::format!(
                "{} 后恢复",
                "resets in {}",
                ledger::compact_time((at - style.now).num_seconds())
            ),
            Reset::At { at } => short_time(at),
            Reset::Unknown => crate::i18n::tr("时间未知").to_owned(),
            Reset::None => String::new(),
        };
        if !reset.is_empty() {
            text(
                ui,
                head,
                Align2::RIGHT_CENTER,
                reset,
                font(11.5),
                p.tertiary,
            );
        }
    }
}

fn hidden_section(
    ui: &mut Ui,
    items: &[ResolvedDisplayItem<'_>],
    revision: u64,
    row_height: f32,
    p: Palette,
    actions: &mut Vec<Action>,
) {
    if items.is_empty() {
        return;
    }
    let hidden: Vec<_> = items
        .iter()
        .filter(|item| !item.visible_in_widget())
        .collect();
    ui.add_space(10.0);
    let head = full_row(ui, 28.0);
    let open_id = Id::new(HIDDEN_OPEN);
    let mut open = ui
        .ctx()
        .data(|data| data.get_temp::<bool>(open_id))
        .unwrap_or(false);
    let label = crate::i18n::format!("已隐藏 {} 项", "{} hidden", hidden.len());
    let caption = if hidden.is_empty() {
        label
    } else {
        format!("{label}  {}", if open { "−" } else { "+" })
    };
    let toggle = hit(ui, head, "dashboard-hidden-toggle", &caption);
    if toggle.hovered() {
        ui.painter().rect_filled(head, 4.0, p.hover);
    }
    text(
        ui,
        at(head, 0.0, 0.0, 120.0, head.height()),
        Align2::LEFT_CENTER,
        caption,
        font(12.0),
        p.secondary,
    );
    text(
        ui,
        at(head, 128.0, 0.0, (head.width() - 128.0).max(0.0), head.height()),
        Align2::RIGHT_CENTER,
        display_drag::swipe_hint(),
        font(11.0),
        p.tertiary,
    );
    rule(ui, head, p.line);
    if toggle.clicked() && !hidden.is_empty() {
        open = !open;
        ui.ctx().request_repaint();
    }
    if hidden.is_empty() {
        open = false;
    }
    if open {
        for item in hidden {
            hidden_row(ui, row_height, item, revision, p, actions);
        }
    }
    ui.ctx()
        .data_mut(|data| data.insert_temp(open_id, open));
}

fn hidden_row(
    ui: &mut Ui,
    row_height: f32,
    item: &ResolvedDisplayItem<'_>,
    revision: u64,
    p: Palette,
    actions: &mut Vec<Action>,
) {
    let rect = full_row(ui, row_height);
    let id = item.item.id.as_str();
    let restore_label = crate::i18n::text("恢复显示", "Restore");
    let restore_width = if crate::i18n::english() { 88.0 } else { 76.0 };
    let restore = at(
        rect,
        rect.width() - restore_width,
        4.0,
        restore_width,
        rect.height() - 8.0,
    );
    let claim = at(
        rect,
        0.0,
        0.0,
        (rect.width() - restore_width - 8.0).max(0.0),
        rect.height(),
    );
    let gesture = display_drag::track(ui, "dashboard-hidden-swipe", id, claim);
    // Only a rightward swipe restores; the other way slides and springs back.
    let restores = gesture.travels(false);
    let hovered = ui.rect_contains_pointer(rect);
    if restores {
        display_drag::paint_reveal(ui, rect, gesture, restore_label, p.accent, p);
    }
    let fill = if hovered || gesture.dragging { p.hover } else { p.canvas };
    let mut sheet = ui.new_child(
        UiBuilder::new()
            .id_salt(("hidden-row", id))
            .max_rect(rect)
            .layout(Layout::top_down(Align::Min)),
    );
    sheet.set_clip_rect(ui.clip_rect().intersect(rect));
    display_drag::paint_sheet(&sheet, rect, gesture.offset, fill, p);
    let row = rect.translate(vec2(gesture.offset, 0.0));
    let label = crate::i18n::account_label(
        item.snapshot.account.id.as_str(),
        ledger::row_label(item, false),
    );
    text(
        &sheet,
        at(row, HANDLE + 6.0, 0.0, (rect.width() - restore_width - 40.0).max(0.0), rect.height()),
        Align2::LEFT_CENTER,
        label,
        font(12.0),
        p.secondary,
    );
    rule(&sheet, row, p.row);
    let mut restore_now = label_button(
        ui,
        restore,
        ("dashboard-restore", &item.item.id),
        restore_label,
        p,
        false,
    )
    .clicked();
    if gesture.commit && restores {
        restore_now = true;
    }
    if restore_now {
        actions.push(Action::EditDisplay {
            revision,
            edit: quota_core::display::DisplayEdit::SetEnabled {
                item: item.item.id.clone(),
                scope: DisplayScope::Widget,
                enabled: true,
            },
        });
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
        crate::i18n::format!("{} 账号", "{} accounts", accounts.len()),
        font(12.0),
        p.secondary,
    );
    text(
        ui,
        r.shrink2(vec2(24.0, 0.0)),
        Align2::RIGHT_CENTER,
        now.map_or_else(
            || crate::i18n::tr("尚无用量采样").into(),
            |clock| crate::i18n::format!("最近采样 {clock}", "Last reading {clock}"),
        ),
        font(12.0),
        p.secondary,
    );
}
