use std::{
    env, fs,
    io::ErrorKind,
    os::windows::fs::MetadataExt,
    path::Path,
    thread,
    time::{Duration, Instant},
};

use quota_adapters::credentials;
use quota_core::config::CredentialRef;
use quota_storage::Storage;
use quota_win::ipc::{Command, Profile};

const REPARSE_POINT: u32 = 0x400;
const FILES: &[&str] = &[
    "quota.db",
    "quota.db-wal",
    "quota.db-shm",
    "quota.db-journal",
    "native-layout.json",
    "native-release.json",
];

pub fn clean() -> Result<(), String> {
    let profile = Profile::resolve().map_err(|err| err.to_string())?;
    let custom = env::var_os("AI_QUOTA_PROFILE_DIR").is_some();
    let _primary = match profile.acquire().map_err(|err| err.to_string())? {
        Some(primary) => primary,
        None => {
            thread::spawn(|| {
                if let Ok(profile) = Profile::resolve() {
                    let _ = profile.send(&[Command::Quit]);
                }
            });
            let deadline = Instant::now() + Duration::from_secs(8);
            loop {
                if let Some(primary) = profile.acquire().map_err(|err| err.to_string())? {
                    break primary;
                }
                if Instant::now() >= deadline {
                    return Err("Close QuotaMochi and retry uninstalling.".into());
                }
                thread::sleep(Duration::from_millis(50));
            }
        }
    };
    let dir = profile.dir();
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() && meta.file_attributes() & REPARSE_POINT == 0 => {}
        Err(err) if err.kind() == ErrorKind::NotFound => {
            return if custom {
                Ok(())
            } else {
                credentials::purge_windows_credentials().map_err(str::to_owned)
            };
        }
        _ => return Err("The application profile is not a regular directory.".into()),
    }
    if custom {
        // Other profiles under this Windows user can still use their own credentials.
        let database = dir.join("quota.db");
        match fs::symlink_metadata(database) {
            Ok(meta) if meta.is_file() && meta.file_attributes() & REPARSE_POINT == 0 => {
                for config in Storage::open(dir)?.account_configs()? {
                    if let CredentialRef::WindowsCredential { target } = config.credential {
                        credentials::delete_windows_credential(&target)?;
                    }
                }
            }
            Err(err) if err.kind() == ErrorKind::NotFound => {}
            _ => return Err("The application database is not a regular file.".into()),
        }
    } else {
        credentials::purge_windows_credentials()?;
    }
    remove_profile_files(dir)?;
    if !custom {
        fs::remove_dir(dir)
            .or_else(|err| match err.kind() {
                ErrorKind::DirectoryNotEmpty | ErrorKind::NotFound => Ok(()),
                _ => Err(err),
            })
            .map_err(|err| err.to_string())?;
    }
    Ok(())
}

fn remove_profile_files(dir: &Path) -> Result<(), String> {
    let remove = |path: &Path| {
        fs::remove_file(path)
            .or_else(|err| {
                if err.kind() == ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(err)
                }
            })
            .map_err(|err| err.to_string())
    };
    for entry in fs::read_dir(dir).map_err(|err| err.to_string())? {
        let entry = entry.map_err(|err| err.to_string())?;
        let name = entry.file_name();
        let name = name.to_string_lossy();
        let temporary = name
            .strip_prefix(".ai-quota-")
            .and_then(|name| name.strip_suffix(".tmp"))
            .and_then(|name| name.split_once('-'))
            .is_some_and(|(pid, counter)| {
                pid.parse::<u32>().is_ok() && counter.parse::<u64>().is_ok()
            });
        if temporary || FILES.contains(&name.as_ref()) {
            remove(&entry.path())?;
        }
    }
    Ok(())
}
