use std::{fs::File, io::Read, path::Path};

use quota_win::window::write_atomic;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ParticleStyle {
    #[default]
    Sparks,
    Embers,
    Pixels,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EffectPreset {
    pub version: u8,
    pub intensity: u8,
    pub sensitivity: u16,
    pub particles: u8,
    pub trail_millis: u16,
    pub spread: u16,
    pub gravity: u16,
    pub style: ParticleStyle,
    pub colors: [[u8; 3]; 3],
}

impl Default for EffectPreset {
    fn default() -> Self {
        Self {
            version: 1,
            intensity: 100,
            sensitivity: 100,
            particles: 24,
            trail_millis: 680,
            spread: 100,
            gravity: 100,
            style: ParticleStyle::Sparks,
            colors: Self::WARM_COLORS,
        }
    }
}

impl EffectPreset {
    pub const MAX_INTENSITY: u8 = 150;
    pub const WARM_COLORS: [[u8; 3]; 3] = [[245, 181, 68], [255, 122, 47], [255, 59, 48]];

    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn validate(&self) -> Result<(), String> {
        if self.version != 1 {
            return Err(crate::i18n::text(
                "此特效预设版本不受支持。",
                "Unsupported effect preset version.",
            )
            .into());
        }
        // Legacy imports still accept overdrive and the original sensitivity floor.
        if self.intensity > Self::MAX_INTENSITY
            || !(25..=300).contains(&self.sensitivity)
            || self.particles > 24
            || !(150..=1200).contains(&self.trail_millis)
            || !(30..=160).contains(&self.spread)
            || self.gravity > 180
        {
            return Err(crate::i18n::text(
                "特效参数超出允许范围。",
                "One or more effect settings are out of range.",
            )
            .into());
        }
        Ok(())
    }

    pub fn read(path: &Path) -> Result<Self, String> {
        const LIMIT: usize = 8192;
        let read_error = || {
            crate::i18n::text("无法读取特效预设。", "Could not read the effect preset.").to_owned()
        };
        let mut data = Vec::new();
        File::open(path)
            .map_err(|_| read_error())?
            .take(LIMIT as u64 + 1)
            .read_to_end(&mut data)
            .map_err(|_| read_error())?;
        if data.len() > LIMIT {
            return Err(crate::i18n::text(
                "特效预设超过 8 KiB。",
                "Effect presets must be 8 KiB or smaller.",
            )
            .into());
        }
        let bytes = data.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&data);
        let preset: Self = serde_json::from_slice(bytes).map_err(|error| {
            format!(
                "{} {error}",
                crate::i18n::text("特效 JSON 无效。", "Invalid effect JSON.")
            )
        })?;
        preset.validate()?;
        Ok(preset)
    }

    pub fn write(&self, path: &Path) -> Result<(), String> {
        self.validate()?;
        write_atomic(path, |file| {
            serde_json::to_writer_pretty(file, self).map_err(std::io::Error::other)
        })
        .map_err(|_| {
            crate::i18n::text("无法导出特效预设。", "Could not export the effect preset.")
                .to_owned()
        })
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QuotaColors {
    pub watch_at: u8,
    pub healthy: [u8; 3],
    pub watch: [u8; 3],
    pub urgent: [u8; 3],
}

impl Default for QuotaColors {
    fn default() -> Self {
        Self {
            watch_at: 30,
            healthy: [18, 113, 99],
            watch: [167, 91, 8],
            urgent: [183, 49, 45],
        }
    }
}

impl QuotaColors {
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }

    pub fn color(&self, remaining: f64, urgent_at: u8) -> [u8; 3] {
        if remaining <= f64::from(urgent_at) {
            self.urgent
        } else if remaining <= f64::from(self.watch_at) {
            self.watch
        } else {
            self.healthy
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preset_rejects_unknown_fields_and_bounds_particle_work() {
        let original = EffectPreset::default();
        let mut json = serde_json::to_value(&original).unwrap();
        assert_eq!(
            serde_json::from_value::<EffectPreset>(json.clone()).unwrap(),
            original
        );
        json["particles"] = 25.into();
        assert!(serde_json::from_value::<EffectPreset>(json.clone())
            .unwrap()
            .validate()
            .is_err());
        json["particles"] = 24.into();
        json["gravity"] = 181.into();
        assert!(serde_json::from_value::<EffectPreset>(json.clone())
            .unwrap()
            .validate()
            .is_err());
        json["script"] = "test".into();
        assert!(serde_json::from_value::<EffectPreset>(json).is_err());
    }

    #[test]
    fn remaining_quota_bands_include_their_thresholds() {
        let colors = QuotaColors::default();
        assert_eq!(colors.color(10.0, 10), colors.urgent);
        assert_eq!(colors.color(30.0, 10), colors.watch);
        assert_eq!(colors.color(30.01, 10), colors.healthy);
    }
}
