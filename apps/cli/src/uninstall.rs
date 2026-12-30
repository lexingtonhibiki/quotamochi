use std::{
    env, fs,
    io::{self, ErrorKind},
    os::windows::fs::MetadataExt,
    path::{Path, PathBuf},
    thread,
    time::{Duration, Instant},
};

use quota_adapters::credentials;
use quota_core::config::CredentialRef;
use quota_storage::Storage;
use quota_win::ipc::{Command, Profile};

const REPARSE_POINT: u32 = 0x400;
const REMOVE_RETRY_TIMEOUT: Duration = Duration::from_millis(1500);
const REMOVE_RETRY_INTERVAL: Duration = Duration::from_millis(100);
const ERROR_ACCESS_DENIED: i32 = 5;
const ERROR_SHARING_VIOLATION: i32 = 32;
const ERROR_LOCK_VIOLATION: i32 = 33;
const ERROR_DIR_NOT_EMPTY: i32 = 145;
const ERROR_USER_MAPPED_FILE: i32 = 1224;

const FILES: &[&str] = &[
    "quota.db",
    "quota.db-wal",
    "quota.db-shm",
    "quota.db-journal",
    "native-layout.json",
    "openai-grant.json",
    "openai-sync.json",
    "credit-pools.json",
    "native-release.json",
];
const DIRS: &[&str] = &["webview2", "openai-browser", "credit-browsers", "updates"];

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
        Ok(meta) if meta.is_dir() && !is_reparse_point(&meta) => {}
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
            Ok(meta) if meta.is_file() && !is_reparse_point(&meta) => {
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
        remove_empty_profile_dir(dir)?;
    }
    Ok(())
}

fn is_reparse_point(meta: &fs::Metadata) -> bool {
    meta.file_attributes() & REPARSE_POINT != 0 || meta.file_type().is_symlink()
}

fn is_transient_remove_error(err: &io::Error) -> bool {
    matches!(
        err.raw_os_error(),
        Some(
            ERROR_ACCESS_DENIED
                | ERROR_SHARING_VIOLATION
                | ERROR_LOCK_VIOLATION
                | ERROR_DIR_NOT_EMPTY
                | ERROR_USER_MAPPED_FILE
        )
    )
}

fn retry_io<F>(retry_budget: &mut Duration, interval: Duration, mut op: F) -> Result<(), String>
where
    F: FnMut() -> io::Result<()>,
{
    let step = interval.max(Duration::from_millis(1));
    loop {
        match op() {
            Ok(()) => return Ok(()),
            Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
            Err(err) if is_transient_remove_error(&err) && !retry_budget.is_zero() => {
                let wait = step.min(*retry_budget);
                *retry_budget = retry_budget.saturating_sub(wait);
                thread::sleep(wait);
            }
            Err(err) => return Err(err.to_string()),
        }
    }
}

fn clear_readonly(path: &Path, meta: &fs::Metadata) -> io::Result<()> {
    if !meta.permissions().readonly() {
        return Ok(());
    }
    let fresh = match fs::symlink_metadata(path) {
        Ok(fresh) => fresh,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    if is_reparse_point(&fresh) {
        return Err(io::Error::other(format!(
            "Refusing to modify reparse point: {}",
            path.display()
        )));
    }
    let mut perms = fresh.permissions();
    perms.set_readonly(false);
    match fs::set_permissions(path, perms) {
        Ok(()) => Ok(()),
        Err(err) if err.kind() == ErrorKind::NotFound => Ok(()),
        Err(err) => Err(err),
    }
}

fn validate_owned_dir_tree(root: &Path) -> Result<bool, String> {
    let root_meta = match fs::symlink_metadata(root) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(false),
        Err(err) => return Err(err.to_string()),
    };
    if is_reparse_point(&root_meta) {
        return Err(format!(
            "Refusing to remove reparse point: {}",
            root.display()
        ));
    }
    if !root_meta.is_dir() {
        return Err(format!(
            "Owned directory is not a regular directory: {}",
            root.display()
        ));
    }

    let mut stack = vec![root.to_path_buf()];
    while let Some(current) = stack.pop() {
        let entries = match fs::read_dir(&current) {
            Ok(entries) => entries,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => return Err(err.to_string()),
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(err) => return Err(err.to_string()),
            };
            let child = entry.path();
            let meta = match fs::symlink_metadata(&child) {
                Ok(meta) => meta,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(err) => return Err(err.to_string()),
            };
            if is_reparse_point(&meta) {
                return Err(format!(
                    "Refusing to remove reparse point: {}",
                    child.display()
                ));
            }
            if meta.is_dir() {
                stack.push(child);
            }
        }
    }
    Ok(true)
}

fn remove_regular_file_checked(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    if is_reparse_point(&meta) {
        return Err(io::Error::other(format!(
            "Refusing to remove reparse point: {}",
            path.display()
        )));
    }
    if meta.is_dir() {
        return Err(io::Error::other(format!(
            "Expected regular file, found directory: {}",
            path.display()
        )));
    }
    clear_readonly(path, &meta)?;
    fs::remove_file(path)
}

fn remove_regular_dir_checked(path: &Path) -> io::Result<()> {
    let meta = match fs::symlink_metadata(path) {
        Ok(meta) => meta,
        Err(err) if err.kind() == ErrorKind::NotFound => return Ok(()),
        Err(err) => return Err(err),
    };
    if is_reparse_point(&meta) {
        return Err(io::Error::other(format!(
            "Refusing to remove reparse point: {}",
            path.display()
        )));
    }
    if !meta.is_dir() {
        return Err(io::Error::other(format!(
            "Owned directory is not a regular directory: {}",
            path.display()
        )));
    }
    clear_readonly(path, &meta)?;
    fs::remove_dir(path)
}

fn remove_owned_dir(path: &Path) -> Result<(), String> {
    remove_owned_dir_with_retry(path, REMOVE_RETRY_TIMEOUT, REMOVE_RETRY_INTERVAL)
}

fn remove_owned_dir_with_retry(
    root: &Path,
    retry_timeout: Duration,
    retry_interval: Duration,
) -> Result<(), String> {
    if !validate_owned_dir_tree(root)? {
        return Ok(());
    }

    struct DirFrame {
        path: PathBuf,
        children_visited: bool,
    }

    let mut retry_budget = retry_timeout;
    let mut stack = vec![DirFrame {
        path: root.to_path_buf(),
        children_visited: false,
    }];

    while let Some(frame) = stack.pop() {
        let meta = match fs::symlink_metadata(&frame.path) {
            Ok(meta) => meta,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => return Err(err.to_string()),
        };
        if is_reparse_point(&meta) {
            return Err(format!(
                "Refusing to remove reparse point: {}",
                frame.path.display()
            ));
        }
        if !meta.is_dir() {
            return Err(format!(
                "Owned directory is not a regular directory: {}",
                frame.path.display()
            ));
        }

        if frame.children_visited {
            retry_io(&mut retry_budget, retry_interval, || {
                remove_regular_dir_checked(&frame.path)
            })?;
            continue;
        }

        stack.push(DirFrame {
            path: frame.path.clone(),
            children_visited: true,
        });

        let entries = match fs::read_dir(&frame.path) {
            Ok(entries) => entries,
            Err(err) if err.kind() == ErrorKind::NotFound => continue,
            Err(err) => return Err(err.to_string()),
        };
        for entry in entries {
            let entry = match entry {
                Ok(entry) => entry,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(err) => return Err(err.to_string()),
            };
            let child = entry.path();
            let child_meta = match fs::symlink_metadata(&child) {
                Ok(meta) => meta,
                Err(err) if err.kind() == ErrorKind::NotFound => continue,
                Err(err) => return Err(err.to_string()),
            };
            if is_reparse_point(&child_meta) {
                return Err(format!(
                    "Refusing to remove reparse point: {}",
                    child.display()
                ));
            }
            if child_meta.is_dir() {
                stack.push(DirFrame {
                    path: child,
                    children_visited: false,
                });
            } else {
                retry_io(&mut retry_budget, retry_interval, || {
                    remove_regular_file_checked(&child)
                })?;
            }
        }
    }

    Ok(())
}

fn remove_empty_profile_dir(dir: &Path) -> Result<(), String> {
    fs::remove_dir(dir)
        .or_else(|err| match err.kind() {
            ErrorKind::DirectoryNotEmpty | ErrorKind::NotFound => Ok(()),
            _ => Err(err),
        })
        .map_err(|err| err.to_string())
}

fn remove_profile_files(dir: &Path) -> Result<(), String> {
    match fs::symlink_metadata(dir) {
        Ok(meta) if meta.is_dir() && !is_reparse_point(&meta) => {}
        _ => return Err("The application profile is not a regular directory.".into()),
    }
    let mut retry_budget = REMOVE_RETRY_TIMEOUT;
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
        if temporary
            || FILES
                .iter()
                .any(|file| file.eq_ignore_ascii_case(name.as_ref()))
        {
            let path = entry.path();
            retry_io(&mut retry_budget, REMOVE_RETRY_INTERVAL, || {
                fs::remove_file(&path)
            })?;
        }
    }
    for owned in DIRS {
        remove_owned_dir(&dir.join(owned))?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        fs::OpenOptions,
        os::windows::fs::{symlink_file, OpenOptionsExt},
        process::Command as ProcessCommand,
        sync::atomic::{AtomicU64, Ordering},
    };

    static NEXT_TEMP_ID: AtomicU64 = AtomicU64::new(1);

    struct TestDir {
        path: PathBuf,
        junctions: Vec<PathBuf>,
        symlinks: Vec<PathBuf>,
    }

    impl TestDir {
        fn new(label: &str) -> Self {
            let id = NEXT_TEMP_ID.fetch_add(1, Ordering::Relaxed);
            let path = env::temp_dir().join(format!(
                "quotamochi_uninstall_test_{label}_{}_{}",
                std::process::id(),
                id
            ));
            let _ = fs::remove_dir_all(&path);
            fs::create_dir_all(&path).expect("create isolated test temp dir");
            Self {
                path,
                junctions: Vec::new(),
                symlinks: Vec::new(),
            }
        }

        fn path(&self) -> &Path {
            &self.path
        }

        fn add_junction(&mut self, link: PathBuf, target: &Path) {
            let link: PathBuf = link.components().collect();
            let target: PathBuf = target.components().collect();
            if let Some(parent) = link.parent() {
                fs::create_dir_all(parent).expect("create junction parent dir");
            }
            let output = ProcessCommand::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(&link)
                .arg(&target)
                .output()
                .expect("run mklink /J");
            assert!(
                output.status.success(),
                "mklink /J failed: stdout={} stderr={}",
                String::from_utf8_lossy(&output.stdout),
                String::from_utf8_lossy(&output.stderr)
            );
            let meta = fs::symlink_metadata(&link).expect("stat junction");
            assert!(is_reparse_point(&meta), "junction must have REPARSE_POINT");
            self.junctions.push(link);
        }

        fn track_symlink(&mut self, link: PathBuf) {
            self.symlinks.push(link);
        }
    }

    impl Drop for TestDir {
        fn drop(&mut self) {
            for link in self.symlinks.drain(..).rev() {
                let _ = fs::remove_file(link);
            }
            for junction in self.junctions.drain(..).rev() {
                let _ = fs::remove_dir(junction);
            }
            let _ = fs::remove_dir_all(&self.path);
        }
    }

    fn write_nested(path: &Path, content: &str) {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent).expect("create parent dirs");
        }
        fs::write(path, content).expect("write test file");
    }

    #[test]
    fn removes_owned_dirs_and_credit_pools_then_removes_empty_profile_dir() {
        let profile = TestDir::new("full_clean");
        let root = profile.path();

        for file in FILES {
            write_nested(&root.join(file), "{}");
        }
        write_nested(&root.join(".ai-quota-4242-7.tmp"), "temp");

        let readonly_cache = root.join("webview2/EBWebView/Default/Cache/data_0");
        write_nested(&readonly_cache, "cache-bytes");
        let mut perms = fs::metadata(&readonly_cache)
            .expect("stat cache file")
            .permissions();
        perms.set_readonly(true);
        fs::set_permissions(&readonly_cache, perms).expect("set readonly");

        write_nested(
            &root.join("openai-browser/EBWebView/Default/Network/Cookies"),
            "cookie-blob",
        );
        write_nested(
            &root.join("credit-browsers/trae-cn/EBWebView/Default/Local Storage/000001.ldb"),
            "ldb",
        );
        write_nested(
            &root.join("credit-browsers/workbuddy/EBWebView/Preferences"),
            "{}",
        );
        write_nested(
            &root.join("updates/QuotaMochi-1.4.1-windows-x86_64-setup.exe"),
            "installer-bytes",
        );
        write_nested(
            &root.join("updates/QuotaMochi-1.4.1-windows-x86_64-setup.exe.part"),
            "partial",
        );

        remove_profile_files(root).expect("remove owned profile files and dirs");
        remove_empty_profile_dir(root).expect("remove empty profile dir");

        assert!(
            !root.exists(),
            "empty profile dir should be completely removed after cleaning owned files and dirs"
        );
    }

    #[test]
    fn preserves_unrelated_user_files_and_dirs() {
        let profile = TestDir::new("preserve_user");
        let root = profile.path();

        write_nested(&root.join("credit-pools.json"), r#"{"pools":[]}"#);
        write_nested(&root.join("openai-browser/EBWebView/Cookies"), "secret");
        write_nested(&root.join("webview2/state.bin"), "state");
        write_nested(&root.join("credit-browsers/trae-cn/state.bin"), "state");
        write_nested(
            &root.join("updates/QuotaMochi-1.4.1-windows-x86_64-setup.exe"),
            "cached-installer",
        );

        let user_note = root.join("user-notes.txt");
        let user_nested = root.join("user-backup/export.json");
        let non_temp = root.join(".ai-quota-keep.txt");
        write_nested(&user_note, "keep me");
        write_nested(&user_nested, r#"{"keep":true}"#);
        write_nested(&non_temp, "do not delete");

        remove_profile_files(root).expect("remove owned items");
        remove_empty_profile_dir(root).expect("keep non-empty profile dir");

        assert!(root.exists(), "non-empty profile dir must be kept");
        assert!(!root.join("credit-pools.json").exists());
        assert!(!root.join("openai-browser").exists());
        assert!(!root.join("webview2").exists());
        assert!(!root.join("credit-browsers").exists());
        assert!(!root.join("updates").exists());

        assert_eq!(fs::read_to_string(&user_note).unwrap(), "keep me");
        assert_eq!(fs::read_to_string(&user_nested).unwrap(), r#"{"keep":true}"#);
        assert_eq!(fs::read_to_string(&non_temp).unwrap(), "do not delete");
    }

    #[test]
    fn missing_owned_dirs_succeed_cleanly() {
        let profile = TestDir::new("missing_dirs");
        let root = profile.path();

        write_nested(&root.join("quota.db"), "db");
        write_nested(&root.join("credit-pools.json"), "{}");

        remove_profile_files(root).expect("missing owned dirs should succeed cleanly");
        remove_empty_profile_dir(root).expect("remove empty profile dir");

        assert!(!root.exists());
        remove_owned_dir(&root.join("openai-browser"))
            .expect("missing owned dir direct call should succeed");
    }

    #[test]
    fn refuses_root_owned_dir_junction_and_keeps_external_target_untouched() {
        let outside = TestDir::new("outside_root_junc");
        let secret = outside.path().join("secret.txt");
        let nested_secret = outside.path().join("nested/data.txt");
        write_nested(&secret, "do not touch");
        write_nested(&nested_secret, "still safe");

        let mut profile = TestDir::new("profile_root_junc");
        let junction = profile.path().join("openai-browser");
        profile.add_junction(junction.clone(), outside.path());

        let err = remove_profile_files(profile.path())
            .expect_err("root owned dir junction must be refused");
        assert!(
            err.to_ascii_lowercase().contains("reparse point"),
            "unexpected error: {err}"
        );
        assert!(
            fs::symlink_metadata(&junction).is_ok(),
            "junction itself should not be deleted when refused"
        );
        assert_eq!(fs::read_to_string(&secret).unwrap(), "do not touch");
        assert_eq!(fs::read_to_string(&nested_secret).unwrap(), "still safe");
    }

    #[test]
    fn refuses_nested_junction_inside_owned_dir_and_keeps_external_target_untouched() {
        let outside = TestDir::new("outside_nested_junc");
        let secret = outside.path().join("precious.txt");
        write_nested(&secret, "must survive");

        let mut profile = TestDir::new("profile_nested_junc");
        let sibling = profile
            .path()
            .join("credit-browsers/trae-cn/EBWebView/sibling.txt");
        write_nested(&sibling, "sibling");
        let nested_junction = profile
            .path()
            .join("credit-browsers/trae-cn/EBWebView/linked-cache");
        profile.add_junction(nested_junction.clone(), outside.path());

        let err = remove_profile_files(profile.path())
            .expect_err("nested junction inside owned dir must be refused");
        assert!(
            err.to_ascii_lowercase().contains("reparse point"),
            "unexpected error: {err}"
        );
        assert_eq!(fs::read_to_string(&secret).unwrap(), "must survive");
        assert!(
            sibling.exists(),
            "pre-flight validation should abort before partial deletion"
        );
    }

    #[test]
    fn refuses_file_symlink_inside_owned_dir_when_permitted() {
        let outside = TestDir::new("outside_file_sym");
        let target = outside.path().join("external.txt");
        write_nested(&target, "external target");

        let mut profile = TestDir::new("profile_file_sym");
        let owned = profile.path().join("webview2");
        fs::create_dir_all(&owned).expect("create webview2 dir");
        let link = owned.join("linked.txt");

        match symlink_file(&target, &link) {
            Ok(()) => {
                profile.track_symlink(link.clone());
                let err = remove_owned_dir(&owned)
                    .expect_err("file symlink inside owned dir must be refused");
                assert!(
                    err.to_ascii_lowercase().contains("reparse point"),
                    "unexpected error: {err}"
                );
                assert_eq!(fs::read_to_string(&target).unwrap(), "external target");
                assert!(fs::symlink_metadata(&link).is_ok());
            }
            Err(err) if err.raw_os_error() == Some(1314) => {
                // Standard non-elevated Windows accounts without Developer Mode cannot create file symlinks;
                // junction tests above unconditionally verify REPARSE_POINT rejection.
            }
            Err(err) => panic!("unexpected symlink_file error: {err}"),
        }
    }

    #[test]
    fn refuses_regular_file_at_owned_dir_path() {
        let profile = TestDir::new("file_at_dir");
        let bogus_dir = profile.path().join("webview2");
        write_nested(&bogus_dir, "not a dir");

        let err =
            remove_owned_dir(&bogus_dir).expect_err("regular file at owned dir must be refused");
        assert!(
            err.to_ascii_lowercase().contains("not a regular directory"),
            "unexpected error: {err}"
        );
        assert_eq!(fs::read_to_string(&bogus_dir).unwrap(), "not a dir");
    }

    #[test]
    fn retries_transient_sharing_violation_and_succeeds_after_handle_release() {
        let profile = TestDir::new("retry_succeed");
        let owned = profile.path().join("openai-browser");
        let lock_file = owned.join("EBWebView/LOCK");
        write_nested(&lock_file, "lock");

        let handle = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&lock_file)
            .expect("open lock file exclusively");

        let releaser = thread::spawn(move || {
            thread::sleep(Duration::from_millis(180));
            drop(handle);
        });

        remove_owned_dir(&owned).expect("should succeed after transient handle release");
        releaser.join().expect("join releaser");
        assert!(!owned.exists(), "owned dir should be removed after retry");
    }

    #[test]
    fn fails_promptly_when_file_remains_locked_past_retry_budget() {
        let profile = TestDir::new("retry_timeout");
        let owned = profile.path().join("openai-browser");
        let lock_file = owned.join("EBWebView/LOCK");
        write_nested(&lock_file, "lock");

        let _handle = OpenOptions::new()
            .read(true)
            .write(true)
            .share_mode(0)
            .open(&lock_file)
            .expect("open lock file exclusively");

        let started = Instant::now();
        let err = remove_owned_dir_with_retry(
            &owned,
            Duration::from_millis(200),
            Duration::from_millis(50),
        )
        .expect_err("permanently locked file must return an error");
        assert!(!err.is_empty());
        assert!(
            started.elapsed() >= Duration::from_millis(150),
            "should have retried across the budget before failing"
        );
        assert!(lock_file.exists());
    }
}
