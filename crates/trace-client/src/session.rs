//! Starting and finishing a recording.

use std::fs::File;
use std::io::{self, Write};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use trace_format::{ThreadId, Timestamp, WriteError};

use crate::adopted::ThreadToken;
use crate::drain::{Drainer, NewThread, Once, Sink};
use crate::measuring;
use crate::memory::Memory;
use crate::program;
use crate::recorder::{
    self, Clock, FINISHED, RECORDING, Record, RecordKind, Recorder, State, phase,
};
use crate::ring::ring;

/// The port the viewer listens on for live sessions (`trace-app live`).
pub const DEFAULT_PORT: u16 = 47800;
/// A connection attempt gives up after this time, so that `finish` never waits long.
const CONNECT_TIMEOUT: Duration = Duration::from_millis(200);
/// A viewer that takes no data for this long is treated as gone.
const SEND_TIMEOUT: Duration = Duration::from_secs(1);

/// Connects to a viewer; asked again every second while there is none.
///
/// On Windows an attempt takes the whole [`CONNECT_TIMEOUT`] if nobody listens. The buffers would
/// overflow meanwhile, so it happens on a thread of its own.
struct Viewer {
    address: SocketAddr,
    attempt: Option<Attempt>,
    /// Whether to start the measuring in the background if nobody listens. Only at the
    /// first attempt: whoever ends it later wants that.
    starts_measuring: bool,
}

/// A connection attempt that is under way.
struct Attempt {
    done: Arc<AtomicBool>,
    thread: JoinHandle<io::Result<TcpStream>>,
}

impl Attempt {
    /// Wakes the current thread as soon as there is an answer.
    fn begin(address: SocketAddr, starts_measuring: bool) -> io::Result<Self> {
        let done = Arc::new(AtomicBool::new(false));
        let is_done = Arc::clone(&done);
        let waiting = thread::current();
        let thread = thread::Builder::new()
            .name("trace-connect".to_owned())
            .spawn(move || {
                let stream = connect(address);
                if stream.is_err() && starts_measuring {
                    measuring::start();
                }
                is_done.store(true, Ordering::Release);
                waiting.unpark();
                stream
            })?;
        Ok(Self { done, thread })
    }

    fn answer(self) -> io::Result<TcpStream> {
        let answer = self.thread.join();
        answer.unwrap_or_else(|_| Err(io::Error::other("the attempt failed")))
    }
}

fn connect(address: SocketAddr) -> io::Result<TcpStream> {
    let stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)?;
    stream.set_write_timeout(Some(SEND_TIMEOUT))?;
    stream.set_nodelay(true)?;
    Ok(stream)
}

/// No thread stays behind when a session ends.
impl Drop for Viewer {
    fn drop(&mut self) {
        if let Some(attempt) = self.attempt.take() {
            let _ = attempt.answer();
        }
    }
}

impl Sink for Viewer {
    type Output = TcpStream;

    fn open(&mut self) -> io::Result<TcpStream> {
        if self.has_answer()
            && let Some(attempt) = self.attempt.take()
        {
            // Also if somebody listens: it may end soon because it is being updated.
            self.starts_measuring = false;
            return attempt.answer();
        }
        if self.attempt.is_none() {
            self.attempt = Some(Attempt::begin(self.address, self.starts_measuring)?);
        }
        Err(io::ErrorKind::WouldBlock.into())
    }

    fn reconnects(&self) -> bool {
        true
    }

    fn has_answer(&self) -> bool {
        let attempt = self.attempt.as_ref();
        attempt.is_some_and(|attempt| attempt.done.load(Ordering::Acquire))
    }
}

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
    /// Set if the session ends because of a panic: then the crash memory stays.
    crashed: Arc<AtomicBool>,
    worker: Option<JoinHandle<Result<(), WriteError>>>,
}

/// Registers threads with a [`Session`]. Can be cloned and sent to other threads.
#[derive(Clone, Debug)]
pub struct Handle {
    clock: Clock,
    state: State,
    next_thread: Arc<AtomicU32>,
    new_threads: Sender<NewThread>,
    config: Config,
    keeps_memory: Arc<AtomicBool>,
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
        Self::spawn(Once(Some(output)), config)
    }

    /// Streams to a viewer on this computer (`trace-app live`) at [`DEFAULT_PORT`].
    ///
    /// If nobody listens and Timesaver is installed, this starts its measuring in the background,
    /// unless the user has switched that off.
    ///
    /// See [`connect`](Self::connect).
    pub fn live() -> Result<Self, WriteError> {
        let viewer = Viewer {
            address: SocketAddr::from((Ipv4Addr::LOCALHOST, DEFAULT_PORT)),
            attempt: None,
            starts_measuring: true,
        };
        Self::spawn(viewer, Config::default())
    }

    /// Streams to a viewer listening at `address`.
    ///
    /// Never fails because no viewer is there: the background thread tries to connect once a
    /// second and the threads record only while a viewer is connected. A viewer that goes away
    /// costs the measured program nothing; a new one gets a complete trace from then on.
    /// `finish` may wait up to 0.2 s for a connection attempt that is under way, and up to 1 s
    /// for a viewer that stopped taking data.
    pub fn connect(address: SocketAddr, config: Config) -> Result<Self, WriteError> {
        let viewer = Viewer {
            address,
            attempt: None,
            starts_measuring: false,
        };
        Self::spawn(viewer, config)
    }

    fn spawn(sink: impl Sink, config: Config) -> Result<Self, WriteError> {
        let (new_threads, receiver) = channel();
        let state: State = Arc::new(AtomicU32::new(FINISHED));
        let program = program::current();
        // A file session is on disk anyway.
        let memory = sink
            .reconnects()
            .then(|| Memory::from_settings(&program))
            .flatten();
        let mut drainer = Drainer::new(receiver, sink, Arc::clone(&state), program)?;
        if let Some(memory) = memory {
            drainer.keep_in(memory, config.events_per_thread);
        }
        let keeps_memory = Arc::new(AtomicBool::new(drainer.keeps_memory()));
        let still_keeps = Arc::clone(&keeps_memory);
        let crashed = Arc::new(AtomicBool::new(false));
        let has_crashed = Arc::clone(&crashed);
        let clock = Clock::start_now();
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
                    drainer.pump(write_all, Instant::now());
                    still_keeps.store(drainer.keeps_memory(), Ordering::Relaxed);
                    thread::park_timeout(drainer.pause(Instant::now()));
                }
                if has_crashed.load(Ordering::Acquire) {
                    drainer.abandon_memory(Instant::now());
                }
                drainer.finish(clock.now(), Instant::now()).map(drop)
            })?;
        Ok(Self {
            handle: Handle {
                clock,
                state,
                next_thread: Arc::new(AtomicU32::new(0)),
                new_threads,
                config,
                keeps_memory,
            },
            stop,
            crashed,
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
        self.handle.state.store(FINISHED, Ordering::Relaxed);
        self.stop.store(true, Ordering::Release);
        worker.thread().unpark();
        worker
            .join()
            .unwrap_or_else(|_| Err(io::Error::other("the background thread crashed").into()))
    }
}

impl Drop for Session {
    fn drop(&mut self) {
        self.crashed.store(thread::panicking(), Ordering::Release);
        // Nobody is left who could handle an error; `finish` is the way to see it.
        let _ = self.stop_and_wait();
    }
}

impl Handle {
    /// Whether the crash memory works: it is [enabled](crate::enable_crash_memory), and its files
    /// can be written.
    pub fn keeps_crash_memory(&self) -> bool {
        self.keeps_memory.load(Ordering::Relaxed)
    }

    /// Whether events are recorded now: a live session has a viewer or crash memory, or a file
    /// session runs.
    pub fn is_connected(&self) -> bool {
        phase(self.state.load(Ordering::Relaxed)) == RECORDING
    }

    /// Makes the current thread record under `name`, instead of any earlier registration.
    ///
    /// **Setup only**: allocates the thread's buffer. Call it before the real-time loop starts.
    /// The registration ends with the thread. After the session has finished this does nothing.
    pub fn register_thread(&self, name: &str) {
        if let Some(recorder) = self.new_recorder(name) {
            recorder::bind(recorder);
        }
    }

    /// Prepares recording under `name` for a thread the program does not start itself, such as an
    /// audio callback. See [`ThreadToken`].
    ///
    /// **Setup only**: allocates the buffer. Call it on any thread before the callbacks start.
    /// After the session has finished the token is empty: entering it does nothing.
    pub fn prepare_thread(&self, name: &str) -> ThreadToken {
        ThreadToken::new(self.new_recorder(name))
    }

    /// Creates a buffer and announces it as a thread, unless the session has finished.
    fn new_recorder(&self, name: &str) -> Option<Recorder> {
        // While a live session waits for a viewer, threads still register.
        if phase(self.state.load(Ordering::Relaxed)) == FINISHED {
            return None;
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
        self.new_threads.send(new).ok()?;
        Some(Recorder::new(producer, self.clock, Arc::clone(&self.state)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn connecting_never_keeps_the_background_thread_waiting() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let address = listener.local_addr().unwrap();
        let mut viewer = Viewer {
            address,
            attempt: None,
            starts_measuring: false,
        };
        let begun = viewer.open().unwrap_err();
        assert_eq!(begun.kind(), io::ErrorKind::WouldBlock);
        while !viewer.has_answer() {
            // Comes back as soon as the attempt is over.
            thread::park();
        }
        let stream = viewer.open().unwrap();
        assert_eq!(stream.peer_addr().unwrap(), address);
        assert!(!viewer.has_answer());

        // Nobody starts the measuring again that was there and has been ended.
        viewer.starts_measuring = true;
        assert!(viewer.open().is_err());
        while !viewer.has_answer() {
            thread::park();
        }
        viewer.open().unwrap();
        assert!(!viewer.starts_measuring);
    }
}
