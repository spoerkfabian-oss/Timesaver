//! The profiler on the command line. Without arguments it opens the window.

use std::process::ExitCode;

fn main() -> ExitCode {
    match trace_app::cli::run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error:#}");
            ExitCode::FAILURE
        }
    }
}
