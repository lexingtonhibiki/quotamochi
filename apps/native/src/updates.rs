use std::{fs::File, io::Read, path::Path};

use quota_adapters::releases::{repository, Release};
use quota_win::window::write_atomic;
use serde::{Deserialize, Serialize};

const FILE: &str = "native-release.json";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct Settings {
    pub repository: String,
    pub check_on_startup: bool,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            repository: option_env!("AQD_RELEASE_REPOSITORY")
                .or(Some("lexingtonhibiki/quotamochi"))
                .and_then(repository)
                .unwrap_or_default(),
            check_on_startup: false,
        }
    }
}

impl Settings {
    pub fn load(directory: &Path) -> Self {
        let mut content = Vec::new();
        File::open(directory.join(FILE))
            .ok()
            .and_then(|file| file.take(2048).read_to_end(&mut content).ok())
            .and_then(|_| serde_json::from_slice::<Self>(&content).ok())
            .and_then(|settings| settings.normalized().ok())
            .unwrap_or_default()
    }

    pub fn normalized(&self) -> Result<Self, &'static str> {
        let repo = if self.repository.trim().is_empty() {
            String::new()
        } else {
            repository(&self.repository).ok_or("请输入 GitHub 仓库名或 Releases 链接。")?
        };
        Ok(Self {
            check_on_startup: self.check_on_startup && !repo.is_empty(),
            repository: repo,
        })
    }

    pub fn save(&self, directory: &Path) -> Result<(), &'static str> {
        write_atomic(&directory.join(FILE), |file| {
            serde_json::to_writer_pretty(file, self).map_err(std::io::Error::other)
        })
        .map_err(|_| "无法保存更新设置。")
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
    pub draft: Settings,
    pub status: Status,
}

impl Updates {
    pub fn load(directory: &Path) -> Self {
        let settings = Settings::load(directory);
        Self {
            draft: settings.clone(),
            settings,
            status: Status::Idle,
        }
    }
}
