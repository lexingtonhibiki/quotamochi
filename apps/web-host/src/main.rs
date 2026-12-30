#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(windows)]
mod credits;
#[cfg(windows)]
mod windows;

#[cfg(any(not(windows), test))]
mod standalone_core;
#[cfg(any(not(windows), test))]
mod unix_backend;
#[cfg(not(windows))]
mod unix;

fn main() -> std::process::ExitCode {
    #[cfg(windows)]
    let result = if matches!(
        std::env::args().nth(1).as_deref(),
        Some("--credit-grants" | "--credit-reader")
    ) {
        credits::run()
    } else {
        windows::run()
    };

    #[cfg(not(windows))]
    let result = unix::run();

    match result {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
