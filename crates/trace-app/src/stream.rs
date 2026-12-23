//! The live view of the window: takes in the trace of a running program and prepares pictures of
//! it that grow.
//!
//! Three threads share the work, so that neither the window nor the measured program waits:
//! one accepts connections, one reads the current connection as fast as it can, and one turns
//! what has arrived into a new [`Document`] a few times per second.

use std::io::{self, BufReader};
use std::net::{Ipv4Addr, Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use trace_core::TraceBuilder;
use trace_format::{Chunk, Ending, ReadError, TraceReader};

use crate::document::Document;

/// The shortest time between two pictures.
const INTERVAL: Duration = Duration::from_millis(250);
/// After a picture, rest this many times as long as it took. Long traces take longer.
const REST: u32 = 4;
/// A recording stops here: a few copies of it are in memory at the same time.
const MAX_EVENTS: usize = 10_000_000;
/// How long waking up the listener may take.
const WAKE_TIMEOUT: Duration = Duration::from_millis(200);

/// What the live view is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    /// No program is connected.
    Waiting,
    /// A program is connected.
    Running,
    /// The live view has stopped, for the reason given.
    Failed(String),
}

/// News for the window.
#[derive(Debug)]
pub(crate) struct Update {
    pub(crate) status: Status,
    /// The newest picture and the number of its recording. Each connection is a new recording.
    pub(crate) document: Option<(u32, Arc<Document>)>,
}

/// A running live view. Dropping it closes the connection and frees the port.
pub(crate) struct Stream {
    shared: Arc<Shared>,
    accepting: Option<JoinHandle<()>>,
}

struct Shared {
    address: SocketAddr,
    stopped: AtomicBool,
    /// The program that is connected.
    connection: Mutex<Option<TcpStream>>,
    /// Only the newest update is kept, so that nothing piles up while the window is hidden.
    update: Mutex<Option<Update>>,
    /// Called when there is an update.
    wake: Arc<dyn Fn() + Send + Sync>,
}

enum Message {
    Connected,
    Chunk(Chunk),
    Ended(Ending),
    Failed(ReadError),
}

impl Stream {
    /// Waits for programs on this computer. Port 0 lets the system choose one.
    pub(crate) fn start(port: u16, wake: Arc<dyn Fn() + Send + Sync>) -> io::Result<Self> {
        // Only this computer may connect: traces show what a program does.
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))?;
        let shared = Arc::new(Shared {
            address: listener.local_addr()?,
            stopped: AtomicBool::new(false),
            connection: Mutex::new(None),
            update: Mutex::new(None),
            wake,
        });
        let (sender, messages) = channel();
        let drawing = Arc::clone(&shared);
        thread::Builder::new()
            .name("live pictures".to_owned())
            .spawn(move || make_pictures(&messages, &drawing))?;
        let listening = Arc::clone(&shared);
        let accepting = thread::Builder::new()
            .name("live accept".to_owned())
            .spawn(move || accept(&listener, &listening, &sender))?;
        Ok(Self {
            shared,
            accepting: Some(accepting),
        })
    }

    /// The newest update, if there is one that was not taken yet.
    pub(crate) fn take_update(&self) -> Option<Update> {
        lock(&self.shared.update).take()
    }

    #[cfg(test)]
    pub(crate) fn address(&self) -> SocketAddr {
        self.shared.address
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        // Wait until the port is free, so that the next live view can use it.
        if self.shared.stop()
            && let Some(accepting) = self.accepting.take()
        {
            // It fails only if that thread crashed; then the port is free too.
            let _ = accepting.join();
        }
    }
}

impl Shared {
    /// Ends all threads. Returns whether the listener noticed it.
    fn stop(&self) -> bool {
        self.stopped.store(true, Ordering::SeqCst);
        if let Some(connection) = &*lock(&self.connection) {
            // Fails only if the program is gone already.
            let _ = connection.shutdown(Shutdown::Both);
        }
        // The listener sleeps until someone connects. An error means that it has ended already.
        match TcpStream::connect_timeout(&self.address, WAKE_TIMEOUT) {
            Ok(_) => true,
            Err(error) => error.kind() == io::ErrorKind::ConnectionRefused,
        }
    }

    fn is_stopped(&self) -> bool {
        self.stopped.load(Ordering::SeqCst)
    }

    fn publish(&self, mut new: Update) {
        let mut update = lock(&self.update);
        let old = update.take();
        if new.document.is_none() {
            new.document = old.and_then(|old| old.document);
        }
        *update = Some(new);
        drop(update);
        (self.wake)();
    }
}

/// A crashed thread leaves nothing half done here, so its lock can still be used.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lets one program in at a time. Others are turned away and try again by themselves.
fn accept(listener: &TcpListener, shared: &Arc<Shared>, sender: &Sender<Message>) {
    for stream in listener.incoming() {
        if shared.is_stopped() {
            return;
        }
        let Ok(stream) = stream else {
            continue;
        };
        let mut connection = lock(&shared.connection);
        if connection.is_some() {
            continue;
        }
        let Ok(copy) = stream.try_clone() else {
            continue;
        };
        *connection = Some(copy);
        drop(connection);
        // `stop` may have looked for a connection just before there was one.
        if shared.is_stopped() {
            return;
        }
        let sender = sender.clone();
        let reading = Arc::clone(shared);
        thread::spawn(move || {
            read(stream, &sender);
            *lock(&reading.connection) = None;
        });
    }
}

/// Passes one connection on. Sending fails only if nobody is interested any more.
fn read(stream: TcpStream, sender: &Sender<Message>) {
    let mut reader = match TraceReader::new(BufReader::new(stream)) {
        Ok(reader) => reader,
        Err(error @ ReadError::TooNew) => {
            let _ = sender.send(Message::Failed(error));
            return;
        }
        // Some other program that tried this port.
        Err(_) => return,
    };
    if sender.send(Message::Connected).is_err() {
        return;
    }
    let last = loop {
        match reader.next_chunk() {
            Ok(Some(chunk)) => {
                if sender.send(Message::Chunk(chunk)).is_err() {
                    return;
                }
            }
            Ok(None) => break Message::Ended(reader.ending().unwrap_or(Ending::CutOff)),
            Err(error @ ReadError::TooNew) => break Message::Failed(error),
            // The program is gone.
            Err(_) => break Message::Ended(Ending::CutOff),
        }
    };
    let _ = sender.send(last);
}

/// Collects the chunks and publishes pictures of them.
fn make_pictures(messages: &Receiver<Message>, shared: &Shared) {
    let mut recording = 0;
    let mut builder = TraceBuilder::default();
    let mut events = 0;
    let mut changed = false;
    let mut next = Instant::now();
    // Pictures the window may still use. Freeing one takes a while, so it happens here.
    let mut pictures: Vec<Arc<Document>> = Vec::new();
    let mut picture = |recording, trace| {
        pictures.retain(|picture| Arc::strong_count(picture) > 1);
        let document = Arc::new(Document::new("Live".to_owned(), trace));
        pictures.push(Arc::clone(&document));
        Some((recording, document))
    };
    loop {
        // Without news there is no need for another picture.
        let message = if changed {
            match messages.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match messages.recv() {
                Ok(message) => Some(message),
                Err(_) => return,
            }
        };
        if shared.is_stopped() {
            return;
        }
        match message {
            Some(Message::Connected) => {
                recording += 1;
                events = 0;
                shared.publish(Update {
                    status: Status::Running,
                    document: None,
                });
            }
            Some(Message::Chunk(chunk)) => {
                if let Chunk::Events(block) = &chunk {
                    events += block.events.len();
                    changed |= !block.events.is_empty();
                }
                // `MAX_EVENTS` is reached long before the limit of the builder.
                if builder.add(chunk).is_err() || events > MAX_EVENTS {
                    shared.publish(Update {
                        status: Status::Failed(
                            "The live recording is full, so it was stopped. Click \"Live\" to \
                             start a new one."
                                .to_owned(),
                        ),
                        document: picture(recording, builder.snapshot()),
                    });
                    shared.stop();
                    return;
                }
            }
            Some(Message::Ended(ending)) => {
                let trace = std::mem::take(&mut builder).finish(ending);
                shared.publish(Update {
                    status: Status::Waiting,
                    document: (events > 0).then(|| picture(recording, trace)).flatten(),
                });
                changed = false;
                next = Instant::now();
            }
            Some(Message::Failed(error)) => {
                shared.publish(Update {
                    status: Status::Failed(format!("Live: {error}")),
                    document: None,
                });
                shared.stop();
                return;
            }
            None => {}
        }
        let start = Instant::now();
        if changed && start >= next {
            shared.publish(Update {
                status: Status::Running,
                document: picture(recording, builder.snapshot()),
            });
            changed = false;
            let end = Instant::now();
            next = end + INTERVAL.max((end - start) * REST);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};

    use trace_client::{Config, Session, counter, frame_mark, zone};

    use super::*;

    fn start() -> Stream {
        Stream::start(0, Arc::new(|| {})).unwrap()
    }

    /// Waits for an update that fits.
    fn update(stream: &Stream, fits: impl Fn(&Update) -> bool) -> Update {
        loop {
            match stream.take_update() {
                Some(update) if fits(&update) => return update,
                _ => thread::yield_now(),
            }
        }
    }

    fn connect(stream: &Stream) -> Session {
        let session = Session::connect(stream.address(), Config::default()).unwrap();
        session.handle().register_thread("Main");
        while !session.handle().is_connected() {
            thread::yield_now();
        }
        session
    }

    fn work() {
        zone!("Update");
        counter!("Voices", 3.0);
        frame_mark!();
    }

    #[test]
    fn each_program_is_a_recording_that_grows() {
        let stream = start();
        for number in 1..=2 {
            let session = connect(&stream);
            work();
            let early = update(&stream, |update| {
                update.document.as_ref().is_some_and(|new| new.0 == number)
            });
            assert_eq!(early.status, Status::Running);
            work();
            session.finish().unwrap();
            let last = update(&stream, |update| update.status == Status::Waiting);
            let (recording, document) = last.document.unwrap();
            assert_eq!(recording, number);
            assert_eq!((document.zones, document.trace.ending), (2, Ending::Clean));
            assert_eq!(&*document.thread_names, ["Main"]);
        }
    }

    #[test]
    fn stopping_closes_the_connection_and_frees_the_port() {
        let stream = start();
        let address = stream.address();
        let session = connect(&stream);
        work();
        drop(stream);
        let again = Stream::start(address.port(), Arc::new(|| {})).unwrap();
        assert_eq!(again.address(), address);
        // The measured program does not mind.
        session.finish().unwrap();
    }

    #[test]
    fn a_program_that_sends_no_trace_changes_nothing() {
        let stream = start();
        let mut other = TcpStream::connect(stream.address()).unwrap();
        other.write_all(b"GET / HTTP/1.1\r\n\r\n").unwrap();
        // The connection is closed; how that looks depends on the system.
        assert_eq!(other.read(&mut [0; 16]).unwrap_or(0), 0);
        let session = connect(&stream);
        work();
        session.finish().unwrap();
        let last = update(&stream, |update| update.status == Status::Waiting);
        assert_eq!(last.document.unwrap().0, 1);
    }

    #[test]
    fn a_newer_status_keeps_a_picture_that_nobody_has_seen() {
        let stream = start();
        let document = Arc::new(crate::document::tests::demo());
        stream.shared.publish(Update {
            status: Status::Running,
            document: Some((1, document)),
        });
        stream.shared.publish(Update {
            status: Status::Waiting,
            document: None,
        });
        let update = stream.take_update().unwrap();
        assert_eq!(update.status, Status::Waiting);
        assert!(update.document.is_some());
        assert!(stream.take_update().is_none());
    }
}
