use egui::{RichText, Ui};

use super::tokens::{self, font, semibold};
use crate::model::{Notice, NoticeKind};

pub fn section_title(ui: &mut Ui, value: &str, size: f32) {
    ui.label(RichText::new(value).font(semibold(size)));
}

pub fn muted_text(ui: &mut Ui, value: impl Into<String>, size: f32) {
    let color = ui.visuals().widgets.noninteractive.fg_stroke.color;
    ui.label(RichText::new(value).font(font(size)).color(color));
}

pub fn draw_notice(ui: &mut Ui, notice: Option<&Notice>) {
    if let Some(notice) = notice {
        let color = match notice.kind {
            NoticeKind::Success => {
                if ui.visuals().dark_mode {
                    tokens::HEALTHY
                } else {
                    tokens::rgb(0x158A74)
                }
            }
            NoticeKind::Info => ui.visuals().hyperlink_color,
            NoticeKind::Error => ui.visuals().error_fg_color,
        };
        ui.label(
            RichText::new(crate::i18n::tr(&notice.text))
                .font(font(12.0))
                .color(color),
        );
    }
}

pub fn problem_hint(code: Option<&str>) -> String {
    match code.unwrap_or("adapter_error") {
        "unsupported" => {
            crate::i18n::tr("此平台尚未内置连接方式。已有独立用量工具时，可在高级设置连接。").into()
        }
        "opendesign_control_required" => crate::i18n::tr(
            "请使用 Vela 登录，或粘贴已开通用量权限且以 vela_ctrl_ 开头的额度授权密钥。",
        )
        .into(),
        "antigravity_cli_missing" => {
            crate::i18n::tr("先安装并登录 Antigravity CLI，然后点击「测试连接」。").into()
        }
        "antigravity_login_required" => {
            crate::i18n::tr("登录你的 Google 账号，然后回来点击「测试连接」。").into()
        }
        "antigravity_usage_unavailable" => {
            crate::i18n::tr("当前 CLI 未提供可读取的额度数据。请更新 Antigravity CLI，再测试连接。")
                .into()
        }
        "antigravity_no_quota" => {
            crate::i18n::tr("当前账号暂未返回可查看的额度。可在 Antigravity 的 /usage 中确认。")
                .into()
        }
        "not_fetched" => crate::i18n::tr("读取用量需要几秒。也可以点击「测试连接」重试。").into(),
        "disabled" => crate::i18n::tr("此账号已停用。重新启用后会采集新的用量。").into(),
        "http_429" => crate::i18n::tr("上游限制了请求频率。采集会按照退避时间恢复。").into(),
        "auth_required" | "credential_missing" | "credential_unavailable" => {
            crate::i18n::tr("认证失效或缺少凭据。更新环境变量、登录或密钥后，重新启用账号。").into()
        }
        "entitlement_required" => crate::i18n::tr("当前账号没有对应套餐的用量查询权限。").into(),
        "balance_required" => crate::i18n::tr("DeepSeek 账户余额不足。").into(),
        "duplicate_profile" | "invalid_profile" => {
            crate::i18n::tr("请选择有效且未被其他账号使用的 Codex 独立目录。").into()
        }
        "cache_stale" => crate::i18n::tr("上次采样已过期，正在等待更新。").into(),
        other => crate::i18n::format!("采集异常（{other}）。", "Quota check failed ({other})."),
    }
}
