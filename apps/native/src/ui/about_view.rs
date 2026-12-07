use egui::{vec2, Align2, Context, Id, Modal, RichText, Sense};

use crate::updates::{Status, Updates, VERSION};

use super::{
    chrome::{at, brand, rule, text},
    tokens::{font, semibold, Palette},
    Action,
};

const ID: &str = "about-app";
const WIDTH: f32 = 360.0;

pub(super) fn is_open(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(Id::new(ID)))
        .unwrap_or(false)
}

pub(super) fn open(ctx: &Context) {
    ctx.data_mut(|data| data.insert_temp(Id::new(ID), true));
}

pub(super) fn draw(ctx: &Context, updates: &Updates, p: Palette, actions: &mut Vec<Action>) {
    if !is_open(ctx) {
        return;
    }
    let dialog = Modal::new(Id::new(ID)).show(ctx, |ui| {
        ui.set_width(WIDTH);
        ui.spacing_mut().item_spacing.y = 6.0;

        // What this is, and which build it is, on one line.
        let (head, _) = ui.allocate_exact_size(vec2(WIDTH, 36.0), Sense::hover());
        brand(ui, at(head, 0.0, 9.0, 18.0, 18.0), p);
        text(
            ui,
            at(head, 28.0, 0.0, 180.0, 36.0),
            Align2::LEFT_CENTER,
            "QuotaMochi",
            semibold(16.0),
            p.ink,
        );
        text(
            ui,
            at(head, 0.0, 0.0, WIDTH, 36.0),
            Align2::RIGHT_CENTER,
            crate::i18n::format!("当前版本 v{VERSION}", "Version v{VERSION}"),
            font(12.0),
            p.secondary,
        );
        rule(ui, head, p.line);
        ui.add_space(4.0);

        ui.label(
            RichText::new(crate::i18n::tr(
                "如果 QuotaMochi 对你有帮助，欢迎点个 Star，让更多人看到。谢谢！",
            ))
            .font(font(13.0))
            .color(p.ink),
        );
        if ui.button(crate::i18n::tr("★  在 GitHub 点 Star")).clicked() {
            actions.push(Action::OpenProject);
        }
        ui.add_space(8.0);

        // Updates: the state first, then the two controls that change it.
        let checking = matches!(updates.status, Status::Checking);
        let mut closed = false;
        let mut check_on_startup = updates.settings.check_on_startup;
        if ui
            .checkbox(&mut check_on_startup, crate::i18n::tr("启动时检查更新"))
            .changed()
        {
            actions.push(Action::SetUpdateOnStartup(check_on_startup));
        }
        let (status, tone) = match &updates.status {
            Status::Idle => (String::new(), p.secondary),
            Status::Checking => (
                crate::i18n::tr("正在检查版本…").to_owned(),
                p.secondary,
            ),
            Status::Checked(release) if release.update_available => (
                crate::i18n::format!(
                    "发现新版本 {}",
                    "Update available: {}",
                    release.tag
                ),
                p.accent,
            ),
            Status::Checked(release) => (
                crate::i18n::format!(
                    "已经是最新版本（{}）",
                    "Up to date ({})",
                    release.tag
                ),
                p.secondary,
            ),
            Status::Error(message) => (crate::i18n::tr(message).to_owned(), p.warning),
        };
        if !status.is_empty() {
            ui.label(RichText::new(status).font(font(12.5)).color(tone));
        }
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(
                    !checking,
                    egui::Button::new(crate::i18n::tr("检查更新")),
                )
                .clicked()
            {
                actions.push(Action::CheckRelease);
            }
            if matches!(&updates.status, Status::Checked(release) if release.update_available)
                && ui.button(crate::i18n::tr("打开发布页")).clicked()
            {
                actions.push(Action::OpenReleasePage);
            }
            if ui.button(crate::i18n::tr("关闭")).clicked() {
                closed = true;
            }
        });
        closed
    });
    if dialog.inner || dialog.should_close() {
        ctx.data_mut(|data| data.remove::<bool>(Id::new(ID)));
    }
}
