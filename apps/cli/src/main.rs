mod commands;
mod credits;
mod query;
#[cfg(windows)]
mod uninstall;

fn main() -> std::process::ExitCode {
    commands::run()
}
