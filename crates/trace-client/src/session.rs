//! Starting and finishing a recording.

use std::fs::File;
use std::io::{self, Write};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use trace_format::{ThreadId, Timestamp, WriteError};

use crate::drain::{Drainer, NewThread};
use crate::recorder::{self, Clock, Record, RecordKind};
use crate::ring::ring;

/// How often the background thread empties the buffers.
const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// Events are in the file after this time at the latest, even if there are few.
const WRITE_INTERVAL: Duration = Duration::from_millis(250);

/// Settings of a [`Session`].
#[derive(Clone, Copy, Debug)]
pub struct Config {
    /// How many events each thread can buffer, rounded up to a power of two between 16
    /// and 16,777,216. One event takes 32 bytes. Raise it if events are dropped.
    pub events_per_thread: usize,
}

impl Default for Config {
    /// 65,536 events, which is 2 MiB per thread.
    fn default() -> Self {
        Self {
            events_per_thread: 65_536,
        }
    }
}

/// A running recording. Dropping it finishes the recording but hides errors; prefer
/// [`finish`](Self::finish).
#[derive(Debug)]
pub struct Session {
    handle: Handle,
    stop: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<(), WriteError>>>,
}

/// Registers threads with a [`Session`]. Can be cloned and sent to other threads.
#[derive(Clone, Debug)]
pub struct Handle {
    clock: Clock,
    active: Arc<AtomicBool>,
    next_thread: Arc<AtomicU32>,
    new_threads: Sender<NewThread>,
    config: Config,
}

impl Session {
    /// Starts recording into the file at `path`. An existing file is replaced.
    pub fn start(path: impl AsRef<Path>) -> Result<Self, WriteError> {
        Self::start_with(File::create(path)?, Config::default())
    }

    /// Starts recording into any output, such as a [`File`], with chosen settings.
    ///
    /// The output gets large blocks and needs no extra buffering.
    pub fn start_with(
        output: impl Write + Send + 'static,
        config: Config,
    ) -> Result<Self, WriteError> {
        let (new_threads, receiver) = channel();
        let mut drainer = Drainer::new(receiver, output)?;
        let clock = Clock::start_now();
        let active = Arc::new(AtomicBool::new(true));
        let stop = Arc::new(AtomicBool::new(false));
        let should_stop = Arc::clone(&stop);
        let worker = thread::Builder::new()
            .name("trace-client".to_owned())
            .spawn(move || {
                let mut last_write = Instant::now();
                while !should_stop.load(Ordering::Acquire) {
                    let write_all = last_write.elapsed() >= WRITE_INTERVAL;
                    if write_all {
                        last_write = Instant::now();
                    }
                    drainer.pump(write_all);
                    thread::park_timeout(POLL_INTERVAL);
                }
                drainer.finish(clock.now()).map(drop)
            })?;
        Ok(Self {
            handle: Handle {
                clock,
                active,
                next_thread: Arc::new(AtomicU32::new(0)),
                new_threads,
                config,
            },
            stop,
            worker: Some(worker),
        })
    }

    /// A handle for registering threads.
    pub fn handle(&self) -> &Handle {
        &self.handle
    }

    /// Stops recording on all threads and writes the rest of the trace.
    ///
    /// Waits for the background thread, but never for the measured threads. Zones that are still
    /// open end with the trace.
    pub fn finish(mut self) -> Result<(), WriteError> {
        self.stop_and_wait()
    }

    fn stop_and_wait(&mut self) -> Result<(), WriteError> {
        let Some(worker) = self.worker.take() else {
            return Ok(());
        };
        self.handle.active.store(false, Ordering::Relaxed);
        self.stop.store(true, Ordering::Release);
        worker.thread().unpark();
        worker
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the background thread crashed").into()))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        // Nobody is left who could handle an error; `finish` is the way to see it.
        let _ = self.stop_and_wait();
    }
}

impl Handle {
    /// Makes the current thread record under `name`, instead of any earlier registration.
    ///
    /// **Setup only**: allocates the thread's buffer. Call it before the real-time loop starts.
    /// The registration ends with the thread. After the session has finished this does nothing.
    pub fn register_thread(&self, name: &str) {
        if !self.active.load(Ordering::Relaxed) {
            return;
        }
        let filler = Record {
            time: Timestamp(0),
            kind: RecordKind::ZoneEnd,
        };
        let (producer, records) = ring(self.config.events_per_thread, filler);
        let new = NewThread {
            id: ThreadId(self.next_thread.fetch_add(1, Ordering::Relaxed)),
            name: name.to_owned(),
            records,
        };
        // Fails only if the session has just finished.
        if self.new_threads.send(new).is_ok() {
            recorder::bind(producer, self.clock, Arc::clone(&self.active));
        }
    }
}
