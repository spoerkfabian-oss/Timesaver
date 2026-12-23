//! Whole recordings through the public API.

use std::fs;
use std::io::{self, Write};
use std::sync::{Arc, Mutex};
use std::thread;

use trace_client::{Config, Name, Session, begin_zone, frame_mark, zone};
use trace_format::{Chunk, Ending, EventKind, TraceReader};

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
