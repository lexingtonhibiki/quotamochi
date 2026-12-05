use std::{
    fmt,
    fs::File,
    io::{ErrorKind, Read},
    path::{Path, PathBuf},
};

use quota_core::{
    config::{AccountConfig, CredentialRef},
    valid_id,
};

const PREFIX: &str = "local.aiquotadashboard/";

pub struct SecretString(Vec<u8>);

impl SecretString {
    pub fn new(value: String) -> Self {
        Self(value.into_bytes())
    }

    pub fn expose(&self) -> &str {
        std::str::from_utf8(&self.0).expect("secret is UTF-8")
    }
}

impl fmt::Debug for SecretString {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("[REDACTED]")
    }
}

impl Drop for SecretString {
    fn drop(&mut self) {
        for byte in &mut self.0 {
            unsafe { std::ptr::write_volatile(byte, 0) };
        }
    }
}

pub fn credential_target(provider: &str, account_id: &str) -> Result<String, &'static str> {
    if !valid_id(provider) || !valid_id(account_id) {
        return Err("credential_unavailable");
    }
    Ok(format!("{PREFIX}{provider}/{account_id}"))
}

pub fn read_environment(var_name: &str) -> Result<SecretString, &'static str> {
    let mut bytes = var_name.bytes();
    if !bytes
        .next()
        .is_some_and(|b| b.is_ascii_alphabetic() || b == b'_')
        || !bytes.all(|b| b.is_ascii_alphanumeric() || b == b'_')
    {
        return Err("credential_unavailable");
    }
    let value = match std::env::var(var_name) {
        Ok(value) => Some(value),
        #[cfg(windows)]
        Err(std::env::VarError::NotPresent) => win32::user_environment(var_name),
        Err(_) => None,
    };
    value
        .filter(|value| !value.trim().is_empty())
        .map(SecretString::new)
        .ok_or("credential_missing")
}

pub(crate) fn read_login_json<T: serde::de::DeserializeOwned>(
    path: &Path,
) -> Result<T, &'static str> {
    let limit = crate::RESPONSE_LIMIT;
    let file = File::open(path).map_err(|error| match error.kind() {
        ErrorKind::NotFound => "credential_missing",
        _ => "credential_unavailable",
    })?;
    let mut payload = Vec::new();
    file.take(limit as u64 + 1)
        .read_to_end(&mut payload)
        .map_err(|_| "credential_unavailable")?;
    if payload.len() > limit {
        return Err("credential_unavailable");
    }
    let json = payload.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(&payload);
    serde_json::from_slice(json).map_err(|_| "credential_unavailable")
}

pub fn resolve(config: &AccountConfig) -> Result<SecretString, &'static str> {
    match &config.credential {
        CredentialRef::WindowsCredential { target }
            if *target == credential_target(&config.account.provider, &config.account.id)? =>
        {
            read_windows_credential(target)
        }
        CredentialRef::Environment { var_name } => read_environment(var_name),
        CredentialRef::LocalOpenCodeGo if config.account.provider == "opencode-go" => {
            crate::opencode_go::local_key()
        }
        CredentialRef::LocalOpenDesign if config.account.provider == "opendesign" => {
            crate::opendesign::local_control_key()
        }
        CredentialRef::None => Err("credential_missing"),
        _ => Err("credential_unavailable"),
    }
}

pub fn validate_profile_path(
    config: &AccountConfig,
    accounts: &[AccountConfig],
) -> Result<PathBuf, &'static str> {
    let CredentialRef::ProfilePath { path } = &config.credential else {
        return Err("invalid_profile");
    };
    if !path.is_absolute() {
        return Err("invalid_profile");
    }
    let path = path.canonicalize().map_err(|_| "invalid_profile")?;
    if !path.is_dir() || default_codex_home(&path) {
        return Err("invalid_profile");
    }
    for other in accounts {
        if other.account.id != config.account.id {
            if let CredentialRef::ProfilePath { path: other_path } = &other.credential {
                if other_path.is_absolute()
                    && other_path
                        .canonicalize()
                        .ok()
                        .is_some_and(|other| same_path(&path, &other))
                {
                    return Err("duplicate_profile");
                }
            }
        }
    }
    Ok(path)
}

fn default_codex_home(path: &Path) -> bool {
    [
        std::env::home_dir(),
        std::env::var_os("HOME").map(PathBuf::from),
    ]
    .into_iter()
    .flatten()
    .filter_map(|home| home.join(".codex").canonicalize().ok())
    .any(|default| same_path(path, &default))
}

fn same_path(first: &Path, second: &Path) -> bool {
    if cfg!(windows) {
        first.to_string_lossy().to_lowercase() == second.to_string_lossy().to_lowercase()
    } else {
        first == second
    }
}

#[cfg(windows)]
pub use win32::{
    delete_windows_credential, purge_windows_credentials, read_windows_credential,
    write_windows_credential,
};

#[cfg(not(windows))]
fn read_windows_credential(_: &str) -> Result<SecretString, &'static str> {
    Err("credential_unavailable")
}

#[cfg(windows)]
mod win32 {
    use std::{ffi::c_void, ptr, slice};

    use windows_sys::Win32::{
        Foundation::{GetLastError, ERROR_INVALID_PARAMETER, ERROR_NOT_FOUND},
        Security::Credentials::*,
        System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_SZ},
    };

    use super::{credential_target, SecretString, PREFIX};

    pub(super) fn user_environment(name: &str) -> Option<String> {
        let subkey: Vec<u16> = "Environment".encode_utf16().chain([0]).collect();
        let name: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let mut bytes = 0;
        // Explorer and terminal processes may still hold the environment from before a key was set.
        let read = |buffer, bytes| unsafe {
            RegGetValueW(HKEY_CURRENT_USER, subkey.as_ptr(), name.as_ptr(), RRF_RT_REG_SZ,
                ptr::null_mut(), buffer, bytes)
        };
        if read(ptr::null_mut(), &mut bytes) != 0 || !(2..=65536).contains(&bytes) {
            return None;
        }
        let mut value = vec![0u16; (bytes as usize).div_ceil(2)];
        if read(value.as_mut_ptr().cast(), &mut bytes) != 0 { return None; }
        let length = value.iter().position(|&ch| ch == 0)?;
        String::from_utf16(&value[..length]).ok()
    }

    fn target_wide(target: &str) -> Result<Vec<u16>, &'static str> {
        let (provider, id) = target
            .strip_prefix(PREFIX)
            .and_then(|rest| rest.split_once('/'))
            .ok_or("credential_unavailable")?;
        credential_target(provider, id)?;
        Ok(target.encode_utf16().chain([0]).collect())
    }

    pub fn read_windows_credential(target: &str) -> Result<SecretString, &'static str> {
        let target = target_wide(target)?;
        let mut credential = ptr::null_mut();
        unsafe {
            if CredReadW(target.as_ptr(), CRED_TYPE_GENERIC, 0, &mut credential) == 0 {
                return Err(last_error());
            }
            let credential = CredentialBuffer(credential);
            let data = &*credential.0;
            if data.CredentialBlobSize == 0 || data.CredentialBlob.is_null() {
                return Err("credential_missing");
            }
            let bytes =
                slice::from_raw_parts(data.CredentialBlob, data.CredentialBlobSize as usize);
            let value = std::str::from_utf8(bytes).map_err(|_| "credential_unavailable")?;
            if value.trim().is_empty() {
                return Err("credential_missing");
            }
            Ok(SecretString::new(value.to_owned()))
        }
    }

    pub fn write_windows_credential(
        target: &str,
        value: &SecretString,
    ) -> Result<(), &'static str> {
        write_credential(target, value).map_err(credential_error)
    }

    fn write_credential(target: &str, value: &SecretString) -> Result<(), u32> {
        let mut target = target_wide(target).map_err(|_| ERROR_INVALID_PARAMETER)?;
        let mut blob = SecretString::new(value.expose().to_owned());
        if blob.0.is_empty() || blob.0.len() > CRED_MAX_CREDENTIAL_BLOB_SIZE as usize {
            return Err(ERROR_INVALID_PARAMETER);
        }
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target.as_mut_ptr(),
            CredentialBlobSize: blob.0.len() as u32,
            CredentialBlob: blob.0.as_mut_ptr(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            ..Default::default()
        };
        if unsafe { CredWriteW(&credential, 0) } == 0 {
            Err(unsafe { GetLastError() })
        } else {
            Ok(())
        }
    }

    pub fn delete_windows_credential(target: &str) -> Result<(), &'static str> {
        let target = target_wide(target)?;
        if unsafe { CredDeleteW(target.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
            let code = last_error();
            if code != "credential_missing" {
                return Err(code);
            }
        }
        Ok(())
    }

    pub fn purge_windows_credentials() -> Result<(), &'static str> {
        purge_generic_prefix(PREFIX)
    }

    fn purge_generic_prefix(prefix: &str) -> Result<(), &'static str> {
        let filter: Vec<u16> = prefix.encode_utf16().chain([b'*' as u16, 0]).collect();
        let mut count = 0;
        let mut credentials = ptr::null_mut();
        unsafe {
            if CredEnumerateW(filter.as_ptr(), 0, &mut count, &mut credentials) == 0 {
                return match last_error() {
                    "credential_missing" => Ok(()),
                    error => Err(error),
                };
            }
            if credentials.is_null() {
                return Ok(());
            }
            let mut result = Ok(());
            for &entry in slice::from_raw_parts(credentials, count as usize) {
                if let Some(credential) = entry.as_mut() {
                    if credential.Type == CRED_TYPE_GENERIC
                        && CredDeleteW(credential.TargetName, CRED_TYPE_GENERIC, 0) == 0
                    {
                        let error = last_error();
                        if error != "credential_missing" {
                            result = Err(error);
                        }
                    }
                    if !credential.CredentialBlob.is_null() {
                        for index in 0..credential.CredentialBlobSize as usize {
                            ptr::write_volatile(credential.CredentialBlob.add(index), 0);
                        }
                    }
                }
            }
            CredFree(credentials.cast());
            result
        }
    }

    fn last_error() -> &'static str {
        credential_error(unsafe { GetLastError() })
    }

    fn credential_error(error: u32) -> &'static str {
        if error == ERROR_NOT_FOUND {
            "credential_missing"
        } else {
            "credential_unavailable"
        }
    }

    struct CredentialBuffer(*mut CREDENTIALW);

    impl Drop for CredentialBuffer {
        fn drop(&mut self) {
            unsafe {
                let data = &*self.0;
                if !data.CredentialBlob.is_null() {
                    for index in 0..data.CredentialBlobSize as usize {
                        ptr::write_volatile(data.CredentialBlob.add(index), 0);
                    }
                }
                CredFree(self.0.cast::<c_void>());
            }
        }
    }

    #[test]
    fn round_trips_a_unique_win32_credential() {
        use windows_sys::Win32::Foundation::ERROR_NO_SUCH_LOGON_SESSION;

        let nonce = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let target =
            credential_target("test", &format!("unit-{}-{nonce}", std::process::id())).unwrap();
        struct Cleanup<'a>(&'a str);
        impl Drop for Cleanup<'_> {
            fn drop(&mut self) {
                let _ = delete_windows_credential(self.0);
            }
        }
        let _cleanup = Cleanup(&target);
        match write_credential(&target, &SecretString::new("test-only-密钥".into())) {
            Err(ERROR_NO_SUCH_LOGON_SESSION) => {
                eprintln!("Credential Manager round-trip skipped: this Windows logon has no credential set (1312)");
                return;
            }
            result => result.unwrap(),
        }
        let secret = read_windows_credential(&target).unwrap();
        assert!(secret.expose() == "test-only-密钥");
        let other =
            credential_target("test", &format!("keep-{}-{nonce}", std::process::id())).unwrap();
        let _other_cleanup = Cleanup(&other);
        write_credential(&other, &SecretString::new("test separation".into())).unwrap();
        purge_generic_prefix(&target).unwrap();
        assert_eq!(
            read_windows_credential(&target).unwrap_err(),
            "credential_missing"
        );
        assert!(read_windows_credential(&other).is_ok());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn debug_and_target_validation() {
        assert_eq!(
            format!("{:?}", SecretString::new("test secret".into())),
            "[REDACTED]"
        );
        assert_eq!(
            credential_target("test", "unit-1"),
            Ok("local.aiquotadashboard/test/unit-1".into())
        );
        assert!(credential_target("test/other", "unit-1").is_err());
        assert!(read_environment("X=Y").is_err());
        let variable = if cfg!(windows) { "SystemRoot" } else { "PATH" };
        assert_eq!(
            read_environment(variable).unwrap().expose(),
            std::env::var(variable).unwrap()
        );
        assert_eq!(
            read_environment("AIQUOTA_TEST_MISSING_61794274").unwrap_err(),
            "credential_missing"
        );
    }
}
