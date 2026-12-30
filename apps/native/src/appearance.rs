use std::{
    collections::{BTreeMap, HashSet},
    fs::File,
    io::{BufReader, ErrorKind, Read},
    path::{Component, Path, PathBuf},
};

use egui::{Color32, ColorImage};
use quota_core::config::{DEFAULT_POLL_SECONDS, DESKTOP_POLL_RANGE};
use quota_core::display::{ResolvedDisplayItem, WindowKey};
use quota_core::{Limit, Unit};
use quota_win::window::write_atomic;
use serde::{Deserialize, Serialize};

use crate::effects::{EffectPreset, QuotaColors};

pub const FILE: &str = "native-layout.json";
pub const WIDGET_MIN: (u32, u32) = (140, 44);
pub const WIDGET_MAX: (u32, u32) = (720, 640);
/// Logical diameter of the floating compact orb (`60px` ceramic/obsidian disc + `6px` transparent perimeter).
pub const WIDGET_BALL_SIZE: u32 = 72;
pub const WIDGET_CREDIT_ROW_HEIGHT: u32 = 22;
pub const WIDGET_CREDIT_OVERFLOW_HEIGHT: u32 = 14;
pub const MAX_WIDGET_CREDIT_POOLS: usize = 4;
const WIDGET_CREDIT_ONLY_CHROME: u32 = 22;
const WIDGET_TWO_COLUMNS: u32 = 224;
const WIDGET_BALANCE_MIN_WIDTH: u32 = 188;
const COLUMN_WIDTH: i32 = 84;
const JSON_LIMIT: usize = 32 * 1024;
const PNG_LIMIT: u64 = 8 * 1024 * 1024;

pub use quota_core::dashboard::DashboardComponent;

#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct Appearance {
    pub version: u8,
    pub dashboard: Vec<DashboardComponent>,
    pub dashboard_footer: bool,
    pub recent_usage: bool,
    pub burn_effect: bool,
    pub sample_interval_seconds: u64,
    #[serde(skip_serializing_if = "EffectPreset::is_default")]
    pub effects: EffectPreset,
    #[serde(skip_serializing_if = "QuotaColors::is_default")]
    pub quota_colors: QuotaColors,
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
            sample_interval_seconds: DEFAULT_POLL_SECONDS,
            effects: EffectPreset::default(),
            quota_colors: QuotaColors::default(),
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
    pub show_monthly: bool,
    pub scale: u8,
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub compact_ball: bool,
}

impl Default for WidgetOptions {
    fn default() -> Self {
        Self {
            width: WIDGET_TWO_COLUMNS,
            height: 88,
            opacity: 100,
            accounts: None,
            show_reset: true,
            show_balances: true,
            show_monthly: false,
            scale: 100,
            compact_ball: false,
        }
    }
}

impl WidgetOptions {
    pub fn scaled(&self, points: u32) -> u32 {
        (points * u32::from(self.scale) + 50) / 100
    }

    pub fn unscaled(&self, points: u32) -> u32 {
        let scale = u32::from(self.scale);
        (points * 100 + scale / 2) / scale
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct WidgetColumns {
    pub five_hours: bool,
    pub week: bool,
    pub month: bool,
    pub has_month: bool,
    monetary_balance: bool,
    pub has_rows: bool,
    pub grant: bool,
    pub credit_pools: u8,
}

impl Default for WidgetColumns {
    fn default() -> Self {
        Self {
            five_hours: true,
            week: true,
            month: false,
            has_month: false,
            monetary_balance: false,
            has_rows: true,
            grant: false,
            credit_pools: 0,
        }
    }
}

impl WidgetColumns {
    pub fn from_rows(rows: &[ResolvedDisplayItem<'_>], show_monthly: bool) -> Self {
        let has_rows = rows.iter().any(ResolvedDisplayItem::visible_in_widget);
        let present = |index: usize| {
            rows.iter()
                .any(|row| row.visible_in_widget() && row.windows[index].is_some())
        };
        let five_hours = present(0);
        let has_month = present(2);
        let month = has_month && show_monthly;
        let monetary_balance = rows.iter().any(|row| {
            row.visible_in_widget()
                && row.scalar.is_some_and(|meter| {
                    matches!(
                        meter.limit,
                        Limit::Balance { unit: Unit::Cny | Unit::Usd, .. }
                    )
                })
        });
        let week = present(1) || (!five_hours && !has_month && !monetary_balance);
        Self {
            five_hours,
            week,
            month,
            has_month,
            monetary_balance,
            has_rows,
            grant: false,
            credit_pools: 0,
        }
    }

    pub fn set_credit_pools(&mut self, count: usize) {
        self.credit_pools = count.min(u8::MAX as usize) as u8;
        self.grant = count > 0;
        if self.grant && !self.has_rows {
            self.week = false;
        }
    }

    pub fn visible_credit_pool_count(self) -> u8 {
        if self.credit_pools > 0 {
            self.credit_pools.min(MAX_WIDGET_CREDIT_POOLS as u8)
        } else if self.grant {
            1
        } else {
            0
        }
    }

    pub fn credit_pool_overflow(self) -> u8 {
        self.credit_pools.saturating_sub(MAX_WIDGET_CREDIT_POOLS as u8)
    }

    pub fn credit_only(self) -> bool {
        !self.has_rows && self.visible_credit_pool_count() > 0
    }

    pub fn iter(self) -> impl Iterator<Item = (usize, WindowKey)> {
        WindowKey::ALL
            .into_iter()
            .enumerate()
            .zip([self.five_hours, self.week, self.month])
            .filter_map(|(window, shown)| shown.then_some(window))
    }

    fn width_adjustment(self) -> i32 {
        let adjustment = (self.iter().count() as i32 - 2) * COLUMN_WIDTH;
        let minimum_width = if self.monetary_balance || self.visible_credit_pool_count() > 0 {
            WIDGET_BALANCE_MIN_WIDTH
        } else {
            WIDGET_MIN.0
        };
        adjustment.max(minimum_width as i32 - WIDGET_TWO_COLUMNS as i32)
    }

    pub fn min_width(self) -> u32 {
        WIDGET_TWO_COLUMNS.saturating_add_signed(self.width_adjustment())
    }

    pub fn sized(self, settings: &WidgetOptions) -> WidgetOptions {
        let mut options = settings.clone();
        if settings.compact_ball {
            let size = settings.scaled(WIDGET_BALL_SIZE);
            options.width = size;
            options.height = size;
            return options;
        }
        options.width = settings.scaled(
            settings
                .width
                .max(WIDGET_TWO_COLUMNS)
                .saturating_add_signed(self.width_adjustment())
                .min(WIDGET_MAX.0),
        );
        let height = if self.credit_only() {
            (WIDGET_CREDIT_ONLY_CHROME + self.grant_height()).min(WIDGET_MAX.1)
        } else {
            (settings.height + self.grant_height()).min(WIDGET_MAX.1)
        };
        options.height = settings.scaled(height);
        options
    }

    // The optional credit footer is added at presentation time, never persisted
    // into the user's chosen ledger height on every resize.
    pub fn grant_height(self) -> u32 {
        let visible = u32::from(self.visible_credit_pool_count());
        if visible == 0 {
            return 0;
        }
        let overflow = if self.credit_pool_overflow() > 0 {
            WIDGET_CREDIT_OVERFLOW_HEIGHT
        } else {
            0
        };
        visible * WIDGET_CREDIT_ROW_HEIGHT + overflow
    }

    pub fn saved_width(self, actual: u32) -> u32 {
        actual
            .saturating_add_signed(-self.width_adjustment())
            .clamp(WIDGET_TWO_COLUMNS, WIDGET_MAX.0)
    }

    pub fn saved_height(self, actual: u32, current: u32) -> u32 {
        if self.credit_only() {
            current.clamp(WIDGET_MIN.1, WIDGET_MAX.1)
        } else {
            actual
                .saturating_sub(self.grant_height())
                .clamp(WIDGET_MIN.1, WIDGET_MAX.1)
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
    pub fn validate(&self) -> Result<(), String> {
        self.effects.validate()?;
        if !DESKTOP_POLL_RANGE.contains(&self.sample_interval_seconds) {
            return Err(crate::i18n::text(
                "额度采样周期必须在 10–60 秒之间。",
                "The quota sampling interval must be between 10 and 60 seconds.",
            ).into());
        }
        if !(5..=99).contains(&self.quota_colors.watch_at) {
            return Err(crate::i18n::text(
                "关注阈值须在 5–99%。",
                "The watch threshold must be between 5% and 99%.",
            )
            .into());
        }
        if self.version != 1 {
            return Err(crate::i18n::tr("此布局版本不受支持。").into());
        }
        let components: HashSet<_> = self.dashboard.iter().collect();
        if components.is_empty() || components.len() != self.dashboard.len() {
            return Err(crate::i18n::tr("总览应含至少一个组件，组件不能重复。").into());
        }
        let widget = &self.widget;
        if !(WIDGET_MIN.0..=WIDGET_MAX.0).contains(&widget.width)
            || !(WIDGET_MIN.1..=WIDGET_MAX.1).contains(&widget.height)
            || !(35..=100).contains(&widget.opacity)
            || ![90, 100, 115].contains(&widget.scale)
        {
            return Err(crate::i18n::tr("悬浮窗尺寸或透明度超出范围。").into());
        }
        if let Some(ids) = &widget.accounts {
            let distinct: HashSet<_> = ids.iter().collect();
            if distinct.len() != ids.len() || ids.iter().any(|id| !quota_core::valid_id(id)) {
                return Err(crate::i18n::tr("悬浮窗账号 ID 无效或重复。").into());
            }
        }
        if self
            .account_colors
            .keys()
            .any(|id| !quota_core::valid_id(id))
        {
            return Err(crate::i18n::tr("账号颜色的 ID 无效。").into());
        }
        if let Some(bg) = &self.background {
            if bg.opacity > 35
                || !bg
                    .png
                    .extension()
                    .and_then(|v| v.to_str())
                    .is_some_and(|ext| ext.eq_ignore_ascii_case("png"))
            {
                return Err(crate::i18n::tr("请选择 PNG 背景图，图像浓度范围为 0–35%。").into());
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
            Err(_) => return Err(crate::i18n::tr("无法读取布局文件。").into()),
        };
        file.take(JSON_LIMIT as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| crate::i18n::tr("无法读取布局文件。").to_owned())?;
        if data.len() > JSON_LIMIT {
            return Err(crate::i18n::tr("布局文件超过 32 KiB。").into());
        }
        let json = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&data);
        let mut appearance: Self = serde_json::from_slice(json).map_err(|err| {
            crate::i18n::format!("布局 JSON 无效（{err}）。", "Invalid layout JSON ({err}).")
        })?;
        appearance.validate()?;
        if let Some(bg) = &mut appearance.background {
            if importing {
                let mut parts = bg.png.components();
                if !matches!(parts.next(), Some(Component::Normal(_)))
                    || parts.next().is_some()
                    || bg.png.to_string_lossy().contains(':')
                {
                    return Err(crate::i18n::tr("布局背景图需与 JSON 放在同一目录。").into());
                }
                bg.png = path.parent().unwrap_or(Path::new("")).join(&bg.png);
            }
            if !bg.png.is_absolute() {
                return Err(crate::i18n::tr("背景图路径无效。").into());
            }
        }
        Ok(appearance)
    }

    pub fn save(&self, profile_dir: &Path) -> Result<(), String> {
        self.validate()?;
        write_atomic(&profile_dir.join(FILE), |file| {
            serde_json::to_writer_pretty(file, self).map_err(std::io::Error::other)
        })
        .map_err(|_| crate::i18n::tr("无法保存布局设置。").into())
    }
}

pub fn decode_png(path: &Path) -> Result<ColorImage, String> {
    let invalid =
        || crate::i18n::tr("无法读取背景 PNG（文件需小于 8 MiB，且最多 200 万像素）。").to_owned();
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
    use quota_core::display::{resolve_display_items, DisplayConfig};

    #[test]
    fn appearance_contract_accepts_compact_favorites_and_rejects_invalid_layouts() {
        let layout: Appearance = serde_json::from_str(
            r#"{"version":1,"dashboard":["accounts"],"widget":{"accounts":["opencode-go-app"],"opacity":86}}"#,
        ).unwrap();
        assert!(layout.validate().is_ok());
        assert_eq!(layout.sample_interval_seconds, 60);
        assert!(layout.widget.includes("opencode-go-app"));
        assert!(!layout.widget.includes("opendesign-local"));
        let mut invalid = layout.clone();
        for seconds in [9, 61] {
            invalid.sample_interval_seconds = seconds;
            assert!(invalid.validate().is_err());
        }
        invalid.sample_interval_seconds = 10;
        assert!(invalid.validate().is_ok());
        invalid.dashboard.push(DashboardComponent::Accounts);
        assert!(invalid.validate().is_err());
        let mut invalid = layout;
        invalid.widget.opacity = 0;
        assert!(invalid.validate().is_err());
    }

    #[test]
    fn compact_ball_keeps_the_expanded_size_and_independent_month_setting() {
        let columns = WidgetColumns::default();
        let mut settings = WidgetOptions {
            width: 384,
            height: 112,
            show_monthly: true,
            scale: 115,
            ..WidgetOptions::default()
        };
        let expanded = columns.sized(&settings);
        settings.compact_ball = true;
        let ball = columns.sized(&settings);
        assert_eq!((ball.width, ball.height), (83, 83));
        assert!(ball.show_monthly);
        settings.compact_ball = false;
        assert_eq!(columns.sized(&settings), expanded);
    }

    #[test]
    fn grant_footer_only_grows_the_ledger_and_respects_maximum() {
        let mut widget = WidgetOptions::default();
        let mut columns = WidgetColumns::default();
        let base = columns.sized(&widget);
        columns.grant = true;
        assert_eq!(columns.sized(&widget).height, base.height + 22);
        columns.set_credit_pools(3);
        assert_eq!(columns.grant_height(), 66);
        assert_eq!(columns.sized(&widget).height, base.height + 66);
        columns.set_credit_pools(6);
        assert_eq!(columns.visible_credit_pool_count(), 4);
        assert_eq!(columns.credit_pool_overflow(), 2);
        assert_eq!(
            columns.grant_height(),
            4 * WIDGET_CREDIT_ROW_HEIGHT + WIDGET_CREDIT_OVERFLOW_HEIGHT
        );
        widget.height = WIDGET_MAX.1;
        assert_eq!(columns.sized(&widget).height, WIDGET_MAX.1);
        widget.compact_ball = true;
        assert_eq!(columns.sized(&widget).height, widget.scaled(WIDGET_BALL_SIZE));
    }

    #[test]
    fn zero_row_credit_only_clamps_height_tightly_and_preserves_saved_ledger_height() {
        let widget = WidgetOptions::default();
        let mut columns = WidgetColumns::from_rows(&[], false);
        assert!(!columns.has_rows);
        columns.set_credit_pools(1);
        assert!(columns.credit_only());
        assert!(!columns.week);
        assert_eq!(columns.sized(&widget).height, 44);
        assert_eq!(columns.saved_height(44, widget.height), widget.height);

        columns.set_credit_pools(2);
        assert_eq!(columns.sized(&widget).height, 66);

        columns.set_credit_pools(3);
        assert_eq!(columns.sized(&widget).height, 88);

        columns.set_credit_pools(5);
        assert_eq!(columns.sized(&widget).height, 22 + 4 * 22 + 14);
    }

    #[test]
    fn tall_expanded_widget_heights_up_to_640_validate_and_clamp_cleanly() {
        assert_eq!(WIDGET_MAX.1, 640);
        let mut appearance = Appearance::default();
        appearance.widget.height = 520;
        assert!(appearance.validate().is_ok());

        let mut columns = WidgetColumns::default();
        columns.set_credit_pools(3);
        assert_eq!(columns.sized(&appearance.widget).height, 520 + 66);

        appearance.widget.height = WIDGET_MAX.1;
        assert!(appearance.validate().is_ok());
        assert_eq!(columns.sized(&appearance.widget).height, WIDGET_MAX.1);

        appearance.widget.height = WIDGET_MAX.1 + 1;
        assert!(appearance.validate().is_err());
    }

    #[test]
    fn hud_collapses_weeks_only_and_adds_month_only_when_available() {
        let mut accounts = quota_core::Batch::demo_at(chrono::Utc::now()).accounts;
        let settings = WidgetOptions::default();
        let columns = |accounts: &[quota_core::QuotaSnapshot], monthly| {
            let mut selection = DisplayConfig::default();
            let catalog = quota_adapters::display::catalog(accounts, &selection);
            selection.reconcile(&catalog);
            let rows = resolve_display_items(accounts, &catalog, &selection);
            WidgetColumns::from_rows(&rows, monthly)
        };
        assert_eq!(columns(&accounts, false).sized(&settings).width, 224);
        assert_eq!(columns(&accounts, true).sized(&settings).width, 308);
        let mut money = accounts.clone();
        for account in &mut money {
            account.meters.retain(|meter| matches!(meter.limit, Limit::Balance { .. }));
        }
        let balances = columns(&money, false);
        assert_eq!(balances.iter().count(), 0);
        assert_eq!(balances.sized(&settings).width, WIDGET_BALANCE_MIN_WIDTH);
        assert_eq!(balances.saved_width(WIDGET_BALANCE_MIN_WIDTH), settings.width);
        let mut monthly_accounts = accounts.clone();
        for account in &mut monthly_accounts {
            account.meters.retain(|meter| meter.id == "1m");
        }
        let collapsed_month = columns(&monthly_accounts, false);
        assert!(collapsed_month.has_month);
        assert_eq!(collapsed_month.iter().count(), 0);
        assert_eq!(collapsed_month.min_width(), WIDGET_MIN.0);
        assert_eq!(collapsed_month.sized(&settings).width, WIDGET_MIN.0);
        assert_eq!(collapsed_month.saved_width(WIDGET_MIN.0), settings.width);
        assert_eq!(
            columns(&monthly_accounts, true).iter().collect::<Vec<_>>(),
            [(2, WindowKey::Month)]
        );
        for account in &mut accounts {
            account.meters.retain(|meter| meter.id == "1w");
        }
        let weekly = columns(&accounts, true);
        assert_eq!(weekly.iter().collect::<Vec<_>>(), [(1, WindowKey::Week)]);
        assert!(!weekly.has_month);
        assert_eq!(weekly.sized(&settings).width, 140);
        assert_eq!(weekly.saved_width(140), settings.width);
    }
}
