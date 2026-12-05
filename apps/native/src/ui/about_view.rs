use egui::{Context, Id, Modal, RichText};

use crate::updates::{Status, Updates, VERSION};

use super::{
    tokens::{font, semibold, Palette},
    Action,
};

const ID: &str = "about-app";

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
        ui.set_width(360.0);
        ui.spacing_mut().item_spacing.y = 6.0;
        ui.label(
            RichText::new(crate::i18n::tr("关于 QuotaMochi"))
                .font(semibold(16.0))
                .color(p.ink),
        );
        ui.label(
            RichText::new(crate::i18n::format!(
                "当前版本 v{VERSION}",
                "Version v{VERSION}"
            ))
            .font(font(12.0))
            .color(p.secondary),
        );
        ui.add_space(6.0);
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
        let checking = matches!(updates.status, Status::Checking);
        let mut closed = false;
        let mut check_on_startup = updates.settings.check_on_startup;
        if ui
            .checkbox(&mut check_on_startup, crate::i18n::tr("启动时检查更新"))
            .changed()
        {
            actions.push(Action::SetUpdateOnStartup(check_on_startup));
        }
        ui.add_space(4.0);
        match &updates.status {
            Status::Idle => {}
            Status::Checking => {
                ui.label(crate::i18n::tr("正在检查版本…"));
            }
            Status::Checked(release) if release.update_available => {
                ui.label(
                    RichText::new(crate::i18n::format!(
                        "发现新版本 {}",
                        "Update available: {}",
                        release.tag
                    ))
                    .strong()
                    .color(p.accent),
                );
                if ui.button(crate::i18n::tr("打开发布页")).clicked() {
                    actions.push(Action::OpenReleasePage);
                }
            }
            Status::Checked(release) => {
                ui.label(crate::i18n::format!(
                    "已经是最新版本（{}）",
                    "Up to date ({})",
                    release.tag
                ));
            }
            Status::Error(message) => {
                ui.label(RichText::new(crate::i18n::tr(message)).color(p.warning));
            }
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!checking, egui::Button::new(crate::i18n::tr("检查更新")))
                .clicked()
            {
                actions.push(Action::CheckRelease);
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
