#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {}

#[cfg(windows)]
mod windows;
#[cfg(windows)]
mod credits;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    let result = if matches!(
        std::env::args().nth(1).as_deref(),
        Some("--credit-grants" | "--credit-reader")
    ) {
        credits::run()
    } else {
        windows::run()
    };
    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
