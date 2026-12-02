use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    io::{BufReader, ErrorKind, Read},
    path::{Component, Path, PathBuf},
};

use egui::{Color32, ColorImage};
use quota_win::window::write_atomic;
use serde::{Deserialize, Serialize};

pub const FILE: &str = "native-layout.json";
pub const WIDGET_MIN: (u32, u32) = (340, 66);
pub const WIDGET_MAX: (u32, u32) = (720, 360);
const JSON_LIMIT: usize = 32 * 1024;
const PNG_LIMIT: u64 = 8 * 1024 * 1024;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum DashboardComponent {
    Focus,
    Accounts,
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Appearance {
    pub version: u8,
    pub dashboard: Vec<DashboardComponent>,
    pub dashboard_footer: bool,
    pub recent_usage: bool,
    pub burn_effect: bool,
    pub show_monthly: bool,
    pub account_colors: BTreeMap<String, [u8; 3]>,
    pub widget: WidgetOptions,
    pub background: Option<Background>,
}

impl Default for Appearance {
    fn default() -> Self {
        Self {
            version: 1,
            dashboard: vec![DashboardComponent::Focus, DashboardComponent::Accounts],
            dashboard_footer: true,
            recent_usage: true,
            burn_effect: true,
            show_monthly: true,
            account_colors: BTreeMap::new(),
            widget: WidgetOptions::default(),
            background: None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct WidgetOptions {
    pub width: u32,
    pub height: u32,
    pub opacity: u8,
    pub accounts: Option<Vec<String>>,
    pub show_reset: bool,
    pub show_balances: bool,
}

impl Default for WidgetOptions {
    fn default() -> Self {
        Self {
            width: 428,
            height: 195,
            opacity: 100,
            accounts: None,
            show_reset: true,
            show_balances: true,
        }
    }
}

#[cfg(test)]
impl WidgetOptions {
    pub fn includes(&self, id: &str) -> bool {
        self.accounts
            .as_ref()
            .is_none_or(|ids| ids.iter().any(|item| item == id))
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Background {
    pub png: PathBuf,
    pub opacity: u8,
}

impl Appearance {
    pub fn window_count(&self) -> usize {
        2 + usize::from(self.show_monthly)
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err("此布局版本不受支持。".into());
        }
        let components: HashSet<_> = self.dashboard.iter().collect();
        if components.is_empty() || components.len() != self.dashboard.len() {
            return Err("总览应含至少一个组件，组件不能重复。".into());
        }
        let widget = &self.widget;
        if !(WIDGET_MIN.0..=WIDGET_MAX.0).contains(&widget.width)
            || !(WIDGET_MIN.1..=WIDGET_MAX.1).contains(&widget.height)
            || !(35..=100).contains(&widget.opacity)
        {
            return Err("悬浮窗尺寸或透明度超出范围。".into());
        }
        if let Some(ids) = &widget.accounts {
            let distinct: HashSet<_> = ids.iter().collect();
            if distinct.len() != ids.len() || ids.iter().any(|id| !quota_core::valid_id(id)) {
                return Err("悬浮窗账号 ID 无效或重复。".into());
            }
        }
        if self
            .account_colors
            .keys()
            .any(|id| !quota_core::valid_id(id))
        {
            return Err("账号颜色的 ID 无效。".into());
        }
        if let Some(bg) = &self.background {
            if bg.opacity > 35
                || !bg
                    .png
                    .extension()
                    .and_then(|v| v.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
            {
                return Err("请选择 PNG 背景图，图像浓度范围为 0–35%。".into());
            }
        }
        Ok(())
    }

    pub fn read(path: &Path, importing: bool) -> Result<Self, String> {
        let mut data = Vec::new();
        let file = match File::open(path) {
            Ok(file) => file,
            Err(err) if !importing && err.kind() == ErrorKind::NotFound => {
                return Ok(Self::default())
            }
            Err(_) => return Err("无法读取布局文件。".into()),
        };
        file.take(JSON_LIMIT as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| "无法读取布局文件。".to_owned())?;
        if data.len() > JSON_LIMIT {
            return Err("布局文件超过 32 KiB。".into());
        }
        let json = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&data);
        let mut appearance: Self =
            serde_json::from_slice(json).map_err(|err| format!("布局 JSON 无效（{err}）。"))?;
        appearance.validate()?;
        if let Some(bg) = &mut appearance.background {
            if importing {
                let mut parts = bg.png.components();
                if !matches!(parts.next(), Some(Component::Normal(_)))
                    || parts.next().is_some()
                    || bg.png.to_string_lossy().contains(':')
                {
                    return Err("布局背景图需与 JSON 放在同一目录。".into());
                }
                bg.png = path.parent().unwrap_or(Path::new("")).join(&bg.png);
            }
            if !bg.png.is_absolute() {
                return Err("背景图路径无效。".into());
            }
        }
        Ok(appearance)
    }

    pub fn save(&self, profile_dir: &Path) -> Result<(), String> {
        self.validate()?;
        write_atomic(&profile_dir.join(FILE), |file| {
            serde_json::to_writer_pretty(file, self).map_err(std::io::Error::other)
        })
        .map_err(|_| "无法保存布局设置。".into())
    }
}

pub fn decode_png(path: &Path) -> Result<ColorImage, String> {
    let invalid = || "无法读取背景 PNG（文件需小于 8 MiB，且最多 200 万像素）。".to_owned();
    let meta = std::fs::symlink_metadata(path).map_err(|_| invalid())?;
    if !meta.is_file() || meta.len() > PNG_LIMIT {
        return Err(invalid());
    }
    let file = File::open(path).map_err(|_| invalid())?;
    let mut decoder = png::Decoder::new(BufReader::new(file));
    decoder.set_limits(png::Limits {
        bytes: 16 * 1024 * 1024,
    });
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().map_err(|_| invalid())?;
    let size = [reader.info().width as usize, reader.info().height as usize];
    if size[0].saturating_mul(size[1]) > 2_000_000 || size.iter().any(|d| *d > 2048) {
        return Err(invalid());
    }
    let mut buf = vec![0; reader.output_buffer_size().ok_or_else(invalid)?];
    let result = reader.next_frame(&mut buf).map_err(|_| invalid())?;
    let raw = &buf[..result.buffer_size()];
    let pixels = match result.color_type {
        png::ColorType::Rgba => return Ok(ColorImage::from_rgba_unmultiplied(size, raw)),
        png::ColorType::Rgb => return Ok(ColorImage::from_rgb(size, raw)),
        png::ColorType::Grayscale => raw.iter().map(|&v| Color32::from_gray(v)).collect(),
        png::ColorType::GrayscaleAlpha => raw
            .chunks_exact(2)
            .map(|rgba| Color32::from_rgba_unmultiplied(rgba[0], rgba[0], rgba[0], rgba[1]))
            .collect(),
        png::ColorType::Indexed => return Err(invalid()),
    };
    Ok(ColorImage { size, pixels })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn appearance_contract_accepts_compact_favorites_and_rejects_invalid_layouts() {
        let layout: Appearance = serde_json::from_str(
            r#"{"version":1,"dashboard":["accounts"],"widget":{"accounts":["opencode-go-app"],"opacity":86}}"#,
        ).unwrap();
        assert!(layout.validate().is_ok());
        assert!(layout.widget.includes("opencode-go-app"));
        assert!(!layout.widget.includes("opendesign-local"));
        let mut invalid = layout.clone();
        invalid.dashboard.push(DashboardComponent::Accounts);
        assert!(invalid.validate().is_err());
        let mut invalid = layout;
        invalid.widget.opacity = 0;
        assert!(invalid.validate().is_err());
    }
}
