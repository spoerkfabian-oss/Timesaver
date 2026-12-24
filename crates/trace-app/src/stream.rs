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
use crate::recording::Spool;

/// The shortest time between two pictures.
const INTERVAL: Duration = Duration::from_millis(250);
/// After a picture, rest this many times as long as it took. Long traces take longer.
const REST: u32 = 4;
/// A recording stops here: a few copies of it are in memory at the same time.
const MAX_EVENTS: usize = 10_000_000;
/// A program has to begin its trace within this time, or it is not one of ours.
pub(crate) const HEADER_TIMEOUT: Duration = Duration::from_secs(2);
/// How long waking up the listener may take.
const WAKE_TIMEOUT: Duration = Duration::from_millis(200);

/// What the live view is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    /// No program is connected.
    Waiting,
    /// A program is connected.
    Running,
    /// The live view has ended because the user wanted it. This is the last update.
    Stopped,
    /// The live view has stopped by itself, for the reason given.
    Failed(String),
}

/// News for the window.
#[derive(Debug)]
pub(crate) struct Update {
    pub(crate) status: Status,
    /// The newest picture and the number of its recording. Each connection is a new recording.
    pub(crate) document: Option<(u32, Arc<Document>)>,
}

/// A running live view. Dropping it closes the connection, frees the port and forgets everything
/// that was not taken yet. [`finish`](Self::finish) ends it without losing anything.
pub(crate) struct Stream {
    shared: Arc<Shared>,
    accepting: Option<JoinHandle<()>>,
}

struct Shared {
    address: SocketAddr,
    stopped: AtomicBool,
    /// Whether the listener has noticed that.
    woken: AtomicBool,
    /// Nobody wants to see the rest.
    abandoned: AtomicBool,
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
            woken: AtomicBool::new(false),
            abandoned: AtomicBool::new(false),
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

    /// Closes the connection. What has arrived until now still comes as an update, and then
    /// [`Status::Stopped`].
    pub(crate) fn finish(&self) {
        self.shared.stop();
    }

    #[cfg(test)]
    pub(crate) fn address(&self) -> SocketAddr {
        self.shared.address
    }
}

impl Drop for Stream {
    fn drop(&mut self) {
        self.shared.abandoned.store(true, Ordering::SeqCst);
        self.shared.stop();
        // Wait until the port is free, so that the next live view can use it.
        if self.shared.woken.load(Ordering::SeqCst)
            && let Some(accepting) = self.accepting.take()
        {
            // It fails only if that thread crashed; then the port is free too.
            let _ = accepting.join();
        }
    }
}

impl Shared {
    /// Closes the port and the connection; then all threads end by themselves.
    fn stop(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        if let Some(connection) = &*lock(&self.connection) {
            // Fails only if the program is gone already.
            let _ = connection.shutdown(Shutdown::Both);
        }
        // The listener sleeps until someone connects.
        let woken = TcpStream::connect_timeout(&self.address, WAKE_TIMEOUT).is_ok();
        self.woken.store(woken, Ordering::SeqCst);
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
    let mut reader: Option<JoinHandle<()>> = None;
    for stream in listener.incoming() {
        if shared.is_stopped() {
            break;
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
            break;
        }
        let sender = sender.clone();
        let reading = Arc::clone(shared);
        reader = Some(thread::spawn(move || {
            let last = read(stream, &sender);
            // Under one lock: the next program must neither be turned away after the window has
            // heard of the end, nor be heard of before it.
            let mut connection = lock(&reading.connection);
            if let Some(last) = last {
                // Fails only if nobody is interested any more.
                let _ = sender.send(last);
            }
            *connection = None;
        }));
    }
    // Some systems keep the port busy until the last connection is closed.
    if let Some(reader) = reader {
        // It fails only if that thread crashed; then its connection is closed too.
        let _ = reader.join();
    }
}

/// Passes one connection on. Returns the last message, unless there is nothing to say.
fn read(stream: TcpStream, sender: &Sender<Message>) -> Option<Message> {
    // Something that connects and stays silent must not keep others out.
    stream.set_read_timeout(Some(HEADER_TIMEOUT)).ok()?;
    let timeout = stream.try_clone().ok()?;
    let mut reader = match TraceReader::new(BufReader::new(stream)) {
        Ok(reader) => reader,
        Err(error @ ReadError::TooNew) => return Some(Message::Failed(error)),
        // Some other program that tried this port.
        Err(_) => return None,
    };
    // From now on it may be silent for as long as it likes.
    timeout.set_read_timeout(None).ok()?;
    sender.send(Message::Connected).ok()?;
    Some(loop {
        match reader.next_chunk() {
            Ok(Some(chunk)) => {
                sender.send(Message::Chunk(chunk)).ok()?;
            }
            Ok(None) => break Message::Ended(reader.ending().unwrap_or(Ending::CutOff)),
            Err(error @ ReadError::TooNew) => break Message::Failed(error),
            // The program is gone.
            Err(_) => break Message::Ended(Ending::CutOff),
        }
    })
}

/// Collects the chunks and publishes pictures of them.
fn make_pictures(messages: &Receiver<Message>, shared: &Shared) {
    let mut recording = 0;
    let mut builder = TraceBuilder::default();
    // The same recording once more, to save it.
    let mut spool = Spool::new();
    let mut events = 0;
    let mut changed = false;
    let mut next = Instant::now();
    // Pictures the window may still use. Freeing one takes a while, so it happens here.
    let mut pictures: Vec<Arc<Document>> = Vec::new();
    let mut picture = |recording, trace, spool: &Spool| {
        pictures.retain(|picture| Arc::strong_count(picture) > 1);
        let mut document = Document::new("Live".to_owned(), trace);
        document.recording = spool.snapshot();
        let document = Arc::new(document);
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
                Err(_) => {
                    // Everything is closed, and the last picture has been made.
                    shared.publish(Update {
                        status: Status::Stopped,
                        document: None,
                    });
                    return;
                }
            }
        };
        if shared.abandoned.load(Ordering::SeqCst) {
            return;
        }
        match message {
            Some(Message::Connected) => {
                recording += 1;
                events = 0;
                spool = Spool::new();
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
                spool.add(&chunk);
                // `MAX_EVENTS` is reached long before the limit of the builder.
                if builder.add(chunk).is_err() || events > MAX_EVENTS {
                    shared.publish(Update {
                        status: Status::Failed(
                            "The live recording is full, so it was stopped. Click \"Live\" to \
                             start a new one."
                                .to_owned(),
                        ),
                        document: picture(recording, builder.snapshot(), &spool),
                    });
                    shared.stop();
                    return;
                }
            }
            Some(Message::Ended(ending)) => {
                // Not the program's fault.
                let ending = match ending {
                    Ending::CutOff if shared.is_stopped() => Ending::Clean,
                    ending => ending,
                };
                // Before the picture, so that older ones know it too.
                spool.end(ending);
                let trace = std::mem::take(&mut builder).finish(ending);
                shared.publish(Update {
                    status: Status::Waiting,
                    document: (events > 0)
                        .then(|| picture(recording, trace, &spool))
                        .flatten(),
                });
                changed = false;
                next = Instant::now();
            }
            Some(Message::Failed(error)) => {
                spool.end(Ending::CutOff);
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
                document: picture(recording, builder.snapshot(), &spool),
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
    use trace_core::{Trace, load_file};
    use trace_format::{
        Compression, Event, EventBlock, EventKind, StringId, ThreadId, Timestamp, TraceWriter,
    };

    use super::*;
    use crate::output::tests::Folder;
    use crate::recording;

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
    fn finishing_shows_what_arrived_after_the_last_picture() {
        for abandoned in [false, true] {
            let stream = start();
            let (sender, messages) = channel();
            // The first zone gets a picture at once; the next one is not due yet.
            for message in [
                Message::Connected,
                zone_at(1),
                zone_at(2),
                Message::Ended(Ending::CutOff),
            ] {
                sender.send(message).unwrap();
            }
            drop(sender);
            stream.finish();
            // Before that, the live view's own thread may say that it has stopped.
            update(&stream, |update| update.status == Status::Stopped);
            let shared = &stream.shared;
            shared.abandoned.store(abandoned, Ordering::SeqCst);
            make_pictures(&messages, shared);
            let last = stream.take_update();
            assert_eq!(last.is_none(), abandoned);
            if let Some(last) = last {
                assert_eq!(last.status, Status::Stopped);
                let (_, document) = last.document.unwrap();
                assert_eq!((document.zones, document.trace.ending), (2, Ending::Clean));
            }
        }
    }

    /// Saves a picture and loads the file.
    fn saved(folder: &Folder, document: &Document) -> Trace {
        let path = folder.0.join("saved.trace");
        recording::save(document, &path).unwrap();
        load_file(&path).unwrap()
    }

    /// Everything a saved recording has to keep.
    fn assert_same(loaded: &Trace, shown: &Trace) {
        assert_eq!(loaded.threads, shown.threads);
        assert_eq!(loaded.counters, shown.counters);
        let frames = |trace: &Trace| {
            let series = trace.frame_series.iter();
            series
                .map(|series| (series.name, series.thread, series.marks.clone()))
                .collect::<Vec<_>>()
        };
        assert_eq!(frames(loaded), frames(shown));
        let names = |trace: &Trace| {
            let mut names: Vec<_> = trace.names().map(|(id, name)| (id, name.clone())).collect();
            names.sort_by_key(|(id, _)| *id);
            names
        };
        assert_eq!(names(loaded), names(shown));
        assert_eq!((loaded.start, loaded.end), (shown.start, shown.end));
        assert_eq!(loaded.ending, Ending::Clean);
    }

    #[test]
    fn a_saved_recording_is_the_one_that_was_shown() {
        let folder = Folder::new("live-save");
        let stream = start();
        let session = connect(&stream);
        let handle = session.handle().clone();
        thread::spawn(move || {
            handle.register_thread("Audio");
            zone!("Mix", color: (10, 20, 30));
            counter!("Load", 0.5);
        })
        .join()
        .unwrap();
        // Still open when the first picture is saved.
        let open = || {
            zone!("Level");
            work();
            let running = update(&stream, |update| {
                update.document.as_ref().is_some_and(|(_, document)| {
                    document.zones == 3 && document.thread_names.len() == 2
                })
            });
            let (_, running) = running.document.unwrap();
            assert_same(&saved(&folder, &running), &running.trace);
            work();
            running
        };
        let running = open();
        session.finish().unwrap();
        let last = update(&stream, |update| update.status == Status::Waiting);
        let (_, document) = last.document.unwrap();
        assert_eq!(document.zones, 4);
        let loaded = saved(&folder, &document);
        assert_same(&loaded, &document.trace);
        let mix = loaded.names().find(|(_, name)| name.text == "Mix").unwrap();
        assert!(mix.1.color.is_some());
        // The earlier picture still saves what it showed.
        assert_eq!(saved(&folder, &running).threads, running.trace.threads);
    }

    #[test]
    fn a_saved_recording_says_whether_the_program_was_cut_off() {
        let folder = Folder::new("live-cut-off");
        let lost = || Message::Failed(ReadError::TooNew);
        let gone = || Message::Ended(Ending::CutOff);
        for (stopped, last, ending) in [
            (false, gone(), Ending::CutOff),
            (true, gone(), Ending::Clean),
            // No new picture follows: the one from before has to know.
            (false, lost(), Ending::CutOff),
        ] {
            let stream = start();
            if stopped {
                stream.finish();
                update(&stream, |update| update.status == Status::Stopped);
            }
            let (sender, messages) = channel();
            for message in [Message::Connected, zone_at(1), last] {
                sender.send(message).unwrap();
            }
            drop(sender);
            make_pictures(&messages, &stream.shared);
            let (_, document) = stream.take_update().unwrap().document.unwrap();
            assert_eq!(saved(&folder, &document).ending, ending, "{stopped}");
        }
    }

    #[test]
    fn a_picture_from_before_the_end_is_saved_as_cut_off_too() {
        let folder = Folder::new("live-early");
        let stream = start();
        let socket = TcpStream::connect(stream.address()).unwrap();
        let mut program = TraceWriter::new(socket, Compression::None).unwrap();
        let Message::Chunk(Chunk::Events(block)) = zone_at(1) else {
            panic!("not events")
        };
        program
            .write_events(block.thread, block.dropped, &block.events)
            .unwrap();
        let early = update(&stream, |update| update.document.is_some());
        let (_, early) = early.document.unwrap();
        // The program is gone without saying goodbye. A save dialog may still be open.
        drop(program);
        update(&stream, |update| update.status == Status::Waiting);
        assert_eq!(early.trace.ending, Ending::Clean);
        assert_eq!(saved(&folder, &early).ending, Ending::CutOff);
    }

    #[test]
    fn each_saved_recording_holds_only_its_own_program() {
        let folder = Folder::new("live-second");
        let stream = start();
        let (sender, messages) = channel();
        for message in [
            Message::Connected,
            zone_at(1),
            Message::Ended(Ending::Clean),
            Message::Connected,
            zone_at(2),
            Message::Ended(Ending::CutOff),
        ] {
            sender.send(message).unwrap();
        }
        drop(sender);
        make_pictures(&messages, &stream.shared);
        let (number, document) = stream.take_update().unwrap().document.unwrap();
        assert_eq!(number, 2);
        let loaded = saved(&folder, &document);
        assert_eq!(loaded.threads, document.trace.threads);
        assert_eq!(loaded.ending, Ending::CutOff);
    }

    /// A chunk with one zone.
    fn zone_at(time: u64) -> Message {
        let kinds = [
            EventKind::ZoneBegin { name: StringId(1) },
            EventKind::ZoneEnd,
        ];
        let events = kinds.map(|kind| Event {
            time: Timestamp(time),
            kind,
        });
        Message::Chunk(Chunk::Events(EventBlock {
            thread: ThreadId(0),
            dropped: 0,
            events: events.into(),
        }))
    }

    #[test]
    fn a_silent_connection_does_not_keep_others_out() {
        let stream = start();
        let mut silent = TcpStream::connect(stream.address()).unwrap();
        // Waits until the live view gives up on it.
        assert_eq!(silent.read(&mut [0; 16]).unwrap_or(0), 0);
        let session = connect(&stream);
        work();
        session.finish().unwrap();
        let last = update(&stream, |update| update.status == Status::Waiting);
        assert_eq!(last.document.unwrap().1.zones, 1);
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
