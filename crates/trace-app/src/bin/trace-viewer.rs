//! The profiler window without a console, for double-clicking. An argument is a file to open.

#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::process::ExitCode;

fn main() -> ExitCode {
    let file = std::env::args_os().nth(1).map(PathBuf::from);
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
