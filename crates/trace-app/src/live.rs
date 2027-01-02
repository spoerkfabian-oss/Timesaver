//! `trace-app live`: receives traces from running programs and sums up every second.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use anyhow::{Context, Result, bail};
use trace_core::live::{LiveStats, SecondReport};
use trace_core::size_of_names;
use trace_format::{Chunk, Ending, ReadError, TraceReader};

use crate::args::DEFAULT_PORT;
use crate::document::program_title;
use crate::format::{duration, one_line};
use crate::relay::Passing;
use crate::signals::{Signals, listen};
use crate::stream::{Beginning, HEADER_TIMEOUT, MAX_NAMES};

/// Settings of `trace-app live`.
#[derive(Debug, PartialEq)]
pub(crate) struct LiveOptions {
    pub(crate) port: u16,
    /// Each connection is saved: the first to this file, later ones with "-2", "-3", ….
    pub(crate) save: Option<PathBuf>,
    pub(crate) replace: bool,
    /// Stop after the first connection.
    pub(crate) once: bool,
}

/// Listens until stopped (or after one connection with `once`), printing to `out`.
///
/// One program is shown at a time; a program that connects meanwhile is turned away and tries
/// again a second later by itself.
pub(crate) fn run(options: &LiveOptions, out: &mut impl Write) -> Result<()> {
    if let Some(path) = &options.save
        && !options.replace
        && path.exists()
    {
        bail!(
            "\"{}\" already exists; choose another name or add --force to replace it",
            path.display()
        );
    }
    // The collector in the background only has the usual port.
    let signals = (options.port == DEFAULT_PORT)
        .then(Signals::of_user)
        .flatten();
    let (listener, _lock) = listen(options.port, signals.as_ref()).with_context(|| {
        format!(
            "port {} is in use; is another trace-app live running? Choose another with --port",
            options.port
        )
    })?;
    let port = listener.local_addr()?.port();
    writeln!(
        out,
        "Listening on 127.0.0.1:{port}. Start the program with profiling on. Ctrl+C stops."
    )?;
    out.flush()?;

    let busy = Arc::new(AtomicBool::new(false));
    let (connections, incoming) = mpsc::channel();
    let accepting = Arc::clone(&busy);
    thread::Builder::new()
        .name("accept".to_owned())
        .spawn(move || {
            for stream in listener.incoming() {
                // Dropping a stream closes it: that program is turned away.
                if let Ok(stream) = stream
                    && !accepting.swap(true, Ordering::AcqRel)
                    && connections.send(stream).is_err()
                {
                    break;
                }
            }
        })?;

    for number in 1.. {
        let stream = incoming.recv().context("no connection could be accepted")?;
        writeln!(out, "\nConnected (connection {number}).")?;
        let copy = match &options.save {
            Some(path) => {
                let path = numbered(path, number);
                match create(&path, options.replace) {
                    Ok(file) => {
                        writeln!(out, "Saving to \"{}\".", path.display())?;
                        Some((file, path))
                    }
                    Err(error) => {
                        writeln!(out, "Not saved: {error:#}")?;
                        None
                    }
                }
            }
            None => None,
        };
        let beginning = Beginning::new(Instant::now());
        stream.set_read_timeout(Some(HEADER_TIMEOUT))?;
        let relay = signals.as_ref().and_then(Signals::relay);
        let mut tee = Tee {
            input: Passing::new(
                Punctual {
                    input: &stream,
                    beginning: &beginning,
                },
                relay,
                || false,
            ),
            copy,
            error: None,
        };
        // From then on it may be silent for as long as it likes.
        let begun = || {
            beginning.has_proved();
            stream.set_read_timeout(None)
        };
        receive(&mut tee, begun, MAX_NAMES, out)?;
        if let Some((error, path)) = tee.error {
            writeln!(
                out,
                "WARNING: \"{}\" is incomplete: {error}. Is the disk full?",
                path.display()
            )?;
        }
        busy.store(false, Ordering::Release);
        if options.once {
            break;
        }
    }
    Ok(())
}

/// Reads one connection to its end. It is an error if it brings more than `max_names` bytes of
/// names, because these are kept. Calls `begun` once the input has proved to be a trace.
fn receive(
    input: impl Read,
    begun: impl FnOnce() -> io::Result<()>,
    max_names: usize,
    out: &mut impl Write,
) -> Result<()> {
    let mut stats = LiveStats::default();
    let mut reader = match TraceReader::new(input) {
        Ok(reader) => reader,
        Err(ReadError::Io(error))
            if matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
        {
            writeln!(
                out,
                "No trace arrived in time, so the connection was closed."
            )?;
            return Ok(());
        }
        Err(error) => {
            writeln!(out, "This was no trace ({error}).")?;
            return Ok(());
        }
    };
    begun()?;
    let mut names = 0;
    loop {
        match reader.next_chunk() {
            Ok(Some(chunk)) => {
                names += size_of_names(&chunk);
                if names > max_names {
                    print(out, &stats.finish())?;
                    // Not only this connection: the program would come back and send them all
                    // again, each time into a new file.
                    bail!(
                        "the program sends new names all the time; use the same few names for \
                         zones and threads, and start again"
                    );
                }
                if let Chunk::Program(program) = &chunk {
                    writeln!(out, "Program: {}", program_title(Some(program)))?;
                }
                print(out, &stats.add(chunk))?;
            }
            Ok(None) => break,
            Err(error) => {
                writeln!(out, "The trace is damaged ({error}).")?;
                break;
            }
        }
    }
    print(out, &stats.finish())?;
    let ending = match reader.ending() {
        Some(Ending::Clean) => "The program finished the recording.",
        _ => "The connection ended early (the program stopped or crashed).",
    };
    writeln!(out, "{ending}")?;
    out.flush()?;
    Ok(())
}

fn print(out: &mut impl Write, reports: &[SecondReport]) -> Result<()> {
    for report in reports {
        out.write_all(text(report).as_bytes())?;
    }
    out.flush()?;
    Ok(())
}

/// One second as text.
pub(crate) fn text(report: &SecondReport) -> String {
    let mut out = String::new();
    let head = format!("[{:>4} s]", report.second);
    let indent = " ".repeat(head.chars().count());
    let mut first = true;
    let mut line = |out: &mut String, body: String| {
        let prefix = if first { &head } else { &indent };
        first = false;
        let _ = writeln!(out, "{prefix} {body}");
    };
    if report.frames.is_empty() && report.top_zones.is_empty() {
        line(&mut out, "nothing recorded".to_owned());
    }
    for frame in &report.frames {
        let spikes = match frame.spikes {
            0 => String::new(),
            n => format!(
                "  {n} spike{} (> 1.5x median)",
                if n == 1 { "" } else { "s" }
            ),
        };
        line(
            &mut out,
            format!(
                "{} / {}: {} frame{}, median {}, max {}{spikes}",
                one_line(&frame.thread),
                one_line(&frame.series),
                frame.count,
                if frame.count == 1 { "" } else { "s" },
                duration(frame.median),
                duration(frame.max)
            ),
        );
    }
    if !report.top_zones.is_empty() {
        let zones: Vec<String> = report
            .top_zones
            .iter()
            .map(|zone| {
                format!(
                    "{} {} ({}x)",
                    one_line(&zone.name),
                    duration(zone.total),
                    zone.count
                )
            })
            .collect();
        line(&mut out, format!("Most time: {}", zones.join(", ")));
    }
    if !report.counters.is_empty() {
        let counters: Vec<String> = report
            .counters
            .iter()
            .map(|(name, value)| format!("{} = {value}", one_line(name)))
            .collect();
        line(&mut out, format!("Counters: {}", counters.join(", ")));
    }
    if report.dropped > 0 {
        line(
            &mut out,
            format!(
                "WARNING: {} events lost because a buffer was full",
                report.dropped
            ),
        );
    }
    out
}

/// `trace.trace`, then `trace-2.trace`, `trace-3.trace`, ….
fn numbered(path: &Path, number: u32) -> PathBuf {
    if number == 1 {
        return path.to_owned();
    }
    let mut name = path.file_stem().map(OsString::from).unwrap_or_default();
    name.push(format!("-{number}"));
    if let Some(extension) = path.extension() {
        name.push(".");
        name.push(extension);
    }
    path.with_file_name(name)
}

/// The file is written while the data arrives, so that a crash of either side keeps it.
fn create(path: &Path, replace: bool) -> Result<File> {
    let name = path.display();
    if replace && path.exists() && !path.is_file() {
        bail!("\"{name}\" is not a normal file; choose another name");
    }
    let mut options = OpenOptions::new();
    options.write(true);
    if replace {
        options.create(true).truncate(true);
    } else {
        options.create_new(true);
    }
    options.open(path).map_err(|error| match error.kind() {
        ErrorKind::AlreadyExists => anyhow::anyhow!(
            "\"{name}\" already exists; choose another name or add --force to replace it"
        ),
        _ => anyhow::Error::new(error).context(format!(
            "\"{name}\" could not be created; check that you may write to this folder"
        )),
    })
}

/// Reads only as long as the beginning does not take too long.
struct Punctual<'a, R> {
    input: R,
    beginning: &'a Beginning,
}

impl<R: Read> Read for Punctual<'_, R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        self.beginning.check()?;
        self.input.read(buffer)
    }
}

/// Hands on what it reads and keeps a copy in a file. A failing file stops the copy, not the
/// reading.
struct Tee<R> {
    input: R,
    copy: Option<(File, PathBuf)>,
    error: Option<(io::Error, PathBuf)>,
}

impl<R: Read> Read for Tee<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.input.read(buffer)?;
        if let Some((file, _)) = &mut self.copy
            && let Err(error) = file.write_all(&buffer[..count])
            && let Some((_, path)) = self.copy.take()
        {
            self.error = Some((error, path));
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trace_core::live::{FrameLine, ZoneLine};

    #[test]
    fn later_connections_get_numbered_names() {
        let names = [1, 2, 3].map(|n| numbered(Path::new("out/run.trace"), n));
        let expected = ["out/run.trace", "out/run-2.trace", "out/run-3.trace"];
        assert_eq!(names, expected.map(PathBuf::from));
        assert_eq!(numbered(Path::new("run"), 2), PathBuf::from("run-2"));
    }

    #[test]
    fn a_second_reads_like_a_short_note() {
        let report = SecondReport {
            second: 7,
            frames: vec![FrameLine {
                series: "Frame".to_owned(),
                thread: "Main".to_owned(),
                count: 60,
                median: 16_670_000,
                max: 41_000_000,
                spikes: 1,
            }],
            top_zones: vec![ZoneLine {
                name: "Render".to_owned(),
                total: 600_000_000,
                count: 60,
            }],
            counters: vec![("Draw calls".to_owned(), 1250.0)],
            dropped: 4,
        };
        assert_eq!(
            text(&report),
            "[   7 s] Main / Frame: 60 frames, median 16.67 ms, max 41.00 ms  1 spike (> 1.5x median)\n\
             \x20        Most time: Render 600.00 ms (60x)\n\
             \x20        Counters: Draw calls = 1250\n\
             \x20        WARNING: 4 events lost because a buffer was full\n"
        );
        let empty = SecondReport::default();
        assert_eq!(text(&empty), "[   0 s] nothing recorded\n");
    }

    #[test]
    fn names_cannot_give_commands_to_the_terminal() {
        let evil = "\u{1b}[2J\u{9b}1m\rname";
        let report = SecondReport {
            frames: vec![FrameLine {
                series: evil.to_owned(),
                thread: evil.to_owned(),
                count: 1,
                median: 1,
                max: 1,
                spikes: 0,
            }],
            top_zones: vec![ZoneLine {
                name: evil.to_owned(),
                total: 1,
                count: 1,
            }],
            counters: vec![(evil.to_owned(), 1.0)],
            ..SecondReport::default()
        };
        let is_command = |letter: char| letter.is_control() && letter != '\n';
        assert!(!text(&report).contains(is_command));
    }

    #[test]
    fn a_failing_copy_does_not_stop_the_reading() {
        let folder = std::env::temp_dir().join(format!("trace-app-tee-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("copy.trace");
        // A file opened for reading only refuses every write.
        std::fs::write(&path, "").unwrap();
        let file = File::open(&path).unwrap();
        let mut tee = Tee {
            input: &b"some bytes"[..],
            copy: Some((file, path.clone())),
            error: None,
        };
        let mut read = Vec::new();
        tee.read_to_end(&mut read).unwrap();
        assert_eq!(read, b"some bytes");
        assert!(tee.copy.is_none());
        assert_eq!(tee.error.map(|(_, path)| path), Some(path));
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn something_that_is_no_trace_is_reported() {
        let mut out = Vec::new();
        let begun = || panic!("this was no trace");
        receive(&b"GET / HTTP/1.1\r\n\r\n"[..], begun, MAX_NAMES, &mut out).unwrap();
        assert!(String::from_utf8(out).unwrap().contains("no trace"));
    }

    #[test]
    fn a_trace_that_begins_too_slowly_is_given_up() {
        let trace = include_bytes!("../../trace-format/tests/data/v1.trace");
        let beginning = Beginning::new(Instant::now() - HEADER_TIMEOUT);
        let input = Punctual {
            input: &trace[..],
            beginning: &beginning,
        };
        let mut out = Vec::new();
        receive(input, || panic!("too late"), MAX_NAMES, &mut out).unwrap();
        assert!(String::from_utf8(out).unwrap().contains("in time"));
    }

    #[test]
    fn too_many_names_are_an_error() {
        let trace = include_bytes!("../../trace-format/tests/data/v1.trace");
        let receive = |max_names| receive(&trace[..], || Ok(()), max_names, &mut Vec::new());
        let error = receive(0).unwrap_err().to_string();
        assert!(error.contains("new names all the time"), "{error}");
        assert!(receive(MAX_NAMES).is_ok());
    }

    #[test]
    fn the_start_of_a_trace_is_announced_once() {
        let trace = include_bytes!("../../trace-format/tests/data/v1.trace");
        let mut lifted = 0;
        let begun = || {
            lifted += 1;
            Ok(())
        };
        receive(&trace[..], begun, MAX_NAMES, &mut Vec::new()).unwrap();
        assert_eq!(lifted, 1);
    }
}
