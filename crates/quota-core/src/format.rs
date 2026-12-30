use chrono::{DateTime, Utc};

use crate::{luminance, Limit, Status, Theme, Unit, ValueMode};

pub fn percentage(limit: &Limit) -> Option<f64> {
    match limit {
        Limit::Ratio { remaining_percent } if remaining_percent.is_finite() => {
            Some(remaining_percent.clamp(0.0, 100.0))
        }
        Limit::Amount {
            remaining, total, ..
        } => {
            let remaining: f64 = remaining.parse().ok()?;
            let total: f64 = total.parse().ok()?;
            (remaining.is_finite() && total.is_finite() && total > 0.0)
                .then(|| (100.0 * remaining / total).clamp(0.0, 100.0))
        }
        _ => None,
    }
}

pub fn amount_text(amount: &str, unit: Unit) -> String {
    let (whole, fraction) = amount.split_once('.').unwrap_or((amount, ""));
    let mut value = String::new();
    let digits = whole.chars().count();
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (digits - index).is_multiple_of(3) {
            value.push(',');
        }
        value.push(digit);
    }
    if !fraction.is_empty() {
        value.push('.');
        value.push_str(fraction);
    }
    match unit {
        Unit::Usd => format!("${value}"),
        Unit::Cny => format!("¥{value}"),
        Unit::Token => format!("{value} tokens"),
        Unit::Request => format!("{value} 次"),
        Unit::Credit => format!("{value} credits"),
    }
}

pub fn remaining_text(limit: &Limit, mode: ValueMode) -> String {
    limit_text(limit, mode, false)
}

pub fn limit_text(limit: &Limit, mode: ValueMode, show_used: bool) -> String {
    let always_percent = matches!(
        limit,
        Limit::Ratio { .. }
            | Limit::Amount {
                unit: Unit::Credit,
                ..
            }
    );
    if mode == ValueMode::Percent || always_percent {
        if let Some(remaining) = percentage(limit) {
            let percent = if show_used {
                100.0 - remaining
            } else {
                remaining
            };
            let rounded = format!("{:.1}", (percent * 10.0).round() / 10.0);
            return format!("{}%", rounded.trim_end_matches(".0"));
        }
    }
    if always_percent {
        return "—".into();
    }
    match limit {
        Limit::Ratio { .. } => "—".into(),
        Limit::Amount {
            remaining,
            used,
            unit,
            ..
        } => amount_text(
            if show_used && mode == ValueMode::Absolute {
                used
            } else {
                remaining
            },
            *unit,
        ),
        Limit::Balance { remaining, unit } => amount_text(remaining, *unit),
    }
}

pub fn countdown(at: DateTime<Utc>, now: DateTime<Utc>) -> String {
    let remaining = at - now;
    if remaining <= chrono::TimeDelta::zero() {
        return "待刷新".into();
    }
    let minutes = remaining.num_minutes()
        + i64::from(remaining > chrono::TimeDelta::minutes(remaining.num_minutes()));
    let days = minutes / 1440;
    let hours = minutes / 60 % 24;
    let minutes = minutes % 60;
    if days > 0 {
        format!("{days}天 {hours}时")
    } else if hours > 0 {
        format!("{hours}时 {minutes}分")
    } else {
        format!("{minutes}分")
    }
}

pub fn status_text(status: Status) -> &'static str {
    match status {
        Status::Healthy => "正常",
        Status::StaleCache => "缓存",
        Status::RateLimited => "请求限流",
        Status::AuthExpired => "认证失效",
        Status::AdapterError => "采集失败",
    }
}

#[derive(Debug, PartialEq, Eq)]
pub struct ProviderMeta {
    pub name: String,
    pub glyph: String,
    pub color: &'static str,
}

pub fn provider_meta(id: &str) -> ProviderMeta {
    let (name, glyph, color) = match id {
        "opencode-go" => ("OpenCode Go", "OC", "#91a9ff"),
        "codex" => ("Codex", "CX", "#7ed9bc"),
        "claude-code" => ("Claude Code", "CL", "#D97757"),
        "opendesign" => ("OpenDesign", "OD", "#d1a4ff"),
        "antigravity" => ("Antigravity", "AG", "#a5b2ef"),
        "deepseek" => ("DeepSeek API", "DS", "#75c8f3"),
        "command-code" => ("Command Code", "CC", "#f1b371"),
        "openai-credits" => ("OpenAI API", "OA", "#10A37F"),
        "workbuddy" => ("WorkBuddy", "WB", "#0CC8A5"),
        "trae-ai" | "trae" => ("Trae", "TR", "#32F08C"),
        "trae-cn" => ("Trae CN", "TC", "#32F08C"),
        "harness" => ("自定义来源", "EX", "#a5aeca"),
        id => {
            return ProviderMeta {
                name: id.into(),
                glyph: id.chars().take(2).flat_map(char::to_uppercase).collect(),
                color: "#a5aeca",
            }
        }
    };
    ProviderMeta {
        name: name.into(),
        glyph: glyph.into(),
        color,
    }
}

#[derive(Clone, Copy, Debug)]
pub struct ThemePreset {
    pub name: &'static str,
    pub accent: &'static str,
    pub background: &'static str,
    pub surface: &'static str,
}

pub const THEME_PRESETS: [ThemePreset; 3] = [
    ThemePreset {
        name: "蓝紫",
        accent: "#7c9afc",
        background: "#10131c",
        surface: "#171b27",
    },
    ThemePreset {
        name: "松绿",
        accent: "#72ddbb",
        background: "#0e1817",
        surface: "#152320",
    },
    ThemePreset {
        name: "琥珀",
        accent: "#f0b178",
        background: "#191410",
        surface: "#251c16",
    },
];

pub fn wcag_contrast_ratio(first: &str, second: &str) -> Option<f64> {
    let first = luminance(first)?;
    let second = luminance(second)?;
    Some((first.max(second) + 0.05) / (first.min(second) + 0.05))
}

impl Theme {
    pub fn to_pretty_json(&self) -> Result<String, String> {
        self.validate()?;
        serde_json::to_string_pretty(self).map_err(|error| error.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeDelta;

    #[test]
    fn amount_and_ratio_follow_value_mode_and_keep_precision() {
        let mut limit = Limit::Amount {
            unit: Unit::Token,
            remaining: "1250.50".into(),
            used: "3749.50".into(),
            total: "5000".into(),
        };
        assert_eq!(remaining_text(&limit, ValueMode::Percent), "25%");
        assert_eq!(
            remaining_text(&limit, ValueMode::Absolute),
            "1,250.50 tokens"
        );
        if let Limit::Amount { total, .. } = &mut limit {
            *total = "0.0".into();
        }
        assert_eq!(percentage(&limit), None);
        assert_eq!(
            remaining_text(&limit, ValueMode::Percent),
            "1,250.50 tokens"
        );
        let balance = Limit::Balance {
            unit: Unit::Usd,
            remaining: "0.100000001".into(),
        };
        assert_eq!(remaining_text(&balance, ValueMode::Percent), "$0.100000001");
        let ratio = Limit::Ratio {
            remaining_percent: 53.46,
        };
        assert_eq!(remaining_text(&ratio, ValueMode::Absolute), "53.5%");
        assert_eq!(amount_text("24.60", Unit::Cny), "¥24.60");
    }

    #[test]
    fn credit_windows_show_percent_even_in_absolute_mode() {
        let mut limit = Limit::Amount {
            unit: Unit::Credit,
            remaining: "5000".into(),
            used: "0".into(),
            total: "5000".into(),
        };
        assert_eq!(remaining_text(&limit, ValueMode::Absolute), "100%");
        assert_eq!(limit_text(&limit, ValueMode::Absolute, true), "0%");
        if let Limit::Amount {
            remaining, used, ..
        } = &mut limit
        {
            *remaining = "1250".into();
            *used = "3750".into();
        }
        assert_eq!(remaining_text(&limit, ValueMode::Percent), "25%");
        assert_eq!(limit_text(&limit, ValueMode::Absolute, true), "75%");
        if let Limit::Amount { total, .. } = &mut limit {
            *total = "0".into();
        }
        assert_eq!(remaining_text(&limit, ValueMode::Absolute), "—");
        let balance = Limit::Balance {
            unit: Unit::Credit,
            remaining: "0".into(),
        };
        assert_eq!(remaining_text(&balance, ValueMode::Percent), "0 credits");
    }

    #[test]
    fn countdown_rounds_up_and_metadata_has_fallback() {
        let now = Utc::now();
        assert_eq!(countdown(now, now), "待刷新");
        assert_eq!(countdown(now + TimeDelta::nanoseconds(1), now), "1分");
        assert_eq!(countdown(now + TimeDelta::minutes(61), now), "1时 1分");
        assert_eq!(countdown(now + TimeDelta::hours(50), now), "2天 2时");
        assert_eq!(status_text(Status::RateLimited), "请求限流");
        assert_eq!(provider_meta("codex").glyph, "CX");
        assert_eq!(
            provider_meta("claude-code"),
            ProviderMeta {
                name: "Claude Code".into(),
                glyph: "CL".into(),
                color: "#D97757",
            }
        );
        assert_eq!(provider_meta("openai-credits"), ProviderMeta {
            name: "OpenAI API".into(),
            glyph: "OA".into(),
            color: "#10A37F",
        });
        assert_eq!(provider_meta("workbuddy"), ProviderMeta {
            name: "WorkBuddy".into(),
            glyph: "WB".into(),
            color: "#0CC8A5",
        });
        assert_eq!(provider_meta("trae-ai"), ProviderMeta {
            name: "Trae".into(),
            glyph: "TR".into(),
            color: "#32F08C",
        });
        assert_eq!(provider_meta("trae"), ProviderMeta {
            name: "Trae".into(),
            glyph: "TR".into(),
            color: "#32F08C",
        });
        assert_eq!(provider_meta("trae-cn"), ProviderMeta {
            name: "Trae CN".into(),
            glyph: "TC".into(),
            color: "#32F08C",
        });
        assert_eq!(provider_meta("other").glyph, "OT");
    }

    #[test]
    fn contrast_and_presets() {
        assert_eq!(wcag_contrast_ratio("#000000", "#ffffff"), Some(21.0));
        assert_eq!(wcag_contrast_ratio("#ffffff", "#000000"), Some(21.0));
        assert_eq!(wcag_contrast_ratio("#Fa0000", "#fa0000"), Some(1.0));
        assert_eq!(wcag_contrast_ratio("#abcd", "#aaaaaa"), None);
        for preset in THEME_PRESETS {
            let theme = Theme {
                accent: preset.accent.into(),
                background: preset.background.into(),
                surface: preset.surface.into(),
                ..Theme::default()
            };
            assert!(wcag_contrast_ratio(preset.accent, preset.surface).unwrap() >= 3.0);
            assert_eq!(
                Theme::from_json(&theme.to_pretty_json().unwrap()).unwrap(),
                theme
            );
        }
    }
}
