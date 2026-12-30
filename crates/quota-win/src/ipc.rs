use std::{
    env,
    ffi::OsString,
    fs::File,
    io::{self, BufRead, BufReader, Read, Write},
    os::windows::{
        ffi::OsStrExt,
        io::{AsRawHandle, FromRawHandle},
    },
    path::{Path, PathBuf},
    ptr, thread,
    time::{Duration, Instant},
};

use serde::{Deserialize, Serialize};
use windows_sys::Win32::{
    Foundation::{
        CloseHandle, GetLastError, ERROR_ALREADY_EXISTS, GENERIC_READ, GENERIC_WRITE, HANDLE,
        INVALID_HANDLE_VALUE,
    },
    Storage::FileSystem::{
        CreateFileW, FlushFileBuffers, FILE_FLAG_FIRST_PIPE_INSTANCE, OPEN_EXISTING,
        PIPE_ACCESS_DUPLEX,
    },
    System::{
        Pipes::{
            ConnectNamedPipe, CreateNamedPipeW, DisconnectNamedPipe, PIPE_REJECT_REMOTE_CLIENTS,
        },
        Threading::CreateMutexW,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum View {
    Widget,
    WidgetSettings,
    Dashboard,
    Theme,
    Accounts,
}

impl View {
    pub fn is_main(self) -> bool {
        self != Self::Widget
    }
}

#[derive(Debug, Serialize, Deserialize)]
pub enum Command {
    Tray,
    WebDashboard,
    WebPage(View),
    Show(View),
    CloseWindow,
    Refresh,
    ReloadDisplay,
    ReloadAccounts,
    ReloadCredits,
    ConnectLocal,
    ConnectAntigravity,
    Demo,
    Configured,
    PreviewBurn,
    StopPreview,
    RotateTheme,
    SnoozeBurn,
    SetLanguage(String),
    SetReducedMotion(Option<bool>),
    SetClickThrough(bool),
    AutoDodge,
    LockClickThrough,
    DisableClickThrough,
    ImportTheme(PathBuf),
    ImportLayout(PathBuf),
    ImportEffects(PathBuf),
    ExportEffects(PathBuf),
    ExportTheme(PathBuf),
    Quit,
    Capture(PathBuf),
    StateJson(PathBuf),
}

pub fn parse_args(mut args: impl Iterator<Item = OsString>) -> Result<Vec<Command>, String> {
    let mut commands = Vec::new();
    while let Some(arg) = args.next() {
        if matches!(commands.last(), Some(Command::Quit)) {
            return Err("--quit must be the final option".into());
        }
        commands.push(match arg.to_str() {
            Some("--tray") => Command::Tray,
            Some("--widget") => Command::Show(View::Widget),
            Some("--widget-settings") => Command::Show(View::WidgetSettings),
            Some("--dashboard") => Command::Show(View::Dashboard),
            Some("--web-dashboard") => Command::WebDashboard,
            Some("--theme") => Command::Show(View::Theme),
            Some("--accounts") => Command::Show(View::Accounts),
            Some("--close") => Command::CloseWindow,
            Some("--refresh") => Command::Refresh,
            Some("--reload-credits") => Command::ReloadCredits,
            Some("--connect-local") => Command::ConnectLocal,
            Some("--connect-antigravity") => Command::ConnectAntigravity,
            Some("--demo") => Command::Demo,
            Some("--configured") => Command::Configured,
            Some("--preview-burn") => Command::PreviewBurn,
            Some("--stop-preview") => Command::StopPreview,
            Some("--rotate-theme") => Command::RotateTheme,
            Some("--motion") => match args.next().as_deref().and_then(|value| value.to_str()) {
                Some("system") => Command::SetReducedMotion(None),
                Some("full") => Command::SetReducedMotion(Some(false)),
                Some("reduced") => Command::SetReducedMotion(Some(true)),
                _ => return Err("--motion requires system, full, or reduced".into()),
            },
            Some("--language") => {
                let raw = args
                    .next()
                    .and_then(|value| value.into_string().ok())
                    .ok_or_else(|| {
                        "--language requires a language code (zh-CN, zh-TW, en, ja, ko, ru, de, fr, es, pt-BR)"
                            .to_owned()
                    })?;
                let code = normalize_language_arg(&raw).ok_or_else(|| {
                    format!(
                        "Unsupported --language '{raw}'; expected one of zh-CN, zh-TW, en, ja, ko, ru, de, fr, es, pt-BR"
                    )
                })?;
                Command::SetLanguage(code.to_owned())
            }
            Some("--click-through") => Command::SetClickThrough(true),
            Some("--auto-dodge") => Command::AutoDodge,
            Some("--lock-click-through") => Command::LockClickThrough,
            Some("--disable-click-through") => Command::DisableClickThrough,
            Some("--quit") => Command::Quit,
            Some(
                "--capture" | "--state-json" | "--import-theme" | "--export-theme"
                | "--import-layout" | "--import-effects" | "--export-effects",
            ) => {
                let path = args
                    .next()
                    .filter(|path| !path.is_empty())
                    .ok_or_else(|| format!("{} requires a path", arg.to_string_lossy()))?;
                let path = std::path::absolute(path).map_err(|error| error.to_string())?;
                match arg.to_str() {
                    Some("--capture") => Command::Capture(path),
                    Some("--state-json") => Command::StateJson(path),
                    Some("--import-theme") => Command::ImportTheme(path),
                    Some("--import-layout") => Command::ImportLayout(path),
                    Some("--import-effects") => Command::ImportEffects(path),
                    Some("--export-effects") => Command::ExportEffects(path),
                    Some("--export-theme") => Command::ExportTheme(path),
                    _ => unreachable!(),
                }
            }
            _ => return Err(format!("Unknown option {}", arg.to_string_lossy())),
        });
    }
    if commands.is_empty() {
        commands.push(Command::WebDashboard);
    }
    Ok(commands)
}

fn normalize_language_arg(raw: &str) -> Option<&'static str> {
    match raw.trim().to_ascii_lowercase().as_str() {
        "zh-cn" | "zh_cn" | "zh" | "chinese" => Some("zh-CN"),
        "zh-tw" | "zh_tw" | "zh-hant" | "zh_hant" => Some("zh-TW"),
        "en" | "english" | "en-us" | "en_us" | "en-gb" | "en_gb" => Some("en"),
        "ja" | "ja-jp" | "ja_jp" | "jp" => Some("ja"),
        "ko" | "ko-kr" | "ko_kr" | "kr" => Some("ko"),
        "ru" | "ru-ru" | "ru_ru" => Some("ru"),
        "de" | "de-de" | "de_de" => Some("de"),
        "fr" | "fr-fr" | "fr_fr" => Some("fr"),
        "es" | "es-es" | "es_es" => Some("es"),
        "pt-br" | "pt_br" | "pt" => Some("pt-BR"),
        _ => None,
    }
}

pub struct Profile {
    instance: String,
    dir: PathBuf,
}

impl Profile {
    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn resolve() -> io::Result<Self> {
        let dir = match env::var_os("AI_QUOTA_PROFILE_DIR") {
            Some(path) => {
                let path = PathBuf::from(path);
                if !path.is_absolute() {
                    return Err(io::Error::new(
                        io::ErrorKind::InvalidInput,
                        "AI_QUOTA_PROFILE_DIR must be an absolute path",
                    ));
                }
                path
            }
            None => PathBuf::from(env::var_os("LOCALAPPDATA").ok_or_else(|| {
                io::Error::new(io::ErrorKind::NotFound, "LOCALAPPDATA is unavailable")
            })?)
            .join("AIQuotaDashboardNative"),
        };
        let absolute = std::path::absolute(dir)?;
        let normalized = absolute
            .to_string_lossy()
            .trim_end_matches(['\\', '/'])
            .to_lowercase();
        let hash = std::ffi::OsStr::new(&normalized)
            .encode_wide()
            .flat_map(u16::to_le_bytes)
            .fold(0xcbf29ce484222325_u64, |hash, byte| {
                (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)
            });
        Ok(Self {
            instance: format!("AIQuotaDashboard_Native_{hash:016x}"),
            dir: absolute,
        })
    }

    pub fn acquire(&self) -> io::Result<Option<Primary>> {
        unsafe {
            let mutex = CreateMutexW(ptr::null(), 0, crate::wide(&self.instance).as_ptr());
            let error = GetLastError();
            if mutex.is_null() {
                return Err(io::Error::from_raw_os_error(error as i32));
            }
            let primary = Primary(mutex);
            Ok((error != ERROR_ALREADY_EXISTS).then_some(primary))
        }
    }

    fn pipe_name(&self) -> Vec<u16> {
        crate::wide(format!(r"\\.\pipe\{}", self.instance))
    }

    pub fn send(&self, commands: &[Command]) -> Result<(), String> {
        let message = serde_json::to_string(commands).map_err(|error| error.to_string())?;
        if message.len() >= MAX_REQUEST {
            return Err("IPC request is too large".into());
        }
        let pipe_name = self.pipe_name();
        let deadline = Instant::now() + Duration::from_secs(3);
        let mut pipe = loop {
            match open_pipe(&pipe_name) {
                Ok(pipe) => break pipe,
                Err(error) if Instant::now() >= deadline => return Err(error.to_string()),
                Err(_) => thread::sleep(Duration::from_millis(30)),
            }
        };
        writeln!(pipe, "{message}").map_err(|error| error.to_string())?;
        let result: Result<(), String> =
            serde_json::from_str(&read_line(pipe, MAX_REQUEST).map_err(|error| error.to_string())?)
                .map_err(|error| error.to_string())?;
        result
    }

    pub fn listen(
        &self,
        dispatch: impl Fn(Vec<Command>) -> Result<(), String> + Send + 'static,
        quit: impl Fn() + Send + 'static,
    ) -> io::Result<()> {
        let name = self.pipe_name();
        let mut pipe = create_pipe(&name)?;
        thread::Builder::new()
            .name("quota-ipc".into())
            .spawn(move || {
                loop {
                    if let Some((quits, result)) = receive(&mut pipe, &dispatch) {
                        let should_quit = result.is_ok() && quits;
                        // Keep the server handle open until the client has read its reply.
                        if let Ok(reply) = serde_json::to_string(&result) {
                            let _ = writeln!(pipe, "{reply}");
                            unsafe {
                                FlushFileBuffers(pipe.as_raw_handle());
                            }
                        }
                        if should_quit {
                            quit();
                            break;
                        }
                    }
                    unsafe {
                        DisconnectNamedPipe(pipe.as_raw_handle());
                    }
                }
            })?;
        Ok(())
    }
}

pub struct Primary(HANDLE);

impl Drop for Primary {
    fn drop(&mut self) {
        unsafe {
            CloseHandle(self.0);
        }
    }
}

const MAX_REQUEST: usize = 256 * 1024;

fn read_line(pipe: impl Read, max: usize) -> io::Result<String> {
    let mut line = String::new();
    BufReader::new(pipe).take(max as u64).read_line(&mut line)?;
    if !line.ends_with('\n') {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "Incomplete IPC message",
        ));
    }
    Ok(line)
}

fn receive(
    pipe: &mut File,
    dispatch: &impl Fn(Vec<Command>) -> Result<(), String>,
) -> Option<(bool, Result<(), String>)> {
    use windows_sys::Win32::Foundation::ERROR_PIPE_CONNECTED;

    unsafe {
        if ConnectNamedPipe(pipe.as_raw_handle(), ptr::null_mut()) == 0
            && GetLastError() != ERROR_PIPE_CONNECTED
        {
            return None;
        }
    }
    let commands = match read_line(&mut *pipe, MAX_REQUEST)
        .map_err(|error| error.to_string())
        .and_then(|line| {
            serde_json::from_str::<Vec<Command>>(&line).map_err(|error| error.to_string())
        }) {
        Ok(commands)
            if !commands.is_empty()
                && !commands[..commands.len() - 1]
                    .iter()
                    .any(|c| matches!(c, Command::Quit)) =>
        {
            commands
        }
        Ok(_) => return Some((false, Err("Invalid command sequence".into()))),
        Err(error) => return Some((false, Err(error))),
    };
    let quits = matches!(commands.last(), Some(Command::Quit));
    let result = dispatch(commands);
    Some((quits, result))
}

fn create_pipe(name: &[u16]) -> io::Result<File> {
    unsafe {
        file_from_handle(CreateNamedPipeW(
            name.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_FIRST_PIPE_INSTANCE,
            PIPE_REJECT_REMOTE_CLIENTS,
            1,
            4096,
            4096,
            0,
            ptr::null(),
        ))
    }
}

fn open_pipe(name: &[u16]) -> io::Result<File> {
    unsafe {
        file_from_handle(CreateFileW(
            name.as_ptr(),
            GENERIC_READ | GENERIC_WRITE,
            0,
            ptr::null(),
            OPEN_EXISTING,
            0,
            ptr::null_mut(),
        ))
    }
}

unsafe fn file_from_handle(handle: HANDLE) -> io::Result<File> {
    if handle == INVALID_HANDLE_VALUE {
        Err(io::Error::last_os_error())
    } else {
        Ok(File::from_raw_handle(handle))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_actions_and_absolutizes_output_paths() {
        let parse = |args: &[&str]| parse_args(args.iter().map(OsString::from));
        assert!(matches!(
            &parse(&[]).unwrap()[..],
            [Command::WebDashboard]
        ));
        assert!(matches!(
            &parse(&["--web-dashboard"]).unwrap()[..],
            [Command::WebDashboard]
        ));
        assert!(matches!(
            &parse(&["--dashboard"]).unwrap()[..],
            [Command::Show(View::Dashboard)]
        ));
        assert!(
            matches!(&parse(&["--widget", "--capture", "shot.png", "--quit"]).unwrap()[..],
            [Command::Show(View::Widget), Command::Capture(path), Command::Quit] if path.is_absolute())
        );
        assert!(parse(&["--quit", "--tray"]).is_err());
        assert!(parse(&["--state-json"]).is_err());
        assert!(matches!(
            &parse(&["--disable-click-through"]).unwrap()[..],
            [Command::DisableClickThrough]
        ));
        assert!(matches!(
            &parse(&[
                "--accounts",
                "--refresh",
                "--click-through",
                "--import-theme",
                "in.json",
                "--export-theme",
                "out.json"
            ])
            .unwrap()[..],
            [
                Command::Show(View::Accounts),
                Command::Refresh,
                Command::SetClickThrough(true),
                Command::ImportTheme(inp),
                Command::ExportTheme(out),
            ] if inp.is_absolute() && out.is_absolute()
        ));
        assert!(parse(&["--import-theme"]).is_err());

        for (raw, expected) in [
            ("zh-CN", "zh-CN"),
            ("zh", "zh-CN"),
            ("chinese", "zh-CN"),
            ("zh-tw", "zh-TW"),
            ("zh-Hant", "zh-TW"),
            ("en", "en"),
            ("english", "en"),
            ("ja", "ja"),
            ("ko", "ko"),
            ("ru", "ru"),
            ("de", "de"),
            ("fr", "fr"),
            ("es", "es"),
            ("pt-BR", "pt-BR"),
            ("pt", "pt-BR"),
        ] {
            assert!(
                matches!(&parse(&["--language", raw]).unwrap()[..], [Command::SetLanguage(code)] if code == expected),
                "raw={raw} expected={expected}"
            );
        }
        assert!(parse(&["--language"]).is_err());
        assert!(parse(&["--language", "klingon"]).is_err());
        assert!(matches!(
            &parse(&["--reload-credits"]).unwrap()[..],
            [Command::ReloadCredits]
        ));

        let roundtrip: Vec<Command> = serde_json::from_str(
            &serde_json::to_string(&[
                Command::SetLanguage("ja".into()),
                Command::ReloadCredits,
            ])
            .unwrap(),
        )
        .unwrap();
        assert!(matches!(
            roundtrip.as_slice(),
            [Command::SetLanguage(code), Command::ReloadCredits] if code == "ja"
        ));
    }

    #[test]
    fn acknowledges_consecutive_clients_and_shutdown() {
        use std::sync::mpsc;

        let profile = Profile {
            instance: format!("AIQuotaDashboard_Native_Test_{}", std::process::id()),
            dir: env::temp_dir(),
        };
        let _primary = profile.acquire().unwrap().unwrap();
        assert!(profile.acquire().unwrap().is_none());
        let (quit, stopped) = mpsc::channel();
        profile
            .listen(
                |commands| match commands.as_slice() {
                    [Command::Tray | Command::Quit] => Ok(()),
                    _ => Err("unexpected command".into()),
                },
                move || quit.send(()).unwrap(),
            )
            .unwrap();
        assert!(profile.send(&[Command::Tray]).is_ok());
        assert_eq!(
            profile.send(&[Command::CloseWindow]),
            Err("unexpected command".into())
        );
        assert!(profile.send(&[Command::Tray]).is_ok());
        assert!(profile.send(&[Command::Quit]).is_ok());
        stopped.recv_timeout(Duration::from_secs(3)).unwrap();
    }
}
