use egui::{Color32, CornerRadius, FontFamily, FontId, Stroke, TextStyle, Vec2};
use quota_core::{format::ThemePreset, luminance, Density, Theme};

const PAPER: ThemePreset = ThemePreset {
    name: "纸白（亮色）",
    background: "#F4F1EA",
    surface: "#FBFAF6",
    accent: "#0A7368",
};

pub const PRESETS: [ThemePreset; 3] = [
    PAPER,
    ThemePreset {
        name: "石墨",
        background: "#131211",
        surface: "#1A1917",
        accent: "#45C2B1",
    },
    ThemePreset {
        name: "高对比",
        background: "#000000",
        surface: "#0C0C0C",
        accent: "#3DE0CC",
    },
];

pub const INK: Color32 = rgb(0xEDE9E1);
pub const INK_DIM: Color32 = rgb(0xA8A298);
pub const HAIRLINE: Color32 = rgb(0x232220);
pub const BORDER: Color32 = rgb(0x2A2825);
pub const TRACK: Color32 = rgb(0x2C2A26);
pub const HEALTHY: Color32 = rgb(0x7BC67E);
pub const WARNING: Color32 = rgb(0xF0A23B);
pub const CRITICAL: Color32 = rgb(0xF0604D);

pub const fn rgb(hex: u32) -> Color32 {
    Color32::from_rgb((hex >> 16) as u8, (hex >> 8) as u8, hex as u8)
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
    if theme.low_threshold == 15
        && *theme
            == (Theme {
                low_threshold: 15,
                ..stock
            })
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
        Self {
            canvas,
            surface,
            raised: if light { rgb(0xECE8DF) } else { rgb(0x22211E) },
            hover: if light { rgb(0xEFEBE3) } else { rgb(0x1C1B19) },
            sunken: if light { rgb(0xEAE5DB) } else { rgb(0x0E0D0C) },
            row: if high {
                rgb(0x5A5A5A)
            } else if light {
                rgb(0xE5E0D5)
            } else {
                HAIRLINE
            },
            line: if high {
                rgb(0x5A5A5A)
            } else if light {
                rgb(0xDDD8CD)
            } else {
                BORDER
            },
            strong: if high {
                rgb(0xA0A0A0)
            } else if light {
                rgb(0xC9C3B6)
            } else {
                rgb(0x3A3733)
            },
            ink: if high {
                Color32::WHITE
            } else if light {
                rgb(0x1E1C19)
            } else {
                INK
            },
            secondary: if high {
                rgb(0xD0D0D0)
            } else if light {
                rgb(0x5C574F)
            } else {
                INK_DIM
            },
            tertiary: if high {
                rgb(0xA0A0A0)
            } else if light {
                rgb(0x6B655B)
            } else {
                rgb(0x827C72)
            },
            disabled: if light { rgb(0x8E887E) } else { rgb(0x6F6A62) },
            bar: if high {
                Color32::WHITE
            } else if light {
                rgb(0x2B2925)
            } else {
                rgb(0xD8D2C6)
            },
            track: if light { rgb(0xE2DDD3) } else { TRACK },
            accent,
            on_accent: if luminance(&theme.accent).is_some_and(|v| v >= 0.20) {
                rgb(0x0E1513)
            } else {
                Color32::WHITE
            },
            accent_tint: if light { rgb(0xDCEBE1) } else { rgb(0x1D302C) },
            warning: if light {
                rgb(0x965600)
            } else if high {
                rgb(0xFFB000)
            } else {
                WARNING
            },
            critical: if light {
                rgb(0xB42F23)
            } else if high {
                rgb(0xFF5A47)
            } else {
                CRITICAL
            },
            live: if light { rgb(0x31733D) } else { HEALTHY },
            demo: if light { rgb(0x654BB8) } else { rgb(0xA99BFF) },
            demo_tint: if light { rgb(0xECE5F7) } else { rgb(0x26233A) },
            light,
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
        widget.corner_radius = CornerRadius::same(4);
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
