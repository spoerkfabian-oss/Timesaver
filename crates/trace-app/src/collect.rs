//! Measuring in the background: takes in what running programs send, without a window, and keeps
//! a short line about every run in a file. A live view gets the port while it needs it.

use std::collections::BTreeMap;
use std::fs::File;
use std::io;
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
use crate::signals::{Signals, listen};
use crate::stream::{Message, News, Stream};

/// How often the collector looks whether a live view wants the port or it should end.
const LOOK: Duration = Duration::from_millis(250);
/// How often runs that go on are written, so that a crash or a shutdown loses little.
const WRITE: Duration = Duration::from_secs(60);

/// Measures until [`stop`] is called. Returns at once if another process of this user does it.
pub fn run() -> Result<()> {
    collect(&signals()?, DEFAULT_PORT)
}

/// Ends the measuring in the background and waits until everything is written.
pub fn stop() -> Result<()> {
    signals()?.stop_collector()?;
    Ok(())
}

fn signals() -> Result<Signals> {
    Signals::of_user().context("the system does not name a folder for the measurements")
}

/// A program that is connected.
struct Run {
    measure: Measure,
    started: SystemTime,
}

struct Collector {
    runs: BTreeMap<u32, Run>,
    file: Measurements,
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

fn collect(signals: &Signals, port: u16) -> Result<()> {
    let folder = signals.folder();
    let lock = signals.become_collector();
    let lock = lock.with_context(|| format!("\"{}\" cannot be used", folder.display()))?;
    let Some(_lock) = lock else {
        return Ok(());
    };
    signals.forget_stop();
    let mut collector = Collector {
        runs: BTreeMap::new(),
        file: Measurements::open(folder),
        changed: false,
        written: Instant::now(),
    };
    let mut receiving: Option<Receiving> = None;
    let end = loop {
        if signals.stop_is_wanted() {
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
    };
    if let Some(receiving) = receiving.take() {
        collector.finish(receiving, end);
    }
    signals.forget_stop();
    Ok(())
}

impl Collector {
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
                    started: SystemTime::now(),
                };
                self.runs.insert(id, run);
            }
            News::Chunk(chunk) => {
                if let Some(run) = self.runs.get_mut(&id) {
                    let new = run.measure.is_empty();
                    run.measure.add(chunk);
                    self.changed = true;
                    // So that a program is in the file soon after it has started.
                    if new && !run.measure.is_empty() {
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
                if let Some(run) = self.runs.remove(&id)
                    && !run.measure.is_empty()
                {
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
        self.changed = self.file.write(&running, SystemTime::now()).is_err();
        self.written = Instant::now();
    }
}

impl Run {
    fn line(&self, end: End) -> Value {
        line(&self.measure.summary(), self.started, end)
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::net::{Ipv4Addr, SocketAddr, TcpListener};

    use trace_client::{Config, Session, frame_mark, zone};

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
    fn it_measures_all_programs_and_makes_way_for_a_live_view() {
        let folder = Folder::new("collect");
        let signals = Signals::new(folder.0.join("deeper"));
        let free = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let port = free.local_addr().unwrap().port();
        drop(free);
        assert!(!signals.has_collector() && !signals.stop_collector().unwrap());
        let copy = signals.clone();
        let collecting = thread::spawn(move || collect(&copy, port));

        let (first, second) = (program(port), program(port));
        // Another one has nothing to do.
        collect(&signals, port).unwrap();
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
