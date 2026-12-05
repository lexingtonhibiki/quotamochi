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
                    tokens::rgb(0x327247)
                }
            }
            NoticeKind::Info => ui.visuals().hyperlink_color,
            NoticeKind::Error => ui.visuals().error_fg_color,
        };
        ui.label(RichText::new(&notice.text).font(font(12.0)).color(color));
    }
}

pub fn problem_hint(code: Option<&str>) -> String {
    match code.unwrap_or("adapter_error") {
        "unsupported" => "此平台尚未内置连接方式。已有独立用量工具时，可在高级设置连接。".into(),
        "opendesign_control_required" => {
            "请使用 Vela 登录，或粘贴已开通用量权限且以 vela_ctrl_ 开头的额度授权密钥。".into()
        }
        "antigravity_cli_missing" => {
            "未找到官方 Antigravity CLI。请安装 CLI 后重试，或选择 agy 程序位置。".into()
        }
        "antigravity_login_required" => {
            "CLI 尚未登录。请打开 Antigravity 完成 Google 登录，再点「测试并连接」。".into()
        }
        "antigravity_usage_unavailable" => {
            "当前 CLI 未返回结构化额度。请更新官方 Antigravity CLI（agy usage --json）后重试。"
                .into()
        }
        "antigravity_no_quota" => {
            "已连接，但官方 CLI 未返回可用额度。请在 CLI 中确认账号与套餐状态。".into()
        }
        "antigravity_timeout" => {
            "读取 Antigravity 额度超时。请确认官方 CLI 能正常运行后重试。".into()
        }
        "antigravity_process_failed" => {
            "Antigravity CLI 未能正常完成。请更新或重新登录官方 CLI 后重试。".into()
        }
        "antigravity_account_conflict" => {
            "账号配置在验证期间已变化。请再次测试并连接，以使用最新配置。".into()
        }
        "storage_unavailable" => "已验证登录，但账号保存失败。请重试。".into(),
        "probe_unavailable" => "无法启动 Antigravity 验证。请重启应用后重试。".into(),
        "not_fetched" => "读取用量需要几秒。也可以点击「测试连接」重试。".into(),
        "disabled" => "此账号已停用。重新启用后会采集新的用量。".into(),
        "http_429" => "上游限制了请求频率。采集会按照退避时间恢复。".into(),
        "auth_required" | "credential_missing" | "credential_unavailable" => {
            "认证失效或缺少凭据。更新环境变量、登录或密钥后，重新启用账号。".into()
        }
        "entitlement_required" => "当前账号没有对应套餐的用量查询权限。".into(),
        "balance_required" => "DeepSeek 账户余额不足。".into(),
        "duplicate_profile" | "invalid_profile" => {
            "请选择有效且未被其他账号使用的 Codex 独立目录。".into()
        }
        "cache_stale" => "上次采样已过期，正在等待更新。".into(),
        other => format!("采集异常（{other}）。"),
    }
}
