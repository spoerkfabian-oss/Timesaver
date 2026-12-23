//! The profiler program. Until the window arrives in phase 2 it works on the command line.

mod args;
mod report;

use std::fs::{File, OpenOptions};
use std::io::{ErrorKind, Write};
use std::path::Path;
use std::process::ExitCode;

use anyhow::{Context, Result, bail};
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
            let trace = load_file(&path).with_context(|| path.display().to_string())?;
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
    let name = path.display();
    let file = if replace {
        File::create(path)
    } else {
        OpenOptions::new().write(true).create_new(true).open(path)
    };
    let file = match file {
        Err(error) if error.kind() == ErrorKind::AlreadyExists => {
            bail!("{name} already exists; choose another name or add --force to replace it")
        }
        file => file.with_context(|| format!("{name} could not be created"))?,
    };
    write_demo(file, config).with_context(|| name.to_string())?;
    Ok(format!(
        "Created {name} with {} frames.\nTo look at it: trace-app stats {name}\n",
        config.frames
    ))
}
