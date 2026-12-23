//! `trace-app live`: receives traces from running programs and sums up every second.

use std::ffi::OsString;
use std::fmt::Write as _;
use std::fs::{File, OpenOptions};
use std::io::{self, ErrorKind, Read, Write};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use trace_core::live::{LiveStats, SPIKE_FACTOR, SecondReport};
use trace_format::{Ending, TraceReader};

use crate::report::duration;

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
pub(crate) fn run(options: &LiveOptions, out: &mut impl Write) -> Result<()> {
    // Only this computer may connect: traces show what a program does.
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, options.port)).with_context(|| {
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
    for number in 1.. {
        let (stream, _) = listener
            .accept()
            .context("no connection could be accepted")?;
        writeln!(out, "\nConnected (connection {number}).")?;
        let file = match &options.save {
            Some(path) => {
                let path = numbered(path, number);
                let file = create(&path, options.replace)?;
                writeln!(out, "Saving to \"{}\".", path.display())?;
                Some(file)
            }
            None => None,
        };
        receive(
            Tee {
                input: stream,
                copy: file,
            },
            out,
        )?;
        if options.once {
            break;
        }
    }
    Ok(())
}

/// Reads one connection to its end.
fn receive(input: impl Read, out: &mut impl Write) -> Result<()> {
    let mut stats = LiveStats::default();
    let mut reader = match TraceReader::new(input) {
        Ok(reader) => reader,
        Err(error) => {
            writeln!(out, "This was no trace ({error}).")?;
            return Ok(());
        }
    };
    loop {
        match reader.next_chunk() {
            Ok(Some(chunk)) => print(out, &stats.add(chunk))?,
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
                "  {n} spike{} (> {SPIKE_FACTOR}x median)",
                if n == 1 { "" } else { "s" }
            ),
        };
        line(
            &mut out,
            format!(
                "{} / {}: {} frame{}, median {}, max {}{spikes}",
                frame.thread,
                frame.series,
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
            .map(|zone| format!("{} {} ({}x)", zone.name, duration(zone.total), zone.count))
            .collect();
        line(&mut out, format!("Most time: {}", zones.join(", ")));
    }
    if !report.counters.is_empty() {
        let counters: Vec<String> = report
            .counters
            .iter()
            .map(|(name, value)| format!("{name} = {value}"))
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

/// Hands on what it reads and keeps a copy in a file.
struct Tee<R> {
    input: R,
    copy: Option<File>,
}

impl<R: Read> Read for Tee<R> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        let count = self.input.read(buffer)?;
        if let Some(file) = &mut self.copy {
            file.write_all(&buffer[..count])?;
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
            "[   7 s] Main / Frame: 60 frames, median 16.67 ms, max 41.00 ms  1 spike (> 2x median)\n\
             \x20        Most time: Render 600.00 ms (60x)\n\
             \x20        Counters: Draw calls = 1250\n\
             \x20        WARNING: 4 events lost because a buffer was full\n"
        );
        let empty = SecondReport::default();
        assert_eq!(text(&empty), "[   0 s] nothing recorded\n");
    }

    #[test]
    fn something_that_is_no_trace_is_reported() {
        let mut out = Vec::new();
        receive(&b"GET / HTTP/1.1\r\n\r\n"[..], &mut out).unwrap();
        assert!(String::from_utf8(out).unwrap().contains("no trace"));
    }
}
