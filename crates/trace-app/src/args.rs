//! The command line.

use std::ffi::OsString;
use std::path::PathBuf;

use anyhow::{Context, Result, bail};
use trace_core::demo::{DemoConfig, MAX_FRAMES};

use crate::live::LiveOptions;

/// The port of `trace-app live` unless `--port` says otherwise; programs connect to it.
pub(crate) const DEFAULT_PORT: u16 = 47800;

pub(crate) const HELP: &str = "\
Usage:
  trace-app [view [FILE]]
      Open the window, with a trace if a file is given.
  trace-app demo FILE [--frames N] [--seed N] [--force]
      Create a demo trace. --force replaces an existing file.
  trace-app stats FILE
      Show frame times and the top time consumers of a trace.
  trace-app live [--port N] [--save FILE] [--force] [--once]
      Wait for programs that stream their trace (default port 47800) and sum up
      every second. --save keeps each connection (FILE, FILE-2, ...); --force
      replaces existing files; --once stops after the first connection.
  trace-app --remote-control
      Run without a screen and take commands from the standard input.
      Send \"help\" to list them.
";

#[derive(Debug, PartialEq)]
pub(crate) enum Command {
    Help,
    View {
        path: Option<PathBuf>,
    },
    RemoteControl,
    Demo {
        path: PathBuf,
        config: DemoConfig,
        replace: bool,
    },
    Stats {
        path: PathBuf,
    },
    Live(LiveOptions),
}

/// Understands the arguments after the program name.
pub(crate) fn parse(args: impl IntoIterator<Item = OsString>) -> Result<Command> {
    let mut args = args.into_iter();
    let Some(command) = args.next() else {
        return Ok(Command::View { path: None });
    };
    let command = match command.to_str() {
        Some("help" | "--help" | "-h") => return Ok(Command::Help),
        Some("--remote-control") => return Ok(Command::RemoteControl),
        Some("live") => return parse_live(args),
        Some("view") => Kind::View,
        Some("demo") => Kind::Demo,
        Some("stats") => Kind::Stats,
        _ => bail!("unknown command {}\n\n{HELP}", command.display()),
    };

    let mut path = None;
    let mut config = DemoConfig::default();
    let mut replace = false;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--help" | "-h") => return Ok(Command::Help),
            Some("--force") if command == Kind::Demo => replace = true,
            Some("--seed") if command == Kind::Demo => config.seed = number("--seed", args.next())?,
            Some("--frames") if command == Kind::Demo => {
                let frames = number("--frames", args.next())?;
                if !(1..=u64::from(MAX_FRAMES)).contains(&frames) {
                    bail!("--frames must be between 1 and {MAX_FRAMES}");
                }
                config.frames = frames as u32;
            }
            Some(option) if option.starts_with('-') => bail!("unknown option {option}\n\n{HELP}"),
            _ if path.is_some() => bail!("only one file is allowed\n\n{HELP}"),
            _ => path = Some(PathBuf::from(arg)),
        }
    }
    let path = path.filter(|path| !path.as_os_str().is_empty());
    if command == Kind::View {
        return Ok(Command::View { path });
    }
    let path = path.with_context(|| format!("the file name is missing\n\n{HELP}"))?;
    Ok(if command == Kind::Demo {
        Command::Demo {
            path,
            config,
            replace,
        }
    } else {
        Command::Stats { path }
    })
}

#[derive(Clone, Copy, PartialEq)]
enum Kind {
    View,
    Demo,
    Stats,
}

fn parse_live(args: impl Iterator<Item = OsString>) -> Result<Command> {
    let mut args = args;
    let mut options = LiveOptions {
        port: DEFAULT_PORT,
        save: None,
        replace: false,
        once: false,
    };
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--help" | "-h") => return Ok(Command::Help),
            Some("--force") => options.replace = true,
            Some("--once") => options.once = true,
            Some("--port") => {
                let port = number("--port", args.next())?;
                // 0 lets the system choose, which tests use.
                options.port = u16::try_from(port).context("--port must be at most 65535")?;
            }
            Some("--save") => {
                let path = args.next().filter(|path| !path.is_empty());
                options.save = Some(PathBuf::from(path.context("--save needs a file name")?));
            }
            _ => bail!("unknown option {}\n\n{HELP}", arg.display()),
        }
    }
    Ok(Command::Live(options))
}

fn number(option: &str, value: Option<OsString>) -> Result<u64> {
    value
        .and_then(|value| value.to_str()?.parse().ok())
        .with_context(|| format!("{option} needs a whole number"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse_text(line: &str) -> Result<Command> {
        parse(line.split_whitespace().map(OsString::from))
    }

    #[test]
    fn understands_all_commands() {
        let view = |path| Command::View { path };
        assert_eq!(parse_text("").unwrap(), view(None));
        assert_eq!(parse_text("view").unwrap(), view(None));
        let file = Some("a.trace".into());
        assert_eq!(parse_text("view a.trace").unwrap(), view(file));
        let remote = parse_text("--remote-control").unwrap();
        assert_eq!(remote, Command::RemoteControl);
        assert_eq!(parse_text("demo --help").unwrap(), Command::Help);
        let stats = Command::Stats {
            path: "a.trace".into(),
        };
        assert_eq!(parse_text("stats a.trace").unwrap(), stats);
        let demo = |frames, seed, replace| Command::Demo {
            path: "a.trace".into(),
            config: DemoConfig { seed, frames },
            replace,
        };
        assert_eq!(parse_text("demo a.trace").unwrap(), demo(600, 1, false));
        let live = |port, save: Option<&str>, replace, once| {
            Command::Live(LiveOptions {
                port,
                save: save.map(PathBuf::from),
                replace,
                once,
            })
        };
        assert_eq!(parse_text("live").unwrap(), live(47800, None, false, false));
        assert_eq!(
            parse_text("live --port 0 --save a.trace --force --once").unwrap(),
            live(0, Some("a.trace"), true, true)
        );
        assert_eq!(
            parse_text("demo --seed 9 a.trace --force --frames 36000").unwrap(),
            demo(36_000, 9, true)
        );
    }

    #[test]
    fn explains_mistakes() {
        for (line, message) in [
            ("open a", "unknown command"),
            ("demo", "file name is missing"),
            ("stats a b", "only one file"),
            ("stats a --force", "unknown option --force"),
            ("demo a --seed", "--seed needs a whole number"),
            ("demo a --seed x", "--seed needs a whole number"),
            ("demo a --frames 0", "between 1 and"),
            ("demo a --frames 36001", "between 1 and"),
            ("live --port 70000", "at most 65535"),
            ("live --port", "--port needs a whole number"),
            ("live --save", "--save needs a file name"),
            ("live a.trace", "unknown option a.trace"),
        ] {
            let error = parse_text(line).unwrap_err().to_string();
            assert!(error.contains(message), "{line}: {error}");
        }
        assert!(parse(["stats", ""].map(OsString::from)).is_err());
    }
}
