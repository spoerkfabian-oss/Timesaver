//! The profiler window without a console, for double-clicking. An argument is a file to open.
//! `--collect` measures in the background instead, and `--collect-stop` ends that.

#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let argument = std::env::args_os().nth(1);
    let background = match argument.as_ref().and_then(|argument| argument.to_str()) {
        Some("--collect") => Some(trace_app::collect::run()),
        Some("--collect-stop") => Some(trace_app::collect::stop()),
        _ => None,
    };
    if let Some(result) = background {
        // Nobody sits in front of it, so there is no window with the error.
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(error) => {
                eprintln!("Error: {error:#}");
                ExitCode::FAILURE
            }
        };
    }
    let file = argument.map(PathBuf::from);
    match trace_app::window::run(file) {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            // There is no console to print to.
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title(trace_app::window::TITLE)
                .set_description(format!("The window could not be opened: {error:#}"))
                .show();
            ExitCode::FAILURE
        }
    }
}
