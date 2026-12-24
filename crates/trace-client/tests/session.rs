//! Whole recordings through the public API.

use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::mpsc::channel;
use std::sync::{Arc, Mutex};
use std::thread;

use trace_client::{Config, Name, Session, ThreadToken, begin_zone, frame_mark, zone};
use trace_format::{Chunk, Ending, EventKind, StringId, ThreadId, TraceReader};

/// An output that can be looked at after the session is gone.
#[derive(Clone, Default)]
struct SharedOutput(Arc<Mutex<Vec<u8>>>);

impl Write for SharedOutput {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(bytes)
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

fn read(bytes: &[u8]) -> (Vec<Chunk>, Ending) {
    let mut reader = TraceReader::new(bytes).unwrap();
    let chunks = std::iter::from_fn(|| reader.next_chunk().unwrap()).collect();
    (chunks, reader.ending().unwrap())
}

#[test]
fn several_threads_end_up_in_one_file() {
    let path = std::env::temp_dir().join(format!("trace-client-{}.trace", std::process::id()));
    let session = Session::start(&path).unwrap();
    let workers: Vec<_> = (0..4)
        .map(|worker| {
            let handle = session.handle().clone();
            thread::spawn(move || {
                handle.register_thread(&format!("Worker {worker}"));
                let name = Name::intern(&format!("Job {worker}"), None);
                for _ in 0..10_000 {
                    let _guard = begin_zone(name);
                    frame_mark!();
                }
            })
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
    session.finish().unwrap();
    let bytes = fs::read(&path).unwrap();
    fs::remove_file(&path).unwrap();

    let (chunks, ending) = read(&bytes);
    assert_eq!(ending, Ending::Clean);
    let mut threads = 0;
    let mut begins = 0;
    for chunk in chunks {
        match chunk {
            Chunk::Threads(new) => threads += new.len(),
            Chunk::Events(block) => {
                assert_eq!(block.dropped, 0);
                begins += block
                    .events
                    .iter()
                    .filter(|event| matches!(event.kind, EventKind::ZoneBegin { .. }))
                    .count();
            }
            _ => {}
        }
    }
    assert_eq!((threads, begins), (4, 40_000));
}

#[test]
fn zones_stay_balanced_while_a_small_buffer_overflows() {
    let output = SharedOutput::default();
    let config = Config {
        events_per_thread: 16,
    };
    let session = Session::start_with(output.clone(), config).unwrap();
    session.handle().register_thread("Main");
    for _ in 0..200_000 {
        zone!("outer");
        zone!("middle");
        frame_mark!();
        zone!("inner");
    }
    session.finish().unwrap();

    let (chunks, ending) = read(&output.0.lock().unwrap());
    assert_eq!(ending, Ending::Clean);
    let (mut depth, mut dropped) = (0, 0);
    for chunk in chunks {
        let Chunk::Events(block) = chunk else {
            continue;
        };
        dropped += block.dropped;
        for event in block.events {
            match event.kind {
                EventKind::ZoneBegin { .. } => depth += 1,
                EventKind::ZoneEnd => depth -= 1,
                _ => {}
            }
            assert!((0..=3).contains(&depth));
        }
    }
    assert_eq!(depth, 0);
    assert!(dropped > 0);
}

#[test]
fn dropping_a_session_finishes_the_trace() {
    let output = SharedOutput::default();
    let session = Session::start_with(output.clone(), Config::default()).unwrap();
    let handle = session.handle().clone();
    handle.register_thread("Main");
    zone!("still open");
    drop(session);
    frame_mark!();
    handle.register_thread("Too late");

    let (chunks, ending) = read(&output.0.lock().unwrap());
    assert_eq!(ending, Ending::Clean);
    let events: Vec<_> = chunks
        .iter()
        .filter_map(|chunk| match chunk {
            Chunk::Events(block) => Some(block.events.len()),
            _ => None,
        })
        .collect();
    assert_eq!(events, [1]);
}

#[test]
fn a_file_that_cannot_be_created_is_an_error() {
    assert!(Session::start(std::env::temp_dir()).is_err());
}

#[test]
fn a_live_session_streams_a_whole_trace_to_a_viewer() {
    use std::io::Read;

    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let session = Session::connect(listener.local_addr().unwrap(), Config::default()).unwrap();
    let (mut viewer, _) = listener.accept().unwrap();
    while !session.handle().is_connected() {
        thread::yield_now();
    }
    let handle = session.handle().clone();
    let worker = thread::spawn(move || {
        handle.register_thread("Audio");
        for _ in 0..1_000 {
            zone!("Block");
            frame_mark!("Audio block");
        }
    });
    worker.join().unwrap();
    session.finish().unwrap();
    let mut bytes = Vec::new();
    viewer.read_to_end(&mut bytes).unwrap();

    let (chunks, ending) = read(&bytes);
    assert_eq!(ending, Ending::Clean);
    let mut threads = Vec::new();
    let mut begins = 0;
    for chunk in &chunks {
        match chunk {
            Chunk::Threads(new) => threads.extend(new.iter().map(|t| t.name.clone())),
            Chunk::Events(block) => {
                begins += block
                    .events
                    .iter()
                    .filter(|event| matches!(event.kind, EventKind::ZoneBegin { .. }))
                    .count();
            }
            _ => {}
        }
    }
    assert_eq!(threads, ["Audio"]);
    assert_eq!(begins, 1_000);
}

#[test]
fn a_live_session_without_a_viewer_keeps_the_program_running() {
    // A free port: bound once, then let go.
    let address = TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap();
    let session = Session::connect(address, Config::default()).unwrap();
    session.handle().register_thread("Main");
    for _ in 0..10_000 {
        zone!("Work");
        frame_mark!();
    }
    session.finish().unwrap();
}

/// What one trace says about its threads and zones.
#[derive(Default)]
struct Summary {
    /// Every announcement of a thread.
    threads: Vec<(ThreadId, String)>,
    names: HashMap<StringId, String>,
    /// The threads that events belong to, without repeats.
    recorded: Vec<ThreadId>,
    /// The names of all zones in the order they began.
    zones: Vec<String>,
    open: usize,
    dropped: u64,
}

impl Summary {
    fn of(chunks: Vec<Chunk>) -> Self {
        let mut summary = Self::default();
        chunks.into_iter().for_each(|chunk| summary.add(chunk));
        summary
    }

    /// Fails if a zone ends that never began. All events must come from one thread.
    fn add(&mut self, chunk: Chunk) {
        match chunk {
            Chunk::Threads(new) => self.threads.extend(new.into_iter().map(|t| (t.id, t.name))),
            Chunk::Strings(new) => self.names.extend(new.into_iter().map(|s| (s.id, s.text))),
            Chunk::Events(block) => {
                self.dropped += block.dropped;
                self.recorded.push(block.thread);
                self.recorded.dedup();
                for event in block.events {
                    match event.kind {
                        EventKind::ZoneBegin { name } => {
                            self.zones.push(self.names[&name].clone());
                            self.open += 1;
                        }
                        EventKind::ZoneEnd => self.open = self.open.checked_sub(1).unwrap(),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    fn thread_names(&self) -> Vec<&str> {
        self.threads.iter().map(|(_, name)| &**name).collect()
    }

    fn count(&self, zone: &str) -> usize {
        self.zones.iter().filter(|name| *name == zone).count()
    }
}

/// One callback with a zone that began in it.
fn callback(token: &mut ThreadToken, name: &'static Name) {
    let _scope = token.enter();
    let _zone = begin_zone(name);
}

static FIRST: Name = Name::new("first");
static SECOND: Name = Name::new("second");

#[test]
fn a_token_is_one_thread_in_the_file_whoever_enters_it() {
    let output = SharedOutput::default();
    let session = Session::start_with(output.clone(), Config::default()).unwrap();
    let mut token = session.handle().prepare_thread("Audio");
    for name in [&FIRST, &SECOND] {
        token = thread::spawn(move || {
            for _ in 0..1_000 {
                callback(&mut token, name);
            }
            token
        })
        .join()
        .unwrap();
    }
    session.finish().unwrap();

    let (chunks, ending) = read(&output.0.lock().unwrap());
    let summary = Summary::of(chunks);
    assert_eq!(ending, Ending::Clean);
    assert_eq!(summary.thread_names(), ["Audio"]);
    assert_eq!(summary.recorded, [summary.threads[0].0]);
    assert_eq!(
        summary.zones,
        [["first"; 1_000], ["second"; 1_000]].concat()
    );
    assert_eq!((summary.open, summary.dropped), (0, 0));
}

#[test]
fn a_token_of_an_older_session_records_nothing_into_a_new_one() {
    let old = Session::start_with(io::sink(), Config::default()).unwrap();
    let handle = old.handle().clone();
    let mut token = handle.prepare_thread("Old");
    old.finish().unwrap();
    let mut empty = handle.prepare_thread("Too late");

    let output = SharedOutput::default();
    let session = Session::start_with(output.clone(), Config::default()).unwrap();
    session.handle().register_thread("Main");
    callback(&mut token, &FIRST);
    // An empty token changes nothing, so this goes to the thread's own registration.
    callback(&mut empty, &SECOND);
    session.finish().unwrap();

    let summary = Summary::of(read(&output.0.lock().unwrap()).0);
    assert_eq!(summary.thread_names(), ["Main"]);
    assert_eq!(summary.zones, ["second"]);
    assert_eq!((summary.open, summary.dropped), (0, 0));
}

#[test]
fn every_live_connection_learns_the_thread_of_a_token() {
    const ZONES: usize = 100;
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let session = Session::connect(listener.local_addr().unwrap(), Config::default()).unwrap();
    let mut token = session.handle().prepare_thread("Audio");
    let wait_until_connected = || {
        while !session.handle().is_connected() {
            thread::yield_now();
        }
    };

    let (viewer, _) = listener.accept().unwrap();
    wait_until_connected();
    for _ in 0..ZONES {
        callback(&mut token, &FIRST);
    }
    let first = read_until(&viewer, "first", ZONES);
    drop(viewer);

    // The session notices the loss when it sends something, so keep recording until then.
    let (sender, accepted) = channel();
    let waiting = thread::spawn(move || sender.send(listener.accept().unwrap().0).unwrap());
    static BETWEEN: Name = Name::new("between");
    let viewer = loop {
        if let Ok(viewer) = accepted.try_recv() {
            break viewer;
        }
        callback(&mut token, &BETWEEN);
        thread::yield_now();
    };
    waiting.join().unwrap();
    wait_until_connected();
    for _ in 0..ZONES {
        callback(&mut token, &SECOND);
    }
    let second = read_until(&viewer, "second", ZONES);
    drop(token);
    session.finish().unwrap();

    for summary in [&first, &second] {
        assert_eq!(summary.thread_names(), ["Audio"]);
        assert_eq!(summary.recorded, [summary.threads[0].0]);
    }
    assert_eq!(first.zones, ["first"; ZONES]);
    assert_eq!(second.count("first"), 0);
    assert_eq!(second.count("second"), ZONES);
}

/// Reads until `count` zones called `zone` have begun and ended.
fn read_until(viewer: &TcpStream, zone: &str, count: usize) -> Summary {
    let mut reader = TraceReader::new(viewer).unwrap();
    let mut summary = Summary::default();
    while summary.count(zone) < count || summary.open > 0 {
        summary.add(reader.next_chunk().unwrap().unwrap());
    }
    summary
}

/// The only test of this file that chooses a name, because it counts for the whole process.
#[test]
fn a_trace_says_which_program_it_is() {
    let program = |bytes: &[u8]| match read(bytes).0.first() {
        Some(Chunk::Program(program)) => (program.name.clone(), program.build.clone()),
        chunk => panic!("{chunk:?} instead of the program"),
    };
    let record = || {
        let output = SharedOutput::default();
        let session = Session::start_with(output.clone(), Config::default()).unwrap();
        session.finish().unwrap();
        let bytes = output.0.lock().unwrap();
        program(&bytes)
    };
    let (name, build) = record();
    let file = std::env::current_exe().unwrap();
    assert_eq!(name, file.file_stem().unwrap().to_str().unwrap());
    assert_eq!(build, "");
    trace_client::set_program("My game", "1.4");
    assert_eq!(record(), ("My game".to_owned(), "1.4".to_owned()));
}
