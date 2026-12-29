use std::{
    io::{self, BufReader},
    os::windows::process::CommandExt,
    process::{Child, Command, Stdio},
    sync::mpsc::{self, SyncSender},
    thread,
};

use quota_core::dashboard::{HostMessage, Reply, Startup};
use quota_win::web::{self, HostJob};

pub struct Dashboard {
    child: Child,
    replies: SyncSender<Reply>,
    _job: HostJob,
    pub generation: u64,
    pub ready: bool,
    pub owner: Option<u64>,
}

impl Dashboard {
    pub fn start(
        startup: Startup,
        generation: u64,
        receive: impl Fn(Option<HostMessage>) -> bool + Send + 'static,
    ) -> io::Result<Self> {
        let mut executable = std::env::current_exe()?;
        executable.set_file_name(web::HOST_EXE);
        let mut command = host_command(executable);
        let mut child = command.spawn()?;
        // It waits for the startup message before creating its WebView.
        let job = match HostJob::attach(&child) {
            Ok(job) => job,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        let mut input = child.stdin.take().expect("piped host stdin");
        let output = child.stdout.take().expect("piped host stdout");
        let (replies, outbox) = mpsc::sync_channel(16);
        thread::Builder::new()
            .name("dashboard-read".into())
            .spawn(move || {
                let mut output = BufReader::new(output);
                while let Ok(Some(message)) = web::read_json(&mut output, web::REQUEST_LIMIT) {
                    if !receive(Some(message)) {
                        return;
                    }
                }
                receive(None);
            })?;
        thread::Builder::new()
            .name("dashboard-write".into())
            .spawn(move || {
                if web::write_json(&mut input, &startup).is_ok() {
                    while let Ok(reply) = outbox.recv() {
                        if web::write_json(&mut input, &reply).is_err() {
                            break;
                        }
                    }
                }
            })?;
        Ok(Self {
            child,
            replies,
            _job: job,
            generation,
            ready: false,
            owner: None,
        })
    }

    pub fn send(&self, reply: Reply) -> bool {
        self.replies.try_send(reply).is_ok()
    }

    pub fn running(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}

pub fn host_command(executable: std::path::PathBuf) -> Command {
    let mut command = Command::new(executable);
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(0x08000000)
        .env_clear();
    // The renderer needs the profile path and standard Windows directories, never provider keys.
    for key in [
        "SystemRoot",
        "WINDIR",
        "TEMP",
        "TMP",
        "LOCALAPPDATA",
        "APPDATA",
        "USERPROFILE",
        "ProgramFiles",
        "ProgramFiles(x86)",
        "ProgramData",
        "SYSTEMDRIVE",
    ] {
        if let Some(value) = std::env::var_os(key) {
            command.env(key, value);
        }
    }
    command
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn host_command_is_strictly_env_isolated() {
        const ALLOWED: &[&str] = &[
            "SystemRoot",
            "WINDIR",
            "TEMP",
            "TMP",
            "LOCALAPPDATA",
            "APPDATA",
            "USERPROFILE",
            "ProgramFiles",
            "ProgramFiles(x86)",
            "ProgramData",
            "SYSTEMDRIVE",
        ];
        let cmd = host_command(PathBuf::from(r"C:\Tools\quotamochi-web-host.exe"));
        let envs: Vec<_> = cmd.get_envs().collect();
        assert!(
            envs.iter().all(|(k, v)| {
                v.is_some()
                    && k.to_str()
                        .is_some_and(|name| ALLOWED.contains(&name))
            }),
            "unexpected env forwarded to web-host: {envs:?}"
        );
        for forbidden in ["OPENAI_API_KEY", "DEEPSEEK_API_KEY", "ANTHROPIC_API_KEY"] {
            assert!(
                !envs
                    .iter()
                    .any(|(k, _)| k.to_string_lossy().eq_ignore_ascii_case(forbidden)),
                "secret env {forbidden} must never be forwarded"
            );
        }
    }
}
