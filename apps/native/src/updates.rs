use std::{
    fs::File,
    io::Read,
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};

use quota_adapters::releases::{repository, CheckError, DownloadError, Release};
use quota_core::config::Language;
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

pub fn clone_release(release: &Release) -> Release {
    Release {
        tag: release.tag.clone(),
        url: release.url.clone(),
        update_available: release.update_available,
    }
}

pub fn relaunch_arg(main_window_open: bool) -> &'static str {
    if main_window_open {
        "/RELAUNCH=dashboard"
    } else {
        "/RELAUNCH=widget"
    }
}

pub fn installer_args(main_window_open: bool) -> [&'static str; 2] {
    ["/UPDATE", relaunch_arg(main_window_open)]
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum UpdateError {
    Check(CheckError),
    Download(DownloadError),
    SaveSettings,
    StartCheck,
    Busy,
    NoAvailableUpdate,
}

impl UpdateError {
    pub fn message(self, lang: Language) -> &'static str {
        match self {
            Self::Check(err) => err.message_lang(lang),
            Self::Download(err) => err.message_lang(lang),
            Self::SaveSettings => crate::i18n::tr_lang("无法保存更新设置。", lang),
            Self::StartCheck => crate::i18n::tr_lang("无法启动版本检查。", lang),
            Self::Busy => crate::i18n::tr_lang("正在检查或下载更新，请稍候。", lang),
            Self::NoAvailableUpdate => {
                crate::i18n::tr_lang("当前没有可下载的新版本，请先检查更新。", lang)
            }
        }
    }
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

    pub fn save(&self, directory: &Path) -> Result<(), UpdateError> {
        write_atomic(&directory.join(FILE), |file| {
            serde_json::to_writer_pretty(file, self).map_err(std::io::Error::other)
        })
        .map_err(|_| UpdateError::SaveSettings)
    }
}

#[derive(Debug, Default)]
pub enum Status {
    #[default]
    Idle,
    Checking,
    Checked(Release),
    Downloading {
        release: Release,
        downloaded: u64,
        total: Option<u64>,
    },
    Verifying(Release),
    Ready {
        release: Release,
        installer: PathBuf,
    },
    Installing(Release),
    Error {
        release: Option<Release>,
        error: UpdateError,
    },
}

impl Status {
    pub fn release(&self) -> Option<&Release> {
        match self {
            Self::Checked(release)
            | Self::Downloading { release, .. }
            | Self::Verifying(release)
            | Self::Ready { release, .. }
            | Self::Installing(release) => Some(release),
            Self::Error { release, .. } => release.as_ref(),
            Self::Idle | Self::Checking => None,
        }
    }

    pub fn available_release(&self) -> Option<&Release> {
        self.release().filter(|release| release.update_available)
    }

    pub fn is_busy(&self) -> bool {
        matches!(
            self,
            Self::Checking
                | Self::Downloading { .. }
                | Self::Verifying(_)
                | Self::Installing(_)
        )
    }

    pub fn state_label(&self) -> &'static str {
        match self {
            Self::Idle => "idle",
            Self::Checking => "checking",
            Self::Checked(release) if release.update_available => "available",
            Self::Checked(_) => "current",
            Self::Downloading { .. } => "downloading",
            Self::Verifying(_) => "verifying",
            Self::Ready { .. } => "ready",
            Self::Installing(_) => "installing",
            Self::Error { .. } => "error",
        }
    }
}

#[derive(Default)]
pub struct Updates {
    pub settings: Settings,
    pub status: Status,
    pub generation: u64,
    pub cancel: Option<Arc<AtomicBool>>,
}

impl Updates {
    pub fn load(directory: &Path) -> Self {
        Self {
            settings: Settings::load(directory),
            status: Status::Idle,
            generation: 0,
            cancel: None,
        }
    }

    pub fn ready_installer(&self) -> Option<(Release, PathBuf)> {
        match &self.status {
            Status::Ready { release, installer } if installer.is_file() => {
                Some((clone_release(release), installer.clone()))
            }
            _ => None,
        }
    }

    pub fn begin_download(&mut self) -> Result<(u64, Release, Arc<AtomicBool>), UpdateError> {
        if self.status.is_busy() {
            return Err(UpdateError::Busy);
        }
        let release = match &self.status {
            Status::Checked(release) if release.update_available => clone_release(release),
            Status::Error {
                release: Some(release),
                ..
            } if release.update_available => clone_release(release),
            Status::Ready { release, .. } if release.update_available => clone_release(release),
            _ => return Err(UpdateError::NoAvailableUpdate),
        };
        if let Some(previous) = self.cancel.take() {
            previous.store(true, Ordering::Relaxed);
        }
        self.generation = self.generation.wrapping_add(1);
        let cancel = Arc::new(AtomicBool::new(false));
        self.cancel = Some(Arc::clone(&cancel));
        self.status = Status::Downloading {
            release: clone_release(&release),
            downloaded: 0,
            total: None,
        };
        Ok((self.generation, release, cancel))
    }

    pub fn apply_progress(&mut self, generation: u64, downloaded: u64, total: Option<u64>) -> bool {
        if generation != self.generation {
            return false;
        }
        if let Status::Downloading {
            downloaded: current,
            total: current_total,
            ..
        } = &mut self.status
        {
            *current = downloaded;
            *current_total = total;
            return true;
        }
        false
    }

    pub fn mark_verifying(&mut self, generation: u64) -> bool {
        if generation != self.generation {
            return false;
        }
        if let Status::Downloading { release, .. } = &self.status {
            self.status = Status::Verifying(clone_release(release));
            return true;
        }
        false
    }

    pub fn cancel_download(&mut self) -> bool {
        if let Some(flag) = self.cancel.take() {
            flag.store(true, Ordering::Relaxed);
        }
        self.generation = self.generation.wrapping_add(1);
        let restored = match &self.status {
            Status::Downloading { release, .. } | Status::Verifying(release) => {
                Some(clone_release(release))
            }
            _ => None,
        };
        if let Some(release) = restored {
            self.status = Status::Checked(release);
            return true;
        }
        false
    }

    pub fn finish_download_ok(
        &mut self,
        generation: u64,
        installer: PathBuf,
    ) -> Option<(Release, PathBuf)> {
        if generation != self.generation {
            return None;
        }
        self.cancel = None;
        let release = match &self.status {
            Status::Downloading { release, .. } | Status::Verifying(release) => {
                clone_release(release)
            }
            _ => return None,
        };
        self.status = Status::Ready {
            release: clone_release(&release),
            installer: installer.clone(),
        };
        Some((release, installer))
    }

    pub fn finish_download_err(&mut self, generation: u64, err: DownloadError) -> bool {
        if generation != self.generation {
            return false;
        }
        self.cancel = None;
        let release = self.status.release().map(clone_release);
        if err == DownloadError::Cancelled {
            self.status = match release {
                Some(release) => Status::Checked(release),
                None => Status::Idle,
            };
        } else {
            self.status = Status::Error {
                release,
                error: UpdateError::Download(err),
            };
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_release() -> Release {
        Release {
            tag: "v1.4.1".into(),
            url: "https://github.com/example/QuotaMochi/releases/tag/v1.4.1".into(),
            update_available: true,
        }
    }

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

    #[test]
    fn download_cancel_restores_checked_and_sets_cancel_flag() {
        let mut updates = Updates {
            status: Status::Checked(sample_release()),
            ..Updates::default()
        };
        let (gen, release, cancel) = updates.begin_download().unwrap();
        assert_eq!(gen, 1);
        assert_eq!(release.tag, "v1.4.1");
        assert!(!cancel.load(Ordering::Relaxed));
        assert!(updates.apply_progress(gen, 512_000, Some(2_048_000)));
        assert_eq!(updates.status.state_label(), "downloading");
        assert!(updates.mark_verifying(gen));
        assert_eq!(updates.status.state_label(), "verifying");

        assert!(updates.cancel_download());
        assert!(cancel.load(Ordering::Relaxed));
        assert_eq!(updates.generation, 2);
        assert_eq!(updates.status.state_label(), "available");
        assert!(matches!(
            &updates.status,
            Status::Checked(r) if r.tag == "v1.4.1" && r.update_available
        ));
        // Stale events from cancelled generation are ignored cleanly.
        assert!(!updates.apply_progress(gen, 1_000_000, Some(2_048_000)));
        assert!(updates
            .finish_download_ok(gen, PathBuf::from(r"C:\Temp\setup.exe"))
            .is_none());
    }

    #[test]
    fn error_preserves_release_for_retry_and_ready_builds_install_args() {
        let mut updates = Updates {
            status: Status::Checked(sample_release()),
            ..Updates::default()
        };
        let (gen1, _, _) = updates.begin_download().unwrap();
        assert!(updates.finish_download_err(gen1, DownloadError::Network));
        assert_eq!(updates.status.state_label(), "error");
        assert_eq!(
            updates.status.available_release().map(|r| r.tag.as_str()),
            Some("v1.4.1")
        );

        // Retry directly from Error without re-checking release.
        let (gen2, retry_rel, _) = updates.begin_download().unwrap();
        assert_eq!(gen2, 2);
        assert_eq!(retry_rel.tag, "v1.4.1");

        let dir = std::env::temp_dir().join(format!(
            "quotamochi-updates-test-{}",
            std::process::id()
        ));
        let _ = std::fs::create_dir_all(&dir);
        let installer = dir.join("QuotaMochi-1.4.1-windows-x86_64-setup.exe");
        std::fs::write(&installer, b"synthetic").unwrap();

        let (ready_rel, ready_path) = updates
            .finish_download_ok(gen2, installer.clone())
            .unwrap();
        assert_eq!(ready_rel.tag, "v1.4.1");
        assert_eq!(ready_path, installer);
        assert_eq!(updates.status.state_label(), "ready");
        assert_eq!(updates.ready_installer().map(|(_, p)| p), Some(installer));

        assert_eq!(installer_args(true), ["/UPDATE", "/RELAUNCH=dashboard"]);
        assert_eq!(installer_args(false), ["/UPDATE", "/RELAUNCH=widget"]);

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn all_update_errors_translate_cleanly_across_10_languages() {
        let cases = [
            UpdateError::SaveSettings,
            UpdateError::StartCheck,
            UpdateError::Busy,
            UpdateError::NoAvailableUpdate,
            UpdateError::Check(CheckError::Network),
            UpdateError::Check(CheckError::RateLimited),
            UpdateError::Download(DownloadError::ChecksumMismatch),
            UpdateError::Download(DownloadError::TooLarge),
        ];
        for err in cases {
            for lang in Language::ALL {
                let text = err.message(lang);
                assert!(!text.is_empty(), "empty message for {err:?} in {lang:?}");
                if matches!(
                    lang,
                    Language::En
                        | Language::Ru
                        | Language::De
                        | Language::Fr
                        | Language::Es
                        | Language::PtBr
                ) {
                    assert!(
                        !text.chars().any(|c| ('\u{4E00}'..='\u{9FFF}').contains(&c)),
                        "CJK leak for {err:?} in {lang:?}: {text:?}"
                    );
                }
            }
        }
    }
}
