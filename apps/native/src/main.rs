#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(not(windows))]
fn main() {
    eprintln!("The QuotaMochi desktop requires Windows. Use the quotamochi desktop app or aqd CLI on macOS and Linux.");
    std::process::exit(1);
}

#[cfg(windows)]
mod agent_source;
#[cfg(windows)]
mod app;
#[cfg(windows)]
mod appearance;
#[cfg(windows)]
mod balance_motion;
#[cfg(windows)]
mod effects;
#[cfg(windows)]
mod i18n;
#[cfg(windows)]
mod model;
#[cfg(windows)]
mod renderer;
#[cfg(windows)]
mod software;
#[cfg(windows)]
mod ui;
#[cfg(windows)]
mod updates;
#[cfg(windows)]
mod usage_history;
#[cfg(windows)]
mod web_dashboard;
#[cfg(windows)]
mod widget_input;

#[cfg(windows)]
fn main() -> std::process::ExitCode {
    match app::run() {
        Ok(()) => std::process::ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            std::process::ExitCode::FAILURE
        }
    }
}
