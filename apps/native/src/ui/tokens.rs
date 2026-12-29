use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Vec2};
use quota_core::{
    config::{StudioPreset, ThemeRotation},
    format::ThemePreset,
    luminance, Density, Theme,
};

const PAPER: ThemePreset = ThemePreset {
    name: "纸白（亮色）",
    background: "#F6F4EF",
    surface: "#FFFFFF",
    accent: "#0F7B6C",
};

pub const PRESETS: [(StudioPreset, ThemePreset); 5] = [
    (StudioPreset::Paper, PAPER),
    (StudioPreset::Graphite, ThemePreset {
        name: "石墨",
        background: "#13171F",
        surface: "#1D232F",
        accent: "#7FA8D9",
    }),
    (StudioPreset::Dusk, ThemePreset {
        name: "暮紫",
        background: "#191526",
        surface: "#241D36",
        accent: "#CCAEFF",
    }),
    (StudioPreset::Jade, ThemePreset {
        name: "青焰",
        background: "#0B1A16",
        surface: "#122922",
        accent: "#34D89A",
    }),
    (StudioPreset::HighContrast, ThemePreset {
        name: "高对比",
        background: "#000000",
        surface: "#0C0C0C",
        accent: "#3DE0CC",
    }),
];

pub fn preset_name(preset: StudioPreset) -> &'static str {
    use crate::i18n::text;
    match preset {
        StudioPreset::Paper => text("纸白", "Paper"),
        StudioPreset::Graphite => text("石墨", "Graphite"),
        StudioPreset::Dusk => text("暮紫", "Dusk"),
        StudioPreset::Jade => text("青焰", "Jade"),
        StudioPreset::HighContrast => text("高对比", "High contrast"),
        StudioPreset::Personal => text("自定义", "Custom"),
    }
}

pub fn preset_theme(choice: StudioPreset, theme: &Theme, rotation: &ThemeRotation) -> Theme {
    let mut theme = theme.clone();
    if let Some(colors) = rotation.colors.get(&choice) {
        theme.background.clone_from(&colors.background);
        theme.surface.clone_from(&colors.surface);
        theme.accent.clone_from(&colors.accent);
    } else if let Some((_, preset)) = PRESETS.iter().find(|(id, _)| *id == choice) {
        theme.background = preset.background.into();
        theme.surface = preset.surface.into();
        theme.accent = preset.accent.into();
    }
    theme
}

pub const INK: Color32 = rgb(0xECEEF2);
pub const INK_DIM: Color32 = rgb(0x9AA0AA);
pub const TRACK: Color32 = rgb(0x2A2D35);
pub const HEALTHY: Color32 = rgb(0x34C9AA);
pub const WARNING: Color32 = rgb(0xF2A33A);
pub const CRITICAL: Color32 = rgb(0xFF6166);

pub const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
}

fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let blend = |x: u8, y: u8| (f32::from(x) + (f32::from(y) - f32::from(x)) * t).round() as u8;
    Color32::from_rgb(
        blend(a.r(), b.r()),
        blend(a.g(), b.g()),
        blend(a.b(), b.b()),
    )
}

pub fn try_color(hex: &str) -> Option<Color32> {
    let hex = hex.trim().strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok().map(rgb)
}

pub fn color(hex: &str) -> Color32 {
    try_color(hex).unwrap_or(rgb(0x45C2B1))
}

pub fn migrate_stock_threshold(theme: &mut Theme) -> bool {
    let stock = default_theme();
    let legacy = Theme {
        background: "#F4F1EA".into(),
        surface: "#FBFAF6".into(),
        accent: "#0A7368".into(),
        low_threshold: 15,
        ..stock.clone()
    };
    if theme.low_threshold == 15
        && (*theme
            == (Theme {
                low_threshold: 15,
                ..stock
            })
            || *theme == legacy)
    {
        theme.low_threshold = 10;
        true
    } else {
        false
    }
}

pub fn default_theme() -> Theme {
    Theme {
        background: PAPER.background.into(),
        surface: PAPER.surface.into(),
        accent: PAPER.accent.into(),
        low_threshold: 10,
        ..Theme::default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PillTone {
    Normal,
    Warning,
    Critical,
}

#[derive(Clone, Copy)]
pub struct Palette {
    pub canvas: Color32,
    pub surface: Color32,
    pub raised: Color32,
    pub hover: Color32,
    pub sunken: Color32,
    pub row: Color32,
    pub line: Color32,
    pub strong: Color32,
    pub ink: Color32,
    pub secondary: Color32,
    pub tertiary: Color32,
    pub disabled: Color32,
    pub bar: Color32,
    pub track: Color32,
    pub accent: Color32,
    pub on_accent: Color32,
    pub accent_tint: Color32,
    pub warning: Color32,
    pub critical: Color32,
    pub live: Color32,
    pub demo: Color32,
    pub demo_tint: Color32,
    pub light: bool,
}

impl Palette {
    pub fn new(theme: &Theme) -> Self {
        let canvas = color(&theme.background);
        let surface = color(&theme.surface);
        let accent = color(&theme.accent);
        let light = luminance(&theme.background).is_some_and(|value| value >= 0.35);
        let high = theme.background.eq_ignore_ascii_case("#000000");
        let light_ink = rgb(0x1B1D1F);
        let dark_border_target = mix(Color32::WHITE, accent, 0.35);
        Self {
            canvas,
            surface,
            raised: if high {
                rgb(0x1C1C1C)
            } else if light {
                mix(canvas, light_ink, 0.04)
            } else {
                mix(surface, Color32::WHITE, 0.07)
            },
            hover: if high {
                rgb(0x1A1A1A)
            } else if light {
                mix(canvas, accent, 0.06)
            } else {
                mix(surface, accent, 0.10)
            },
            sunken: if high {
                Color32::BLACK
            } else if light {
                mix(canvas, light_ink, 0.065)
            } else {
                mix(canvas, Color32::BLACK, 0.28)
            },
            row: if high {
                rgb(0x5A5A5A)
            } else if light {
                mix(canvas, light_ink, 0.08)
            } else {
                mix(surface, Color32::WHITE, 0.08)
            },
            line: if high {
                rgb(0x5A5A5A)
            } else if light {
                mix(canvas, light_ink, 0.13)
            } else {
                mix(surface, dark_border_target, 0.16)
            },
            strong: if high {
                rgb(0xA0A0A0)
            } else if light {
                mix(canvas, light_ink, 0.23)
            } else {
                mix(surface, mix(Color32::WHITE, accent, 0.40), 0.28)
            },
            ink: if high {
                Color32::WHITE
            } else if light {
                light_ink
            } else {
                mix(INK, accent, 0.06)
            },
            secondary: if high {
                rgb(0xD0D0D0)
            } else if light {
                rgb(0x5D6168)
            } else {
                mix(INK_DIM, accent, 0.08)
            },
            tertiary: if high {
                rgb(0xA0A0A0)
            } else if light {
                rgb(0x6D7178)
            } else {
                mix(rgb(0x888E99), accent, 0.06)
            },
            disabled: if light { rgb(0x8A8E96) } else { rgb(0x666B75) },
            bar: if high {
                Color32::WHITE
            } else if light {
                mix(light_ink, accent, 0.25)
            } else {
                mix(rgb(0xDCE2EB), accent, 0.45)
            },
            track: if high {
                TRACK
            } else if light {
                mix(canvas, light_ink, 0.09)
            } else {
                mix(surface, Color32::WHITE, 0.11)
            },
            accent,
            on_accent: if luminance(&theme.accent).is_some_and(|v| v >= 0.20) {
                rgb(0x0E1513)
            } else {
                Color32::WHITE
            },
            accent_tint: if light {
                mix(surface, accent, 0.12)
            } else if high {
                mix(surface, accent, 0.22)
            } else {
                mix(surface, accent, 0.18)
            },
            warning: if light {
                rgb(0xB86B0E)
            } else if high {
                rgb(0xFFB000)
            } else {
                WARNING
            },
            critical: if light {
                rgb(0xD63F44)
            } else if high {
                rgb(0xFF5A47)
            } else {
                CRITICAL
            },
            live: if light || high {
                accent
            } else {
                mix(accent, Color32::WHITE, 0.06)
            },
            demo: if light { rgb(0x654BB8) } else { rgb(0xA99BFF) },
            demo_tint: if light { rgb(0xECE5F7) } else { rgb(0x26233A) },
            light,
        }
    }

    /// Subtle micro-pill foreground & background fill for credit-pool expiry / status tags.
    pub fn pill_colors(self, tone: PillTone) -> (Color32, Color32) {
        let tint_alpha = if self.light { 0.14 } else { 0.22 };
        match tone {
            PillTone::Normal => (self.secondary, self.sunken),
            PillTone::Warning => (self.warning, self.warning.gamma_multiply(tint_alpha)),
            PillTone::Critical => (self.critical, self.critical.gamma_multiply(tint_alpha)),
        }
    }

    /// WCAG-safe provider accent adapted for Light vs Dark surfaces (zero heap allocation).
    /// Bright brand greens such as Trae CN `#32F08C` (~1.46:1 on white) use rich readable
    /// jewel tones on Light surfaces and luminous variants on Dark surfaces.
    pub fn provider_accent(self, provider: &str) -> Color32 {
        match provider {
            "openai-credits" | "openai" => {
                if self.light {
                    rgb(0x0D8568)
                } else {
                    rgb(0x34D3A8)
                }
            }
            "workbuddy" | "workbuddy-ai" | "workbuddy-cn" => {
                if self.light {
                    rgb(0x0B8A73)
                } else {
                    rgb(0x2BDAB8)
                }
            }
            "trae" | "trae-ai" | "trae-ai-credits" | "trae-cn" | "trae-cn-credits" => {
                if self.light {
                    rgb(0x158A4E)
                } else {
                    rgb(0x3AE28B)
                }
            }
            "opencode-go" => {
                if self.light {
                    rgb(0x455EC9)
                } else {
                    rgb(0x91A9FF)
                }
            }
            "codex" => {
                if self.light {
                    rgb(0x157F64)
                } else {
                    rgb(0x7ED9BC)
                }
            }
            "opendesign" => {
                if self.light {
                    rgb(0x7B4CC2)
                } else {
                    rgb(0xD1A4FF)
                }
            }
            "antigravity" => {
                if self.light {
                    rgb(0x4D5EB8)
                } else {
                    rgb(0xA5B2EF)
                }
            }
            "deepseek" => {
                if self.light {
                    rgb(0x166FA3)
                } else {
                    rgb(0x75C8F3)
                }
            }
            "command-code" => {
                if self.light {
                    rgb(0xB36A1E)
                } else {
                    rgb(0xF1B371)
                }
            }
            _ => self.accent,
        }
    }
}

pub fn font(size: f32) -> FontId {
    FontId::proportional(size)
}

pub fn semibold(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Semibold".into()))
}

pub fn number(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name("Numbers".into()))
}

pub fn style(theme: &Theme) -> egui::Style {
    let p = Palette::new(theme);
    let mut style = egui::Style {
        animation_time: 0.0,
        visuals: if p.light {
            egui::Visuals::light()
        } else {
            egui::Visuals::dark()
        },
        ..Default::default()
    };
    let visuals = &mut style.visuals;
    visuals.override_text_color = Some(p.ink);
    visuals.panel_fill = p.canvas;
    visuals.window_fill = p.surface;
    visuals.extreme_bg_color = p.sunken;
    visuals.faint_bg_color = p.surface;
    visuals.selection.bg_fill = p.accent_tint;
    visuals.selection.stroke = Stroke::new(1.0_f32, p.accent);
    visuals.hyperlink_color = p.accent;
    visuals.warn_fg_color = p.warning;
    visuals.error_fg_color = p.critical;
    visuals.widgets.noninteractive.fg_stroke.color = p.secondary;
    for (widget, fill, line) in [
        (&mut visuals.widgets.noninteractive, p.surface, p.line),
        (&mut visuals.widgets.inactive, p.raised, p.strong),
        (&mut visuals.widgets.hovered, p.hover, p.secondary),
        (&mut visuals.widgets.active, p.accent_tint, p.accent),
        (&mut visuals.widgets.open, p.accent_tint, p.accent),
    ] {
        widget.bg_fill = fill;
        widget.weak_bg_fill = fill;
        widget.bg_stroke = Stroke::new(1.0_f32, line);
        widget.corner_radius = CornerRadius::same(5);
    }
    style.text_styles.insert(TextStyle::Heading, semibold(18.0));
    style.text_styles.insert(TextStyle::Body, font(13.0));
    style.text_styles.insert(TextStyle::Button, font(13.0));
    style.text_styles.insert(TextStyle::Small, font(12.0));
    style
        .text_styles
        .insert(TextStyle::Monospace, FontId::monospace(12.0));
    style.spacing.button_padding = Vec2::new(10.0, 5.0);
    style.spacing.interact_size.y = 28.0;
    style.spacing.item_spacing = Vec2::new(
        8.0,
        match theme.density {
            Density::Comfortable => 6.0,
            Density::Compact => 4.0,
        },
    );
    style
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pill_colors_and_provider_accents_adapt_to_light_and_dark_themes() {
        let light = Palette::new(&default_theme());
        assert!(light.light);
        assert_eq!(light.pill_colors(PillTone::Normal), (light.secondary, light.sunken));
        assert_eq!(
            light.pill_colors(PillTone::Warning),
            (light.warning, light.warning.gamma_multiply(0.14))
        );
        assert_eq!(
            light.pill_colors(PillTone::Critical),
            (light.critical, light.critical.gamma_multiply(0.14))
        );
        assert_eq!(light.provider_accent("openai-credits"), rgb(0x0D8568));
        assert_eq!(light.provider_accent("workbuddy"), rgb(0x0B8A73));
        assert_eq!(light.provider_accent("trae-cn"), rgb(0x158A4E));
        assert_eq!(light.provider_accent("trae-ai"), rgb(0x158A4E));
        assert_eq!(light.provider_accent("trae"), rgb(0x158A4E));
        assert_eq!(light.provider_accent("trae-ai-credits"), rgb(0x158A4E));

        let dark_theme = preset_theme(
            StudioPreset::Graphite,
            &default_theme(),
            &ThemeRotation::default(),
        );
        let dark = Palette::new(&dark_theme);
        assert!(!dark.light);
        assert_eq!(
            dark.pill_colors(PillTone::Warning),
            (dark.warning, dark.warning.gamma_multiply(0.22))
        );
        assert_eq!(
            dark.pill_colors(PillTone::Critical),
            (dark.critical, dark.critical.gamma_multiply(0.22))
        );
        assert_eq!(dark.provider_accent("openai-credits"), rgb(0x34D3A8));
        assert_eq!(dark.provider_accent("workbuddy"), rgb(0x2BDAB8));
        assert_eq!(dark.provider_accent("trae-cn"), rgb(0x3AE28B));
        assert_eq!(dark.provider_accent("trae-ai"), rgb(0x3AE28B));
        assert_eq!(dark.provider_accent("trae"), rgb(0x3AE28B));
        assert_eq!(dark.provider_accent("trae-ai-credits"), rgb(0x3AE28B));
    }
}
