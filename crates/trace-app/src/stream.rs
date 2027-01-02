//! The live view of the window: takes in the traces of running programs and prepares pictures of
//! them that grow. Each program is a recording of its own, and all are recorded at the same time.
//!
//! So that neither the window nor the measured programs wait, one thread accepts connections, one
//! per connection reads as fast as it can, and one turns what has arrived into new [`Document`]s.
//! A picture costs time, so only the program that the user watches gets a new one a few times per
//! second. The others get their first and their last one, and a short summary every second.

use std::cell::Cell;
use std::collections::HashMap;
use std::fs::File;
use std::io::{self, BufReader, ErrorKind, Read};
use std::mem;
use std::net::{Shutdown, SocketAddr, TcpListener, TcpStream};
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::mpsc::RecvTimeoutError;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use trace_core::TraceBuilder;
use trace_core::live::{FrameLine, LiveStats};
use trace_format::{Chunk, Ending, Event, EventBlock, EventKind, ReadError, TraceReader};

use crate::document::{Document, program_title};
use crate::language::{self, Language, problem};
use crate::queue::{MAX_WAITING, Receiver, Sender, queue};
use crate::recording::Spool;
use crate::relay::{Parts, Passing};
use crate::signals::{Signals, listen};

/// The shortest time between two pictures.
const INTERVAL: Duration = Duration::from_millis(250);
/// After a picture, rest this many times as long as it took. Long traces take longer.
const REST: u32 = 4;
/// The recordings that go on have at most this many events together, because a few copies are in
/// memory at the same time. Then the older half of the longest one is forgotten.
const MAX_EVENTS: usize = 10_000_000;
/// More programs at the same time are turned away and try again by themselves. As many that have
/// ended are kept.
const MAX_PROGRAMS: usize = 16;
/// A program has to begin its trace within this time, or it is not one of ours.
pub(crate) const HEADER_TIMEOUT: Duration = Duration::from_secs(2);
/// Time between two looks whether a program that sends nothing is still wanted.
const PAUSE: Duration = Duration::from_millis(200);
/// How long waking up the listener may take.
const WAKE_TIMEOUT: Duration = Duration::from_millis(200);

/// What the live view is doing.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Status {
    /// No program is connected.
    Waiting,
    /// At least one program is connected.
    Running,
    /// The live view has ended because the user wanted it. This is the last update.
    Stopped,
    /// The live view has stopped by itself, for the reason given.
    Failed(String),
}

/// One program and its recording. A program that starts again is a new one.
#[derive(Clone, Debug)]
pub(crate) struct Program {
    /// Counts up from 1 in the order the programs connected.
    pub(crate) id: u32,
    /// Its name without the build. Empty if it does not tell.
    pub(crate) name: String,
    /// Name and build, for the user.
    pub(crate) title: String,
    pub(crate) connected: bool,
    /// The frames of the latest complete second, one line per series.
    pub(crate) frames: Vec<FrameLine>,
    /// How many events were lost.
    pub(crate) dropped: u64,
    /// The newest picture, once something was recorded.
    pub(crate) document: Option<Arc<Document>>,
}

/// News for the window: everything it has to know. Older news are not needed any more.
#[derive(Debug)]
pub(crate) struct Update {
    pub(crate) status: Status,
    /// In the order they connected.
    pub(crate) programs: Vec<Program>,
}

/// A running live view. Dropping it closes the connections, frees the port and forgets everything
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
    /// The open connections by a number of their own.
    connections: Mutex<HashMap<u64, Arc<TcpStream>>>,
    /// The id of the latest program.
    programs: AtomicU32,
    /// Tells the thread that makes pictures what the user watches. `None` once stopped, because
    /// that thread ends when all senders are gone.
    watch: Mutex<Option<Sender>>,
    /// Only the newest update is kept, so that nothing piles up while the window is hidden.
    update: Mutex<Option<Update>>,
    /// That of the window, which can change meanwhile.
    language: Mutex<Language>,
    /// Called when there is an update.
    wake: Arc<dyn Fn() + Send + Sync>,
}

#[derive(Debug)]
pub(crate) enum Message {
    /// The user wants to see this program.
    Watch(u32),
    /// News of the program with this id.
    Program(u32, News),
    /// A program needs a newer version of this viewer.
    TooNew(ReadError),
}

#[derive(Debug)]
pub(crate) enum News {
    Connected,
    Chunk(Chunk),
    Ended(Ending),
    /// The live view that passed it on is gone, and the program may go on. Only the measuring in
    /// the background gets this.
    Left,
}

/// Who connects to the port.
#[derive(Clone, Debug)]
pub(crate) enum From {
    /// Programs. What they send is passed on to the measuring in the background, if it is known
    /// where to find it.
    Programs(Option<Signals>),
    /// A live view that passes on what it gets from programs.
    LiveView,
}

impl Stream {
    /// Waits for programs on this computer. Port 0 lets the system choose one.
    pub(crate) fn start(
        port: u16,
        signals: Option<&Signals>,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<Self> {
        let (listener, lock) = listen(port, signals)?;
        let from = From::Programs(signals.cloned());
        let (stream, messages) = Self::receive(listener, lock, from, wake)?;
        let drawing = Arc::clone(&stream.shared);
        thread::Builder::new()
            .name("live pictures".to_owned())
            .spawn(move || {
                make_pictures(&messages, &drawing, MAX_EVENTS);
            })?;
        Ok(stream)
    }

    /// Only takes in what programs send. The messages end after [`finish`](Self::finish). The
    /// lock is given back once the port is free.
    pub(crate) fn receive(
        listener: TcpListener,
        lock: Option<File>,
        from: From,
        wake: Arc<dyn Fn() + Send + Sync>,
    ) -> io::Result<(Self, Receiver)> {
        let (sender, messages) = queue(MAX_WAITING);
        let shared = Arc::new(Shared::new(listener.local_addr()?, sender.clone(), wake));
        let listening = Arc::clone(&shared);
        let accepting = thread::Builder::new()
            .name("live accept".to_owned())
            .spawn(move || {
                accept(&listener, &listening, &from, &sender);
                drop(listener);
                drop(lock);
            })?;
        let stream = Self {
            shared,
            accepting: Some(accepting),
        };
        Ok((stream, messages))
    }

    /// The newest update, if there is one that was not taken yet.
    pub(crate) fn take_update(&self) -> Option<Update> {
        lock(&self.shared.update).take()
    }

    /// Makes new pictures of this program from now on, instead of the one before.
    pub(crate) fn watch(&self, program: u32) {
        if let Some(sender) = &*lock(&self.shared.watch) {
            // Fails only if the live view has stopped by itself.
            let _ = sender.send(Message::Watch(program));
        }
    }

    /// Closes the connections. What has arrived until now still comes as an update, and then
    /// [`Status::Stopped`].
    pub(crate) fn finish(&self) {
        self.shared.stop();
    }

    /// From now on messages are in this language.
    pub(crate) fn speak(&self, language: Language) {
        *lock(&self.shared.language) = language;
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
    fn new(address: SocketAddr, watch: Sender, wake: Arc<dyn Fn() + Send + Sync>) -> Self {
        Self {
            address,
            stopped: AtomicBool::new(false),
            woken: AtomicBool::new(false),
            abandoned: AtomicBool::new(false),
            connections: Mutex::default(),
            programs: AtomicU32::new(0),
            watch: Mutex::new(Some(watch)),
            update: Mutex::new(None),
            language: Mutex::new(language::spoken()),
            wake,
        }
    }

    /// Closes the port and the connections; then all threads end by themselves.
    fn stop(&self) {
        if self.stopped.swap(true, Ordering::SeqCst) {
            return;
        }
        *lock(&self.watch) = None;
        for connection in lock(&self.connections).values() {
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

    fn publish(&self, update: Update) {
        *lock(&self.update) = Some(update);
        (self.wake)();
    }
}

/// A crashed thread leaves nothing half done here, so its lock can still be used.
fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Lets programs in and gives each a thread that reads.
fn accept(listener: &TcpListener, shared: &Arc<Shared>, from: &From, sender: &Sender) {
    let mut readers: Vec<JoinHandle<()>> = Vec::new();
    for (number, stream) in (0..).zip(listener.incoming()) {
        if shared.is_stopped() {
            break;
        }
        readers.retain(|reader| !reader.is_finished());
        let Ok(stream) = stream else {
            continue;
        };
        let mut connections = lock(&shared.connections);
        if connections.len() >= MAX_PROGRAMS {
            continue;
        }
        // No copy made by the system: on Windows each of those has timeouts of its own.
        let stream = Arc::new(stream);
        connections.insert(number, Arc::clone(&stream));
        drop(connections);
        // `stop` may have closed the connections just before this one was among them.
        if shared.is_stopped() {
            lock(&shared.connections).remove(&number);
            break;
        }
        let (sender, from) = (sender.clone(), from.clone());
        let reading = Arc::clone(shared);
        readers.push(thread::spawn(move || {
            let last = receive(&stream, &from, &reading, &sender);
            // Under one lock: the next program must not be turned away after the window has heard
            // of the end.
            let mut connections = lock(&reading.connections);
            if let Some(last) = last {
                // Fails only if nobody is interested any more.
                let _ = sender.send(last);
            }
            connections.remove(&number);
        }));
    }
    // Some systems keep the port busy until the last connection is closed.
    for reader in readers {
        // It fails only if that thread crashed; then its connection is closed too.
        let _ = reader.join();
    }
}

/// So many bytes of names one connection may bring. They are kept as long as the recording, and no
/// program that names its zones in a sensible way comes near.
pub(crate) const MAX_NAMES: usize = 64 << 20;

/// About how much memory the names in a chunk need.
pub(crate) fn size_of_names(chunk: &Chunk) -> usize {
    // The entry in a table counts too, so that empty names are not free.
    let size = |text: &String| text.len() + 64;
    match chunk {
        Chunk::Strings(strings) => strings.iter().map(|one| size(&one.text)).sum(),
        Chunk::Threads(threads) => threads.iter().map(|one| size(&one.name)).sum(),
        Chunk::Program(program) => size(&program.name) + size(&program.build),
        Chunk::Events(_) | Chunk::End(_) => 0,
    }
}

/// The beginning of a connection. It must prove soon that it brings a trace, because something that
/// sends nothing, or only a byte now and then, must not keep others out.
pub(crate) struct Beginning {
    opened: Instant,
    /// Whether it has proved that. Then it may be silent for as long as it likes.
    proved: Cell<bool>,
}

impl Beginning {
    pub(crate) fn new(opened: Instant) -> Self {
        Self {
            opened,
            proved: Cell::new(false),
        }
    }

    pub(crate) fn has_proved(&self) {
        self.proved.set(true);
    }

    /// An error if the time is up.
    pub(crate) fn check(&self) -> io::Result<()> {
        if !self.proved.get() && self.opened.elapsed() >= HEADER_TIMEOUT {
            return Err(ErrorKind::TimedOut.into());
        }
        Ok(())
    }
}

/// Reads from a connection until the live view ends.
struct Connection<'a> {
    stream: &'a TcpStream,
    shared: &'a Shared,
    beginning: Beginning,
    max_names: usize,
}

impl Read for &Connection<'_> {
    fn read(&mut self, buffer: &mut [u8]) -> io::Result<usize> {
        // On Windows, closing a connection does not wake up a thread that waits for it. Peeking
        // takes nothing away, so nothing can get lost if the time is up just then.
        while let Err(error) = self.stream.peek(&mut [0]) {
            match error.kind() {
                ErrorKind::WouldBlock | ErrorKind::TimedOut => {}
                ErrorKind::Interrupted => continue,
                _ => return Err(error),
            }
            if self.shared.is_stopped() {
                return Ok(0);
            }
            self.beginning.check()?;
        }
        self.beginning.check()?;
        (&*self.stream).read(buffer)
    }
}

/// Passes one connection on. Returns the last message, unless there is nothing to say.
fn receive(stream: &TcpStream, from: &From, shared: &Shared, sender: &Sender) -> Option<Message> {
    stream.set_read_timeout(Some(PAUSE)).ok()?;
    let connection = &Connection {
        stream,
        shared,
        beginning: Beginning::new(Instant::now()),
        max_names: MAX_NAMES,
    };
    match from {
        From::Programs(signals) => {
            let relay = signals.as_ref().and_then(Signals::relay);
            let input = Passing::new(connection, relay, || shared.is_stopped());
            read(input, connection, sender)
        }
        From::LiveView => {
            let ended = Arc::new(AtomicBool::new(false));
            let input = Parts::new(connection, Arc::clone(&ended));
            match read(input, connection, sender)? {
                Message::Program(id, News::Ended(Ending::CutOff))
                    if !ended.load(Ordering::SeqCst) =>
                {
                    Some(Message::Program(id, News::Left))
                }
                last => Some(last),
            }
        }
    }
}

/// `connection` is the one that the input comes from.
fn read(input: impl Read, connection: &Connection, sender: &Sender) -> Option<Message> {
    let mut reader = match TraceReader::new(BufReader::new(input)) {
        Ok(reader) => reader,
        Err(error @ ReadError::TooNew) => return Some(Message::TooNew(error)),
        // Some other program that tried this port.
        Err(_) => return None,
    };
    connection.beginning.has_proved();
    let id = connection.shared.programs.fetch_add(1, Ordering::SeqCst) + 1;
    sender.send(Message::Program(id, News::Connected)).ok()?;
    let mut names = 0;
    let ending = loop {
        match reader.next_chunk() {
            Ok(Some(chunk)) => {
                names += size_of_names(&chunk);
                if names > connection.max_names {
                    // Closed from here, so it is no crash.
                    return Some(Message::Program(id, News::Left));
                }
                let news = Message::Program(id, News::Chunk(chunk));
                sender.send(news).ok()?;
            }
            Ok(None) => break reader.ending().unwrap_or(Ending::CutOff),
            Err(error @ ReadError::TooNew) => {
                let ended = Message::Program(id, News::Ended(Ending::CutOff));
                sender.send(ended).ok()?;
                return Some(Message::TooNew(error));
            }
            // The program is gone.
            Err(_) => break Ending::CutOff,
        }
    };
    Some(Message::Program(id, News::Ended(ending)))
}

/// What is known of one program.
struct Recording {
    program: Program,
    builder: TraceBuilder,
    /// The same recording once more, to save it.
    spool: Spool,
    stats: LiveStats,
    events: usize,
    /// Whether there are events that the newest picture does not have.
    changed: bool,
}

impl Recording {
    fn new(id: u32) -> Self {
        Self {
            program: Program {
                id,
                name: String::new(),
                title: program_title(None),
                connected: true,
                frames: Vec::new(),
                dropped: 0,
                document: None,
            },
            builder: TraceBuilder::default(),
            spool: Spool::new(),
            stats: LiveStats::default(),
            events: 0,
            changed: false,
        }
    }

    /// Takes the next chunk. Says whether the window should hear of it now.
    fn add(&mut self, chunk: Chunk) -> bool {
        let mut news = false;
        if let Chunk::Program(program) = &chunk {
            self.program.name.clone_from(&program.name);
            self.program.title = program_title(Some(program));
            news = true;
        }
        if let Chunk::Events(block) = &chunk {
            self.events += block.events.len();
            self.changed |= !block.events.is_empty();
            self.program.dropped = self.program.dropped.saturating_add(block.dropped);
        }
        if let Some(second) = self.stats.add(frames_only(&chunk)).pop() {
            self.program.frames = second.frames;
            news = true;
        }
        self.spool.add(&chunk);
        // It has never more events than a live view may have, and that is far from too many.
        let _ = self.builder.add(chunk);
        news
    }

    /// Forgets the older half of the recording.
    fn forget_half(&mut self) {
        (self.builder, self.events) = self.spool.forget_before(self.events / 2);
    }

    /// The program is gone. Makes the last picture.
    fn end(&mut self, ending: Ending) {
        self.program.connected = false;
        // Before the picture, so that older ones know it too.
        self.spool.end(ending);
        let trace = mem::take(&mut self.builder).finish(ending);
        if self.events > 0 {
            self.draw(trace);
        }
        self.changed = false;
    }

    fn draw(&mut self, trace: trace_core::Trace) {
        let mut document = Document::new(self.program.title.clone(), trace);
        document.recording = self.spool.snapshot();
        self.program.document = Some(Arc::new(document));
    }
}

/// What the summary of a program needs. Everything else would only cost time.
fn frames_only(chunk: &Chunk) -> Chunk {
    let Chunk::Events(block) = chunk else {
        return chunk.clone();
    };
    let marks = block.events.iter();
    let marks = marks.filter(|event| matches!(event.kind, EventKind::FrameMark { .. }));
    // Says how much time has passed. An end without a begin counts as nothing.
    let last = block.events.last().map(|event| Event {
        time: event.time,
        kind: EventKind::ZoneEnd,
    });
    Chunk::Events(EventBlock {
        events: marks.cloned().chain(last).collect(),
        ..*block
    })
}

/// All programs of a live view.
struct Recordings {
    all: Vec<Recording>,
    /// The program that the user sees.
    watched: Option<u32>,
    /// Every picture that the window may still use. Freeing one takes a while, so it happens here.
    pictures: Vec<Arc<Document>>,
    max_events: usize,
}

impl Recordings {
    fn get(&mut self, id: u32) -> Option<&mut Recording> {
        self.all
            .iter_mut()
            .find(|recording| recording.program.id == id)
    }

    /// Takes in news of one program. Says whether the window should hear of it now.
    fn take(&mut self, id: u32, news: News, stopped: bool) -> bool {
        match news {
            News::Connected => {
                self.all.push(Recording::new(id));
                true
            }
            News::Chunk(chunk) => {
                let Some(recording) = self.get(id) else {
                    return false;
                };
                let empty = recording.events == 0;
                let news = recording.add(chunk);
                // Only now, because a program that starts and fails at once must not replace a
                // recording that may show why.
                if empty && recording.events > 0 {
                    self.forget_earlier(id);
                }
                self.make_room();
                news
            }
            News::Ended(_) | News::Left => {
                let ending = match news {
                    News::Ended(ending) => ending,
                    // The program goes on, only the connection does not.
                    _ => Ending::Clean,
                };
                // Not the program's fault.
                let ending = match ending {
                    Ending::CutOff if stopped => Ending::Clean,
                    ending => ending,
                };
                if let Some(recording) = self.get(id) {
                    recording.end(ending);
                }
                self.keep_pictures();
                // Nothing to see.
                self.all
                    .retain(|one| one.program.connected || one.program.document.is_some());
                let ended = self.all.iter().filter(|one| !one.program.connected);
                if ended.count() > MAX_PROGRAMS {
                    self.forget_oldest();
                }
                true
            }
        }
    }

    fn events(&self) -> usize {
        self.all.iter().map(|recording| recording.events).sum()
    }

    /// A program that starts again replaces its earlier recordings. Without a name nobody knows
    /// whether it is the same program.
    fn forget_earlier(&mut self, id: u32) {
        let Some(new) = self.get(id) else {
            return;
        };
        let name = new.program.name.clone();
        if name.is_empty() {
            return;
        }
        self.all
            .retain(|old| old.program.connected || old.program.name != name);
    }

    /// Forgets programs that have ended, and then the older half of the longest recording that
    /// goes on. One that has ended and is on the screen stays as it is, besides the others.
    fn make_room(&mut self) {
        while self.events() > self.max_events && self.forget_oldest() {}
        let running = || self.all.iter().filter(|one| one.program.connected);
        if running().map(|one| one.events).sum::<usize>() > self.max_events {
            let running = self.all.iter_mut().filter(|one| one.program.connected);
            if let Some(longest) = running.max_by_key(|one| one.events) {
                longest.forget_half();
            }
        }
    }

    /// Forgets a program that has ended, but not the one the user sees. Says whether there was one.
    fn forget_oldest(&mut self) -> bool {
        let watched = self.watched;
        let ended = |one: &Recording| !one.program.connected && Some(one.program.id) != watched;
        let oldest = self.all.iter().position(ended);
        if let Some(oldest) = oldest {
            self.all.remove(oldest);
        }
        oldest.is_some()
    }

    /// Whether this program gets a new picture when it is time.
    fn due(&self, one: &Recording) -> bool {
        one.changed && (one.program.document.is_none() || self.watched == Some(one.program.id))
    }

    fn any_due(&self) -> bool {
        self.all.iter().any(|one| self.due(one))
    }

    fn draw_due(&mut self) {
        for index in 0..self.all.len() {
            if self.due(&self.all[index]) {
                let one = &mut self.all[index];
                let trace = one.builder.snapshot();
                one.draw(trace);
                one.changed = false;
            }
        }
        self.keep_pictures();
    }

    /// Frees old pictures and remembers the new ones.
    fn keep_pictures(&mut self) {
        for document in self
            .all
            .iter()
            .filter_map(|one| one.program.document.as_ref())
        {
            if !self.pictures.iter().any(|old| Arc::ptr_eq(old, document)) {
                self.pictures.push(Arc::clone(document));
            }
        }
        self.pictures
            .retain(|picture| Arc::strong_count(picture) > 1);
    }

    fn update(&self, status: Option<Status>) -> Update {
        let running = self.all.iter().any(|one| one.program.connected);
        Update {
            status: status.unwrap_or(if running {
                Status::Running
            } else {
                Status::Waiting
            }),
            programs: self.all.iter().map(|one| one.program.clone()).collect(),
        }
    }
}

/// Collects the chunks and publishes pictures of them.
fn make_pictures(messages: &Receiver, shared: &Shared, max_events: usize) {
    let mut recordings = Recordings {
        all: Vec::new(),
        watched: None,
        pictures: Vec::new(),
        max_events,
    };
    let mut next = Instant::now();
    loop {
        // Without news there is no need for another picture.
        let message = if recordings.any_due() {
            match messages.recv_timeout(next.saturating_duration_since(Instant::now())) {
                Ok(message) => Some(message),
                Err(RecvTimeoutError::Timeout) => None,
                Err(RecvTimeoutError::Disconnected) => return,
            }
        } else {
            match messages.recv() {
                Ok(message) => Some(message),
                Err(_) => {
                    // Everything is closed, and the last pictures have been made.
                    shared.publish(recordings.update(Some(Status::Stopped)));
                    return;
                }
            }
        };
        if shared.abandoned.load(Ordering::SeqCst) {
            return;
        }
        language::speak(*lock(&shared.language));
        match message {
            Some(Message::Watch(id)) => recordings.watched = Some(id),
            Some(Message::Program(id, news)) => {
                if recordings.take(id, news, shared.is_stopped()) {
                    shared.publish(recordings.update(None));
                }
            }
            // One program that does not fit must not end the recording of the others.
            Some(Message::TooNew(error))
                if !recordings.all.iter().any(|one| one.program.connected) =>
            {
                fail(
                    recordings,
                    shared,
                    format!("Live: {}", problem(&error.into())),
                );
                return;
            }
            Some(Message::TooNew(_)) | None => {}
        }
        let start = Instant::now();
        if start >= next && recordings.any_due() {
            recordings.draw_due();
            shared.publish(recordings.update(None));
            let end = Instant::now();
            next = end + INTERVAL.max((end - start) * REST);
        }
    }
}

/// Ends the live view by itself. What was recorded stays.
fn fail(mut recordings: Recordings, shared: &Shared, reason: String) {
    for one in &mut recordings.all {
        if one.program.connected {
            one.end(Ending::Clean);
        }
    }
    recordings.all.retain(|one| one.program.document.is_some());
    shared.publish(recordings.update(Some(Status::Failed(reason))));
    shared.stop();
}

#[cfg(test)]
mod tests {
    use std::io::{Read, Write};
    use std::net::Ipv4Addr;

    use trace_client::{Config, Session, counter, frame_mark, zone};
    use trace_core::{Trace, load_file};
    use trace_format::{
        Compression, Event, EventBlock, EventKind, StringDef, StringId, ThreadId, Timestamp,
        TraceWriter,
    };

    use super::*;
    use crate::output::tests::Folder;
    use crate::recording;

    fn start() -> Stream {
        Stream::start(0, None, Arc::new(|| {})).unwrap()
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

    /// The latest program that has a picture.
    fn shown(update: &Update) -> Option<(u32, Arc<Document>)> {
        let program = update.programs.iter().rfind(|one| one.document.is_some())?;
        Some((program.id, program.document.clone()?))
    }

    fn news(id: u32, news: News) -> Message {
        Message::Program(id, news)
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
                shown(update).is_some_and(|new| new.0 == number)
            });
            assert_eq!(early.status, Status::Running);
            work();
            session.finish().unwrap();
            let last = update(&stream, |update| update.status == Status::Waiting);
            let (recording, document) = shown(&last).unwrap();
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
        let again = Stream::start(address.port(), None, Arc::new(|| {})).unwrap();
        assert_eq!(again.address(), address);
        // The measured program does not mind.
        session.finish().unwrap();
    }

    #[test]
    fn finishing_shows_what_arrived_after_the_last_picture() {
        for abandoned in [false, true] {
            let stream = start();
            let (sender, messages) = queue(MAX_WAITING);
            // The first zone gets a picture at once; the next one is not due yet.
            for message in [
                news(1, News::Connected),
                Message::Watch(1),
                news(1, zone_at(1)),
                news(1, zone_at(2)),
                news(1, News::Ended(Ending::CutOff)),
            ] {
                sender.send(message).unwrap();
            }
            drop(sender);
            stream.finish();
            // Before that, the live view's own thread may say that it has stopped.
            update(&stream, |update| update.status == Status::Stopped);
            let shared = &stream.shared;
            shared.abandoned.store(abandoned, Ordering::SeqCst);
            make_pictures(&messages, shared, MAX_EVENTS);
            let last = stream.take_update();
            assert_eq!(last.is_none(), abandoned);
            if let Some(last) = last {
                assert_eq!(last.status, Status::Stopped);
                let (_, document) = shown(&last).unwrap();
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
        stream.watch(1);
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
                shown(update).is_some_and(|(_, document)| {
                    document.zones == 3 && document.thread_names.len() == 2
                })
            });
            let (_, running) = shown(&running).unwrap();
            assert_same(&saved(&folder, &running), &running.trace);
            work();
            running
        };
        let running = open();
        session.finish().unwrap();
        let last = update(&stream, |update| update.status == Status::Waiting);
        let (_, document) = shown(&last).unwrap();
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
        let lost = || Message::TooNew(ReadError::TooNew);
        for (stopped, last, ending) in [
            (false, None, Ending::CutOff),
            (true, None, Ending::Clean),
            (false, Some(lost()), Ending::CutOff),
        ] {
            // Without the threads of a stream: when it fails, they would put their own last update
            // in the place of the one that is looked at here.
            let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
            let (sender, messages) = queue(MAX_WAITING);
            let address = listener.local_addr().unwrap();
            let shared = Shared::new(address, queue(MAX_WAITING).0, Arc::new(|| {}));
            if stopped {
                shared.stop();
            }
            let messages_sent = [
                news(1, News::Connected),
                news(1, zone_at(1)),
                news(1, News::Ended(Ending::CutOff)),
            ];
            for message in messages_sent.into_iter().chain(last) {
                sender.send(message).unwrap();
            }
            drop(sender);
            make_pictures(&messages, &shared, MAX_EVENTS);
            let last = lock(&shared.update).take().unwrap();
            let (_, document) = shown(&last).unwrap();
            assert_eq!(saved(&folder, &document).ending, ending, "{stopped}");
        }
    }

    #[test]
    fn a_picture_from_before_the_end_is_saved_as_cut_off_too() {
        let folder = Folder::new("live-early");
        let stream = start();
        let socket = TcpStream::connect(stream.address()).unwrap();
        let mut program = TraceWriter::new(socket, Compression::None).unwrap();
        let News::Chunk(Chunk::Events(block)) = zone_at(1) else {
            panic!("not events")
        };
        program
            .write_events(block.thread, block.dropped, &block.events)
            .unwrap();
        let early = update(&stream, |update| shown(update).is_some());
        let (_, early) = shown(&early).unwrap();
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
        let (sender, messages) = queue(MAX_WAITING);
        for message in [
            news(1, News::Connected),
            news(1, zone_at(1)),
            news(1, News::Ended(Ending::Clean)),
            news(2, News::Connected),
            news(2, zone_at(2)),
            news(2, News::Ended(Ending::CutOff)),
        ] {
            sender.send(message).unwrap();
        }
        drop(sender);
        make_pictures(&messages, &stream.shared, MAX_EVENTS);
        let (number, document) = shown(&stream.take_update().unwrap()).unwrap();
        assert_eq!(number, 2);
        let loaded = saved(&folder, &document);
        assert_eq!(loaded.threads, document.trace.threads);
        assert_eq!(loaded.ending, Ending::CutOff);
    }

    /// What the window hears last if exactly this happens and then everything closes.
    fn after(messages: impl IntoIterator<Item = Message>, max_events: usize) -> Update {
        let stream = start();
        stream.finish();
        update(&stream, |update| update.status == Status::Stopped);
        stream.shared.stopped.store(false, Ordering::SeqCst);
        let (sender, receiver) = queue(MAX_WAITING);
        messages
            .into_iter()
            .for_each(|message| sender.send(message).unwrap());
        drop(sender);
        make_pictures(&receiver, &stream.shared, max_events);
        stream.take_update().unwrap()
    }

    fn begins(id: u32, name: &str, build: &str) -> [Message; 2] {
        let program = trace_format::Program {
            name: name.to_owned(),
            build: build.to_owned(),
        };
        let chunk = News::Chunk(Chunk::Program(program));
        [news(id, News::Connected), news(id, chunk)]
    }

    fn ends(id: u32) -> Message {
        news(id, News::Ended(Ending::Clean))
    }

    /// Title, number of zones and whether it is connected, for each program.
    fn list(update: &Update) -> Vec<(&str, usize, bool)> {
        let programs = update.programs.iter();
        let zones = |one: &Program| one.document.as_ref().map_or(0, |document| document.zones);
        programs
            .map(|one| (&*one.title, zones(one), one.connected))
            .collect()
    }

    #[test]
    fn programs_that_run_at_the_same_time_are_recorded_separately() {
        let folder = Folder::new("live-two");
        let mut messages = Vec::from(begins(1, "Game", "7"));
        messages.extend(begins(2, "Synth", ""));
        messages.extend([
            news(1, zone_at(1)),
            news(2, zone_at(2)),
            news(1, zone_at(3)),
            news(2, zone_at(4)),
            news(2, zone_at(5)),
            ends(2),
            ends(1),
        ]);
        let last = after(messages, MAX_EVENTS);
        assert_eq!(list(&last), [("Game 7", 2, false), ("Synth", 3, false)]);
        for (program, zones, name) in [(0, 2, "Game"), (1, 3, "Synth")] {
            let document = last.programs[program].document.as_ref().unwrap();
            let loaded = saved(&folder, document);
            assert_eq!(loaded.threads[0].zones.len(), zones);
            assert_eq!(loaded.program.unwrap().name, name);
        }
    }

    #[test]
    fn only_the_watched_program_gets_new_pictures_while_it_runs() {
        let stream = start();
        let programs = [connect(&stream), connect(&stream)];
        // Each has its own thread that records.
        let work = |session: &Session| {
            let handle = session.handle().clone();
            thread::spawn(move || {
                handle.register_thread("Main");
                work();
            })
            .join()
            .unwrap();
        };
        programs.iter().for_each(work);
        let zones = |update: &Update| list(update).iter().map(|one| one.1).collect::<Vec<_>>();
        update(&stream, |update| zones(update) == [1, 1]);
        for (watched, expected) in [(2, [1, 2]), (1, [3, 2])] {
            stream.watch(watched);
            programs.iter().for_each(work);
            update(&stream, |update| zones(update) == expected);
        }
        drop(programs);
        update(&stream, |update| zones(update) == [3, 3]);
    }

    #[test]
    fn a_program_that_starts_again_replaces_only_its_own_recording() {
        let mut messages = Vec::new();
        for (id, name) in [(1, "Game"), (2, "Synth"), (3, "Game")] {
            messages.extend(begins(id, name, "7"));
            messages.extend([news(id, zone_at(1)), ends(id)]);
        }
        let ids = |update: &Update| update.programs.iter().map(|one| one.id).collect::<Vec<_>>();
        assert_eq!(ids(&after(messages, MAX_EVENTS)), [2, 3]);
        // Two that run at the same time stay.
        let mut messages = Vec::from(begins(1, "Game", "7"));
        messages.push(news(1, zone_at(1)));
        messages.extend(begins(2, "Game", "7"));
        messages.extend([news(2, zone_at(1)), ends(1), ends(2)]);
        assert_eq!(ids(&after(messages, MAX_EVENTS)), [1, 2]);
    }

    #[test]
    fn recordings_are_not_replaced_by_nothing_or_by_strangers() {
        // It starts again and fails before it records anything.
        let mut messages = Vec::from(begins(1, "Game", "7"));
        messages.extend([news(1, zone_at(1)), ends(1)]);
        messages.extend(begins(2, "Game", "7"));
        messages.push(ends(2));
        let last = after(messages, MAX_EVENTS);
        assert_eq!(list(&last), [("Game 7", 1, false)]);

        // Programs that do not tell their name. The oldest are forgotten at some point.
        let recordings = |count| {
            let one = |id| [news(id, News::Connected), news(id, zone_at(1)), ends(id)];
            after((1..=count).flat_map(one), MAX_EVENTS)
        };
        let two = recordings(2);
        assert_eq!(list(&two), [("Unnamed program", 1, false); 2]);
        let many = recordings(MAX_PROGRAMS as u32 + 3);
        assert_eq!(many.programs.len(), MAX_PROGRAMS);
        assert_eq!(many.programs[0].id, 4);
    }

    #[test]
    fn a_full_live_view_forgets_the_oldest_and_goes_on() {
        let folder = Folder::new("live-full");
        let mut messages = Vec::new();
        for (id, name) in [(1, "A"), (2, "B")] {
            messages.extend(begins(id, name, ""));
            messages.extend([news(id, zone_at(1)), ends(id)]);
        }
        messages.push(Message::Watch(1));
        messages.extend(begins(3, "C", ""));
        // Two events each, and space for four.
        messages.extend((1..=100).map(|time| news(3, zone_at(time * 10))));
        messages.push(ends(3));
        let last = after(messages, 4);
        assert_eq!(list(&last), [("A", 1, false), ("C", 2, false)]);
        assert_eq!(last.status, Status::Stopped);
        let newest = last.programs[1].document.as_ref().unwrap();
        assert!(newest.trace.start.0 >= 990 && newest.cuts() > 1);
        assert_eq!(saved(&folder, newest).threads, newest.trace.threads);
    }

    #[test]
    fn a_program_that_is_too_new_does_not_end_the_others() {
        let too_new = || Message::TooNew(ReadError::TooNew);
        let mut messages = Vec::from(begins(1, "Game", ""));
        messages.extend([too_new(), news(1, zone_at(1)), ends(1)]);
        let last = after(messages, MAX_EVENTS);
        assert_eq!(list(&last), [("Game", 1, false)]);
        assert_eq!(last.status, Status::Stopped);
        assert!(matches!(
            after([too_new()], MAX_EVENTS).status,
            Status::Failed(_)
        ));
    }

    #[test]
    fn the_latest_second_of_every_program_is_summed_up() {
        const MS: u64 = 1_000_000;
        let mark = |time| Event {
            time: Timestamp(time * MS),
            kind: EventKind::FrameMark { name: StringId(1) },
        };
        let mut messages = Vec::from(begins(1, "Game", ""));
        let block = |events| {
            let thread = ThreadId(0);
            let block = EventBlock {
                thread,
                dropped: 1,
                events,
            };
            news(1, News::Chunk(Chunk::Events(block)))
        };
        messages.push(block((0..100).map(|frame| mark(frame * 10)).collect()));
        // A zone in the fourth second shows that the first one is over.
        let News::Chunk(Chunk::Events(late)) = zone_at(3_500 * MS) else {
            panic!("not events")
        };
        messages.push(block(late.events));
        let last = after(messages, MAX_EVENTS);
        let [game] = &last.programs[..] else {
            panic!("one program")
        };
        assert_eq!(game.dropped, 2);
        assert_eq!((game.frames[0].count, game.frames[0].median), (99, 10 * MS));
    }

    #[test]
    fn too_many_programs_are_turned_away() {
        let stream = start();
        let program = || {
            let socket = TcpStream::connect(stream.address()).unwrap();
            TraceWriter::new(socket, Compression::None).unwrap()
        };
        let programs: Vec<_> = (0..MAX_PROGRAMS).map(|_| program()).collect();
        update(&stream, |update| update.programs.len() == MAX_PROGRAMS);
        let mut one_more = program();
        // Closed by the live view, which reads nothing of it.
        let end = one_more.output_mut().read(&mut [0]);
        assert!(!matches!(end, Ok(1)), "{end:?}");
        drop(programs);
        update(&stream, |update| update.status == Status::Waiting);
    }

    /// A chunk with one zone.
    fn zone_at(time: u64) -> News {
        let kinds = [
            EventKind::ZoneBegin { name: StringId(1) },
            EventKind::ZoneEnd,
        ];
        let events = kinds.map(|kind| Event {
            time: Timestamp(time),
            kind,
        });
        News::Chunk(Chunk::Events(EventBlock {
            thread: ThreadId(0),
            dropped: 0,
            events: events.into(),
        }))
    }

    #[test]
    fn a_program_that_measures_nothing_does_not_hold_up_the_end() {
        let stream = start();
        let mut writer = TraceWriter::new(Vec::new(), Compression::None).unwrap();
        let main = trace_format::ThreadDef {
            id: ThreadId(0),
            name: "Main".to_owned(),
        };
        writer.write_threads(&[main]).unwrap();
        let mut program = TcpStream::connect(stream.address()).unwrap();
        program.write_all(writer.output_mut()).unwrap();
        update(&stream, |update| !update.programs.is_empty());
        // Returns once the connection is closed.
        drop(stream);
        assert_eq!(program.read(&mut [0; 16]).unwrap_or(0), 0);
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
        assert_eq!(shown(&last).unwrap().1.zones, 1);
    }

    #[test]
    fn a_connection_must_begin_in_time_but_may_be_silent_later() {
        let beginning = Beginning::new(Instant::now() - HEADER_TIMEOUT);
        let stream = start();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut slow = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        slow.write_all(b"T").unwrap();
        let connection = Connection {
            stream: &listener.accept().unwrap().0,
            shared: &stream.shared,
            beginning,
            max_names: MAX_NAMES,
        };
        // Although there is something to read.
        let error = (&connection).read(&mut [0]).unwrap_err();
        assert_eq!(error.kind(), ErrorKind::TimedOut);
        connection.beginning.has_proved();
        assert_eq!((&connection).read(&mut [0]).unwrap(), 1);
    }

    #[test]
    fn messages_are_in_the_language_of_the_moment() {
        let stream = start();
        stream.speak(Language::German);
        let writer = TraceWriter::new(Vec::new(), Compression::None).unwrap();
        let mut trace = writer.finish(Timestamp(1)).unwrap();
        // The version that stands behind the eight letters of the format.
        trace[8] = u8::MAX;
        let mut program = TcpStream::connect(stream.address()).unwrap();
        program.write_all(&trace).unwrap();
        let failed = |update: &Update| matches!(update.status, Status::Failed(_));
        let Status::Failed(reason) = update(&stream, failed).status else {
            unreachable!()
        };
        assert!(reason.contains("aktualisiere Timesaver"), "{reason}");
    }

    #[test]
    fn a_connection_closed_from_here_is_no_crash() {
        let block = EventBlock {
            thread: ThreadId(1),
            dropped: 0,
            events: vec![Event {
                time: Timestamp(1),
                kind: EventKind::FrameMark { name: StringId(1) },
            }],
        };
        let ending = |last| {
            let chunk = News::Chunk(Chunk::Events(block.clone()));
            let messages = [News::Connected, chunk, last].map(|one| news(1, one));
            shown(&after(messages, MAX_EVENTS)).unwrap().1.trace.ending
        };
        assert_eq!(ending(News::Left), Ending::Clean);
        assert_eq!(ending(News::Ended(Ending::CutOff)), Ending::CutOff);
    }

    #[test]
    fn a_program_with_new_names_all_the_time_does_not_fill_the_memory() {
        let mut writer = TraceWriter::new(Vec::new(), Compression::None).unwrap();
        for id in 0..10 {
            let text = "x".repeat(36);
            let color = None;
            let name = StringDef {
                id: StringId(id),
                text,
                color,
            };
            writer.write_strings(&[name]).unwrap();
        }
        let trace = writer.finish(Timestamp(1)).unwrap();
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let socket = TcpStream::connect(listener.local_addr().unwrap()).unwrap();
        let stream = start();
        // Every name counts as 100 bytes.
        let after = |max_names| {
            let connection = Connection {
                stream: &socket,
                shared: &stream.shared,
                beginning: Beginning::new(Instant::now()),
                max_names,
            };
            let (sender, receiver) = queue(MAX_WAITING);
            let last = read(&trace[..], &connection, &sender);
            drop(sender);
            (last, std::iter::from_fn(|| receiver.recv().ok()).count())
        };
        // "Connected" and the chunks before the limit.
        let (last, messages) = after(500);
        assert!(matches!(last, Some(Message::Program(_, News::Left))));
        assert_eq!(messages, 1 + 5);
        let (last, _) = after(1000);
        let Some(Message::Program(_, News::Ended(Ending::Clean))) = last else {
            panic!("{last:?}")
        };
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
        assert_eq!(shown(&last).unwrap().0, 1);
    }
}
