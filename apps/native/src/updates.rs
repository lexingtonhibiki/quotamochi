use std::{fs::File, io::Read, path::Path};

use quota_adapters::releases::{repository, Release};
use quota_win::window::write_atomic;
use serde::{Deserialize, Serialize};

const FILE: &str = "native-release.json";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn release_repository() -> String {
    option_env!("AQD_RELEASE_REPOSITORY")
        .and_then(repository)
        .or_else(|| repository(env!("CARGO_PKG_REPOSITORY")))
        .expect("valid workspace GitHub repository")
}

#[derive(Clone, Copy, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub check_on_startup: bool,
}

impl Settings {
    pub fn load(directory: &Path) -> Self {
        let mut content = Vec::new();
        File::open(directory.join(FILE))
            .ok()
            .and_then(|file| file.take(2048).read_to_end(&mut content).ok())
            .and_then(|_| serde_json::from_slice::<Self>(&content).ok())
            .unwrap_or_default()
    }

    pub fn save(&self, directory: &Path) -> Result<(), &'static str> {
        write_atomic(&directory.join(FILE), |file| {
            serde_json::to_writer_pretty(file, self).map_err(std::io::Error::other)
        })
        .map_err(|_| crate::i18n::tr("无法保存更新设置。"))
    }
}

#[derive(Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    Checked(Release),
    Error(&'static str),
}

#[derive(Default)]
pub struct Updates {
    pub settings: Settings,
    pub status: Status,
}

impl Updates {
    pub fn load(directory: &Path) -> Self {
        Self {
            settings: Settings::load(directory),
            status: Status::Idle,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn legacy_repository_edits_do_not_override_build_settings() {
        let legacy = r#"{"repository":"","checkOnStartup":true}"#;
        let settings: Settings = serde_json::from_str(legacy).unwrap();
        assert!(settings.check_on_startup);
        assert_eq!(
            serde_json::to_string(&settings).unwrap(),
            r#"{"checkOnStartup":true}"#
        );
        assert!(!release_repository().is_empty());
    }
}
