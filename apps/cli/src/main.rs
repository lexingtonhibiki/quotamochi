mod commands;
#[cfg(windows)]
mod uninstall;

fn main() -> std::process::ExitCode {
    commands::run()
}
