// Prevents additional console window on Windows in release, DO NOT REMOVE!!
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::process::ExitCode;

/// With no argument this is the app, as it always was. With any, it is the command line
/// (`portreaper list`, `portreaper 3000`; WP-24), which never starts Tauri.
fn main() -> ExitCode {
    match portreaper_lib::cli::dispatch(std::env::args_os()) {
        Some(code) => code,
        None => {
            portreaper_lib::run();
            ExitCode::SUCCESS
        }
    }
}
