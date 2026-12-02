use egui::{Context, Id, Modal, RichText, TextEdit};

use crate::updates::{Status, Updates, VERSION};

use super::{tokens::Palette, Action};

const ID: &str = "about-app";

pub(super) fn is_open(ctx: &Context) -> bool {
    ctx.data(|data| data.get_temp::<bool>(Id::new(ID)))
        .unwrap_or(false)
}

pub(super) fn open(ctx: &Context) {
    ctx.data_mut(|data| data.insert_temp(Id::new(ID), true));
}

pub(super) fn draw(ctx: &Context, updates: &mut Updates, p: Palette, actions: &mut Vec<Action>) {
    if !is_open(ctx) {
        return;
    }
    let dialog = Modal::new(Id::new(ID)).show(ctx, |ui| {
        ui.set_width(356.0);
        ui.heading("关于 QuotaMochi");
        ui.label(RichText::new(format!("当前版本 v{VERSION}")).color(p.secondary));
        ui.add_space(10.0);
        ui.label("GitHub 发布仓库");
        let checking = matches!(updates.status, Status::Checking);
        let mut closed = false;
        ui.add_enabled_ui(!checking, |ui| {
            ui.add(
                TextEdit::singleline(&mut updates.draft.repository)
                    .desired_width(f32::INFINITY)
                    .char_limit(256)
                    .hint_text("owner/repository 或 Releases 链接"),
            );
            ui.checkbox(&mut updates.draft.check_on_startup, "启动时检查更新");
        });
        ui.add_space(4.0);
        match &updates.status {
            Status::Idle => {}
            Status::Checking => {
                ui.label("正在检查版本…");
            }
            Status::Checked(release) if release.update_available => {
                ui.label(
                    RichText::new(format!("发现新版本 {}", release.tag))
                        .strong()
                        .color(p.accent),
                );
                if ui.button("打开发布页").clicked() {
                    actions.push(Action::OpenReleasePage);
                }
            }
            Status::Checked(release) => {
                ui.label(format!("已经是最新版本（{}）", release.tag));
            }
            Status::Error(message) => {
                ui.label(RichText::new(*message).color(p.warning));
            }
        }
        ui.add_space(10.0);
        ui.horizontal(|ui| {
            if ui
                .add_enabled(!checking, egui::Button::new("检查更新"))
                .clicked()
            {
                actions.push(Action::SaveReleaseSettings { check: true });
            }
            if ui
                .add_enabled(
                    !checking && updates.draft != updates.settings,
                    egui::Button::new("保存"),
                )
                .clicked()
            {
                actions.push(Action::SaveReleaseSettings { check: false });
            }
            if ui.button("关闭").clicked() {
                closed = true;
            }
        });
        closed
    });
    if dialog.inner || dialog.should_close() {
        ctx.data_mut(|data| data.remove::<bool>(Id::new(ID)));
    }
}
