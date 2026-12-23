//! The profiler program. Until the window arrives in phase 2 it works on the command line.

mod args;
mod output;
mod report;

use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result};
use trace_core::demo::{DemoConfig, write_demo};
use trace_core::load_file;

use args::Command;

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("Error: {error:#}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<()> {
    let text = match args::parse(std::env::args_os().skip(1))? {
        Command::Help => args::HELP.to_owned(),
        Command::Demo {
            path,
            config,
            replace,
        } => create_demo(&path, config, replace)?,
        Command::Stats { path } => {
            let trace = load_file(&path).with_context(|| format!("\"{}\"", path.display()))?;
            report::report(&trace)
        }
    };
    match std::io::stdout().write_all(text.as_bytes()) {
        // The reader, such as `head`, has seen enough.
        Err(error) if error.kind() == ErrorKind::BrokenPipe => Ok(()),
        result => result.context("the result could not be printed"),
    }
}

fn create_demo(path: &Path, config: DemoConfig, replace: bool) -> Result<String> {
    output::create_file(path, replace, |file| {
        write_demo(file, config)?;
        Ok(())
    })?;
    Ok(format!(
        "Created \"{}\" with {} frames.\nNow use the stats command with this file.\n",
        path.display(),
        config.frames
    ))
}
