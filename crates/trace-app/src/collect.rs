//! Measuring in the background: takes in what running programs send, without a window, and keeps
//! a short line about every run in a file. A live view gets the port while it needs it.

use std::collections::{BTreeMap, BTreeSet};
use std::fs::File;
use std::io;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::sync::mpsc::Receiver;
use std::thread;
use std::time::{Duration, Instant, SystemTime};

use anyhow::{Context, Result};
use serde_json::Value;
use trace_core::measure::Measure;
use trace_format::Ending;

use crate::args::DEFAULT_PORT;
use crate::measurements::{End, Measurements, line};
use crate::reports::{self, Place, Sender};
use crate::settings;
use crate::signals::{Signals, listen};
use crate::stream::{Message, News, Stream};
use crate::stutters::Recent;

/// How often the collector looks whether a live view wants the port or it should end.
const LOOK: Duration = Duration::from_millis(250);
/// How often runs that go on are written, so that a crash or a shutdown loses little.
const WRITE: Duration = Duration::from_secs(60);

/// Measures until [`stop`] is called. Returns at once if another process of this user does it, or
/// if the user has switched it off.
pub fn run() -> Result<()> {
    let signals = signals()?;
    let place = settings::file().map(|file| Place::new(&file, signals.folder()));
    collect(&signals, DEFAULT_PORT, Sender::new(place))
}

/// Ends the measuring in the background and waits until everything is written.
pub fn stop() -> Result<()> {
    signals()?.stop_collector()?;
    Ok(())
}

/// The program without a console, next to the one that runs.
fn program() -> io::Result<PathBuf> {
    let name = format!("timesaver{}", std::env::consts::EXE_SUFFIX);
    Ok(std::env::current_exe()?.with_file_name(name))
}

/// Whether the program for [`start`] is there. Someone may have copied only one of the two.
pub(crate) fn can_start() -> bool {
    program().is_ok_and(|program| program.is_file())
}

/// Starts the measuring as a program of its own, which goes on when this one ends. Another one
/// ends at once if there is one already.
pub(crate) fn start() -> io::Result<()> {
    let mut command = Command::new(program()?);
    command.arg("--collect");
    command.stdin(Stdio::null()).stdout(Stdio::null());
    let mut child = command.stderr(Stdio::null()).spawn()?;
    // Linux keeps something of a program that has ended until somebody asks how it went.
    thread::Builder::new()
        .name("collector".to_owned())
        .spawn(move || child.wait())?;
    Ok(())
}

fn signals() -> Result<Signals> {
    Signals::of_user().context("the system does not name a folder for the measurements")
}

/// A program that is connected.
struct Run {
    measure: Measure,
    recent: Recent,
    started: SystemTime,
    connected: Instant,
}

struct Collector {
    runs: BTreeMap<u32, Run>,
    file: Measurements,
    folder: PathBuf,
    /// Programs with a new stutter or crash that is in no report yet.
    problems: BTreeSet<String>,
    /// Whether something was measured that is not in the file.
    changed: bool,
    written: Instant,
}

/// The open port and what arrives there.
struct Receiving {
    stream: Stream,
    messages: Receiver<Message>,
}

impl Receiving {
    fn start(port: u16, lock: File) -> io::Result<Self> {
        let (listener, _) = listen(port, None)?;
        let (stream, messages) = Stream::receive(listener, Some(lock), Arc::new(|| {}))?;
        Ok(Self { stream, messages })
    }
}

fn collect(signals: &Signals, port: u16, mut sender: Sender) -> Result<()> {
    if signals.is_off() {
        return Ok(());
    }
    let folder = signals.folder();
    let lock = signals.become_collector();
    let lock = lock.with_context(|| format!("\"{}\" cannot be used", folder.display()))?;
    let Some(_lock) = lock else {
        return Ok(());
    };
    signals.forget_stop();
    let mut collector = Collector::new(folder.to_owned());
    let mut receiving: Option<Receiving> = None;
    let end = loop {
        if signals.stop_is_wanted() || signals.is_off() {
            break End::Stopped;
        }
        if signals.live_is_wanted() {
            if let Some(receiving) = receiving.take() {
                collector.finish(receiving, End::LiveView);
            }
        } else if receiving.is_none() {
            // Something else may have the port. Then it is tried again.
            receiving = signals
                .claim_port()
                .and_then(|lock| Receiving::start(port, lock).ok());
        }
        collector.take_for(LOOK, receiving.as_ref());
        if collector.changed && collector.written.elapsed() >= WRITE {
            collector.write();
        }
        sender.look();
    };
    if let Some(receiving) = receiving.take() {
        collector.finish(receiving, end);
    }
    signals.forget_stop();
    Ok(())
}

impl Collector {
    fn new(folder: PathBuf) -> Self {
        Self {
            runs: BTreeMap::new(),
            file: Measurements::open(&folder),
            folder,
            problems: BTreeSet::new(),
            changed: false,
            written: Instant::now(),
        }
    }

    /// Takes in what arrives during this time.
    fn take_for(&mut self, time: Duration, receiving: Option<&Receiving>) {
        let end = Instant::now() + time;
        loop {
            let left = end.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return;
            }
            let message = receiving.map(|from| from.messages.recv_timeout(left));
            match message {
                Some(Ok(message)) => self.take(message, None),
                // Nothing came, or nothing can come.
                _ => thread::sleep(end.saturating_duration_since(Instant::now())),
            }
        }
    }

    /// `stopping` is why the connections are being closed, if they are.
    fn take(&mut self, message: Message, stopping: Option<End>) {
        let Message::Program(id, news) = message else {
            // A program that is newer than this one cannot be measured.
            return;
        };
        match news {
            News::Connected => {
                let run = Run {
                    measure: Measure::default(),
                    recent: Recent::default(),
                    started: SystemTime::now(),
                    connected: Instant::now(),
                };
                self.runs.insert(id, run);
            }
            News::Chunk(chunk) => {
                if let Some(run) = self.runs.get_mut(&id) {
                    let new = run.measure.is_empty();
                    run.recent.add(&chunk);
                    run.measure.add(chunk);
                    if let Some(stutter) = run.measure.take_stutter() {
                        run.recent.stuttered(stutter);
                    }
                    let saved = run.recent.save(&self.folder, false, SystemTime::now());
                    let saved = saved.unwrap_or(false);
                    if saved {
                        self.problems.insert(run.program());
                    }
                    self.changed = true;
                    // So that a program is in the file soon after it has started.
                    if new && !run.measure.is_empty() || saved {
                        self.write();
                    }
                }
            }
            News::Ended(ending) => {
                let end = match (ending, stopping) {
                    (Ending::Clean, _) => End::Clean,
                    (_, Some(end)) => end,
                    (Ending::CutOff, None) => End::Sudden,
                    (Ending::Damaged, None) => End::Damaged,
                };
                if let Some(mut run) = self.runs.remove(&id)
                    && !run.measure.is_empty()
                {
                    // Without the recording there are still the numbers.
                    let saved = run.recent.save(&self.folder, true, SystemTime::now());
                    if saved.unwrap_or(false) || end == End::Sudden {
                        self.problems.insert(run.program());
                    }
                    self.file.add(run.line(end));
                    self.write();
                }
            }
        }
    }

    /// Closes the port and writes everything that has arrived.
    fn finish(&mut self, receiving: Receiving, end: End) {
        receiving.stream.finish();
        // Ends when all connections are closed.
        for message in &receiving.messages {
            self.take(message, Some(end));
        }
        // Waits until the port is free.
        drop(receiving.stream);
        self.write();
    }

    fn write(&mut self) {
        let running = self.runs.values().filter(|run| !run.measure.is_empty());
        let running: Vec<Value> = running.map(|run| run.line(End::Running)).collect();
        // If the disk is full, it is tried again later.
        let now = SystemTime::now();
        self.changed = self.file.write(&running, now).is_err();
        let (file, folder) = (&self.file, &self.folder);
        self.problems.retain(|program| {
            let report = file.report(program, &running, now);
            reports::store(folder, program, &report).is_err()
        });
        self.written = Instant::now();
    }
}

impl Run {
    /// The name as it stands in the file.
    fn program(&self) -> String {
        let line = self.line(End::Running);
        line["program"].as_str().unwrap_or_default().to_owned()
    }

    fn line(&self, end: End) -> Value {
        let connected = self.connected.elapsed();
        line(&self.measure.summary(), self.started, connected, end)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::net::{Ipv4Addr, SocketAddr, TcpListener};

    use trace_client::{Config, Session, frame_mark, zone};
    use trace_format::{Chunk, Event, EventBlock, EventKind, StringId, ThreadId, Timestamp};

    use super::*;
    use crate::output::tests::Folder;

    /// Runs a program until the collector has heard of it.
    fn program(port: u16) -> Session {
        let address = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let session = Session::connect(address, Config::default()).unwrap();
        session.handle().register_thread("Main");
        while !session.handle().is_connected() {
            thread::yield_now();
        }
        work();
        session
    }

    fn work() {
        for _ in 0..3 {
            zone!("Update");
            frame_mark!();
        }
    }

    /// How the runs in the file ended.
    fn ends(signals: &Signals) -> Vec<String> {
        let text = fs::read_to_string(signals.folder().join("measurements.jsonl"));
        let text = text.unwrap_or_default();
        let runs = text.lines().map(|line| {
            let run: Value = serde_json::from_str(line).unwrap();
            // The first part of a run may have no whole frame yet.
            if run["end"] != "running" {
                assert_eq!(run["frames"][0]["thread"], "Main", "{run}");
            }
            run["end"].as_str().unwrap().to_owned()
        });
        runs.collect()
    }

    fn wait_for(signals: &Signals, expected: &[&str]) {
        while ends(signals) != expected {
            thread::yield_now();
        }
    }

    #[test]
    fn a_stutter_leaves_a_recording_with_the_numbers() {
        let folder = Folder::new("collect-stutter");
        let mut collector = Collector::new(folder.0.clone());
        let mut news = |news| collector.take(Message::Program(1, news), None);
        news(News::Connected);
        let name = StringId(0);
        let mut time = 0_u64;
        for frame in 0..200 {
            // The last but one takes far too long.
            let work = if frame == 198 { 80 } else { 3 };
            let event = |ms, kind| Event {
                time: Timestamp(ms * 1_000_000),
                kind,
            };
            let events = vec![
                event(time, EventKind::FrameMark { name }),
                event(time, EventKind::ZoneBegin { name }),
                event(time + work, EventKind::ZoneEnd),
            ];
            time += work.max(16);
            news(News::Chunk(Chunk::Events(EventBlock {
                thread: ThreadId(0),
                dropped: 0,
                events,
            })));
        }
        let begun = EventKind::ZoneBegin { name };
        news(News::Chunk(Chunk::Events(EventBlock {
            thread: ThreadId(1),
            dropped: 0,
            events: vec![Event {
                time: Timestamp(time * 1_000_000),
                kind: begun,
            }],
        })));
        news(News::Ended(Ending::CutOff));
        let files = crate::stutters::list(&folder.0).unwrap();
        assert_eq!(files.len(), 1);
        assert_eq!(files[0].milliseconds, 80);
        let summary = fs::read_to_string(folder.0.join("summary.md")).unwrap();
        assert!(summary.contains("-80ms-"), "{summary}");
        let report = fs::read_to_string(folder.0.join("reports/Program-unknown.md")).unwrap();
        assert!(
            report.contains("-80ms-") && report.contains("## Ended suddenly"),
            "{report}"
        );
        assert!(
            report.contains("Thread 1 was doing: ?\n") && !report.contains("Thread 0 was"),
            "{report}"
        );
    }

    #[test]
    fn nothing_is_measured_after_it_was_switched_off() {
        let folder = Folder::new("collect-off");
        let signals = Signals::new(folder.0.clone());
        signals.switch(false, || Ok(())).unwrap();
        collect(&signals, 0, Sender::new(None)).unwrap();
        assert_eq!(folder.files(), 1);
    }

    #[test]
    fn it_measures_all_programs_and_makes_way_for_a_live_view() {
        let folder = Folder::new("collect");
        let signals = Signals::new(folder.0.join("deeper"));
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        assert!(!signals.has_collector() && !signals.stop_collector().unwrap());
        let copy = signals.clone();
        let collecting = thread::spawn(move || collect(&copy, port, Sender::new(None)));

        let (first, second) = (program(port), program(port));
        // Another one has nothing to do.
        collect(&signals, port, Sender::new(None)).unwrap();
        wait_for(&signals, &["running", "running"]);
        first.finish().unwrap();
        wait_for(&signals, &["clean", "running"]);

        let live = Stream::start(port, Some(&signals), Arc::new(|| {})).unwrap();
        wait_for(&signals, &["clean", "live_view"]);
        // The program goes over to the live view by itself, with the next thing it measures.
        while live
            .take_update()
            .is_none_or(|update| update.programs.is_empty())
        {
            work();
            // Not too much of it.
            thread::park_timeout(Duration::from_millis(1));
        }
        drop(live);
        second.finish().unwrap();

        let third = program(port);
        wait_for(&signals, &["clean", "live_view", "running"]);
        assert!(signals.stop_collector().unwrap());
        collecting.join().unwrap().unwrap();
        assert!(!signals.stop_is_wanted());
        let expected = ["clean", "live_view", "measuring_stopped"];
        assert_eq!(ends(&signals), expected);
        third.finish().unwrap();
        assert!(TcpListener::bind((Ipv4Addr::LOCALHOST, port)).is_ok());
    }
}
