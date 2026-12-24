//! The background work: empties the ring buffers and writes the trace.

use std::collections::HashMap;
use std::io::{self, Write};
use std::sync::atomic::Ordering;
use std::sync::mpsc::Receiver;
use std::time::{Duration, Instant};

use trace_format::{
    Color, Compression, Event, EventKind, Program, StringDef, StringId, ThreadDef, ThreadId,
    Timestamp, TraceWriter, WriteError,
};

use crate::Name;
use crate::recorder::{
    RECORDING, Record, RecordKind, State, WAITING, next_connection, phase, waiting,
};
use crate::ring::Consumer;

/// A thread's events are written once this many are waiting (roughly 50 KB).
const EVENTS_PER_BLOCK: usize = 8192;
/// How often the background thread empties the buffers.
const POLL_INTERVAL: Duration = Duration::from_millis(10);
/// Time between two connection attempts of a live session.
pub(crate) const RETRY_INTERVAL: Duration = Duration::from_secs(1);

/// Where a trace goes.
pub(crate) trait Sink: Send + 'static {
    /// One connection, or the file.
    type Output: Write + Send;
    /// Opens the output. A sink that [`reconnects`](Self::reconnects) is asked again after a
    /// failure; any other is asked once.
    fn open(&mut self) -> io::Result<Self::Output>;
    /// Whether a lost output is replaced by a new one (live), instead of ending the trace (file).
    fn reconnects(&self) -> bool;
}

/// A sink that hands out one given output, such as a file.
pub(crate) struct Once<W>(pub(crate) Option<W>);

impl<W: Write + Send + 'static> Sink for Once<W> {
    type Output = W;

    fn open(&mut self) -> io::Result<W> {
        self.0
            .take()
            .ok_or_else(|| io::Error::other("the output was already used"))
    }

    fn reconnects(&self) -> bool {
        false
    }
}

/// A newly registered thread.
pub(crate) struct NewThread {
    pub(crate) id: ThreadId,
    pub(crate) name: String,
    pub(crate) records: Consumer<Record>,
}

struct Source {
    thread: ThreadId,
    /// Kept, so that every new connection learns the thread.
    name: String,
    records: Consumer<Record>,
    waiting: Vec<Event>,
    /// Drops that are already in the trace.
    reported_drops: u64,
}

/// Gives every name a number and remembers which texts are not written yet.
#[derive(Default)]
struct Names {
    /// By address, which is fast.
    known: HashMap<usize, StringId>,
    /// By content, because the same text may be used at several places in the program.
    ids: HashMap<(&'static str, Option<Color>), StringId>,
    /// Every definition, so that a new connection gets them all again.
    defs: Vec<StringDef>,
    /// How many of `defs` the current output has.
    written: usize,
}

impl Names {
    fn id(&mut self, name: &'static Name) -> StringId {
        *self
            .known
            .entry(std::ptr::from_ref(name).addr())
            .or_insert_with(|| {
                let next = StringId(self.ids.len() as u32);
                *self
                    .ids
                    .entry((name.text(), name.color()))
                    .or_insert_with(|| {
                        self.defs.push(StringDef {
                            id: next,
                            text: name.text().to_owned(),
                            color: name.color(),
                        });
                        next
                    })
            })
    }

    fn unwritten(&self) -> &[StringDef] {
        self.defs.get(self.written..).unwrap_or_default()
    }
}

/// Moves events from the ring buffers into the trace.
pub(crate) struct Drainer<S: Sink> {
    new_threads: Receiver<NewThread>,
    sources: Vec<Source>,
    names: Names,
    program: Program,
    sink: S,
    /// The current output; `None` while a live session has no connection.
    writer: Option<TraceWriter<S::Output>>,
    /// Shared with the recording threads: they record only while an output takes events.
    state: State,
    /// A live session tries to connect again from then on.
    next_attempt: Option<Instant>,
    /// The latest event so far.
    last_time: Timestamp,
    /// A sink that does not reconnect: after the first error nothing is written any more and all
    /// buffers are let go.
    error: Option<WriteError>,
}

impl<S: Sink> Drainer<S> {
    /// A sink that does not reconnect is opened at once, so that its errors show at the start.
    /// The session's threads record from the start in that case.
    pub(crate) fn new(
        new_threads: Receiver<NewThread>,
        mut sink: S,
        state: State,
        program: Program,
    ) -> Result<Self, WriteError> {
        let writer = if sink.reconnects() {
            state.store(WAITING, Ordering::Relaxed);
            None
        } else {
            state.store(RECORDING, Ordering::Relaxed);
            let mut writer = TraceWriter::new(sink.open()?, Compression::Lz4)?;
            writer.write_program(&program)?;
            Some(writer)
        };
        Ok(Self {
            new_threads,
            sources: Vec::new(),
            names: Names::default(),
            program,
            sink,
            writer,
            state,
            next_attempt: None,
            last_time: Timestamp(0),
            error: None,
        })
    }

    /// How long the background thread may sleep. While nobody watches there is nothing to empty, so
    /// it does not wake the computer before the next connection attempt.
    pub(crate) fn pause(&self, now: Instant) -> Duration {
        let next = self.next_attempt.filter(|_| self.writer.is_none());
        let wait = next.map_or(POLL_INTERVAL, |next| next.saturating_duration_since(now));
        wait.max(POLL_INTERVAL)
    }

    /// Whether a live session has a connection now (always true for a file without errors).
    #[cfg(test)]
    pub(crate) fn is_connected(&self) -> bool {
        self.writer.is_some()
    }

    /// Empties all buffers once. Writes full blocks, or everything if `write_all` is set.
    ///
    /// A live session without a connection tries to connect if its time has come at `now`.
    pub(crate) fn pump(&mut self, write_all: bool, now: Instant) {
        self.pump_and_maybe_connect(write_all, now, true);
    }

    fn pump_and_maybe_connect(&mut self, write_all: bool, now: Instant, connect: bool) {
        if self.error.is_some() {
            self.discard();
            return;
        }
        if connect && self.writer.is_none() && self.sink.reconnects() {
            self.try_connect(now);
        }
        if let Err(error) = self.try_pump(write_all) {
            self.lose_output(error, now);
        }
    }

    /// Writes the rest and the end of the trace, and gives the output back.
    ///
    /// The trace ends at `end`, or later if a thread was still recording after that. A live
    /// session never fails here: a lost connection is not an error of the measured program. It
    /// does not connect any more either: a viewer that comes now would get an empty trace.
    pub(crate) fn finish(
        mut self,
        end: Timestamp,
        now: Instant,
    ) -> Result<Option<S::Output>, WriteError> {
        self.pump_and_maybe_connect(true, now, false);
        if let Some(error) = self.error {
            return Err(error);
        }
        let end = end.max(self.last_time);
        match self.writer.take().map(|writer| writer.finish(end)) {
            Some(Ok(output)) => Ok(Some(output)),
            Some(Err(error)) if !self.sink.reconnects() => Err(error),
            _ => Ok(None),
        }
    }

    fn try_connect(&mut self, now: Instant) {
        if self.next_attempt.is_some_and(|next| now < next) {
            return;
        }
        self.next_attempt = Some(now + RETRY_INTERVAL);
        // Whatever was recorded before belongs to no connection.
        self.discard_waiting();
        let Ok(output) = self.sink.open() else {
            return;
        };
        let Ok(mut writer) = TraceWriter::new(output, Compression::Lz4) else {
            return;
        };
        // Each connection is a whole trace: it learns the program, every thread and, before their first use,
        // every name again.
        let threads: Vec<ThreadDef> = self
            .sources
            .iter()
            .map(|source| ThreadDef {
                id: source.thread,
                name: source.name.clone(),
            })
            .collect();
        let program = writer.write_program(&self.program);
        if program
            .and_then(|()| writer.write_threads(&threads))
            .is_err()
        {
            return;
        }
        self.names.written = 0;
        for source in &mut self.sources {
            source.reported_drops = source.records.dropped();
        }
        self.writer = Some(writer);
        // Fails only if the session has finished meanwhile; then it stays finished.
        let _ = self
            .state
            .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |state| {
                (phase(state) == WAITING).then(|| next_connection(state))
            });
    }

    fn lose_output(&mut self, error: WriteError, now: Instant) {
        self.writer = None;
        if self.sink.reconnects() {
            let _ = self
                .state
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |state| {
                    (phase(state) == RECORDING).then(|| waiting(state))
                });
            self.next_attempt = Some(now + RETRY_INTERVAL);
            self.discard_waiting();
        } else {
            self.error = Some(error);
            self.discard();
        }
    }

    fn try_pump(&mut self, write_all: bool) -> Result<(), WriteError> {
        let mut result = Ok(());
        for new in self.new_threads.try_iter() {
            // The thread is kept even if its definition cannot be written: a new connection
            // announces it again.
            if let (Some(writer), Ok(())) = (&mut self.writer, &result) {
                result = writer.write_threads(&[ThreadDef {
                    id: new.id,
                    name: new.name.clone(),
                }]);
            }
            self.sources.push(Source {
                thread: new.id,
                name: new.name,
                records: new.records,
                waiting: Vec::new(),
                reported_drops: 0,
            });
        }
        result?;
        let Some(writer) = &mut self.writer else {
            self.discard_waiting();
            return Ok(());
        };

        let mut closed = Vec::new();
        let mut result = Ok(());
        for source in &mut self.sources {
            // Ask before draining: whatever a closed thread recorded is then drained below.
            let is_closed = source.records.is_closed();
            closed.push(is_closed);
            source.records.drain(|record| {
                self.last_time = self.last_time.max(record.time);
                source.waiting.push(Event {
                    time: record.time,
                    kind: match record.kind {
                        RecordKind::ZoneBegin(name) => EventKind::ZoneBegin {
                            name: self.names.id(name),
                        },
                        RecordKind::ZoneEnd => EventKind::ZoneEnd,
                        RecordKind::FrameMark(name) => EventKind::FrameMark {
                            name: self.names.id(name),
                        },
                        RecordKind::Counter(name, value) => EventKind::Counter {
                            name: self.names.id(name),
                            value,
                        },
                    },
                });
            });
            if result.is_ok()
                && (write_all || is_closed || source.waiting.len() >= EVENTS_PER_BLOCK)
            {
                result = Self::write_source(writer, &mut self.names, source);
            }
        }
        let mut closed = closed.into_iter();
        self.sources.retain(|_| closed.next() != Some(true));
        result
    }

    fn write_source(
        writer: &mut TraceWriter<S::Output>,
        names: &mut Names,
        source: &mut Source,
    ) -> Result<(), WriteError> {
        writer.write_strings(names.unwritten())?;
        names.written = names.defs.len();
        let dropped = source.records.dropped();
        let new_drops = dropped.wrapping_sub(source.reported_drops);
        writer.write_events(source.thread, new_drops, &source.waiting)?;
        source.reported_drops = dropped;
        source.waiting.clear();
        Ok(())
    }

    /// Throws away what was recorded for an output that is gone, and lets go of finished threads.
    fn discard_waiting(&mut self) {
        for source in &mut self.sources {
            source.records.drain(|_| {});
            source.waiting.clear();
        }
        self.sources.retain(|source| !source.records.is_closed());
    }

    fn discard(&mut self) {
        // Dropping the reading ends frees the buffers of threads that are gone; the others fill
        // up and drop their events, which costs the measured threads nothing extra.
        self.sources.clear();
        self.new_threads.try_iter().for_each(drop);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::recorder::FINISHED;
    use crate::ring::{Producer, ring};
    use std::io;
    use std::sync::atomic::AtomicU32;
    use std::sync::mpsc::{Sender, channel};
    use std::sync::{Arc, Mutex};
    use trace_format::{Chunk, Ending, EventBlock, TraceReader};

    fn program() -> Program {
        Program {
            name: "Game".to_owned(),
            build: "7".to_owned(),
        }
    }

    /// Takes away the first chunk, which has to say which program it is.
    fn without_program(mut chunks: Vec<Chunk>) -> Vec<Chunk> {
        assert_eq!(chunks.first(), Some(&Chunk::Program(program())));
        chunks.split_off(1)
    }

    fn recording() -> State {
        Arc::new(AtomicU32::new(RECORDING))
    }

    static WORK: Name = Name::new("Work");
    static SAME_TEXT: Name = Name::new("Work");
    static LOAD: Name = Name::new("Load").with_color(9, 8, 7);

    fn record(time: u64, kind: RecordKind) -> Record {
        Record {
            time: Timestamp(time),
            kind,
        }
    }

    fn add_thread(sender: &Sender<NewThread>, id: u32) -> Producer<Record> {
        let (producer, records) = ring(16, record(0, RecordKind::ZoneEnd));
        let new = NewThread {
            id: ThreadId(id),
            name: format!("Thread {id}"),
            records,
        };
        assert!(sender.send(new).is_ok());
        producer
    }

    fn chunks(bytes: &[u8]) -> Vec<Chunk> {
        let mut reader = TraceReader::new(bytes).unwrap();
        without_program(std::iter::from_fn(|| reader.next_chunk().unwrap()).collect())
    }

    fn blocks(chunks: &[Chunk]) -> Vec<&EventBlock> {
        let blocks = chunks.iter().filter_map(|chunk| match chunk {
            Chunk::Events(block) => Some(block),
            _ => None,
        });
        blocks.collect()
    }

    #[test]
    fn definitions_come_first_and_equal_texts_share_an_id() {
        let (sender, receiver) = channel();
        let mut drainer =
            Drainer::new(receiver, Once(Some(Vec::new())), recording(), program()).unwrap();
        let producer = add_thread(&sender, 4);
        for (time, kind) in [
            (10, RecordKind::ZoneBegin(&WORK)),
            (20, RecordKind::ZoneBegin(&SAME_TEXT)),
            (30, RecordKind::Counter(&LOAD, 2.0)),
            (40, RecordKind::ZoneEnd),
        ] {
            assert!(producer.push(record(time, kind)));
        }
        drainer.pump(false, Instant::now());
        assert!(producer.push(record(50, RecordKind::ZoneEnd)));
        let chunks = chunks(
            &drainer
                .finish(Timestamp(60), Instant::now())
                .unwrap()
                .unwrap(),
        );

        let [
            Chunk::Threads(threads),
            Chunk::Strings(strings),
            Chunk::Events(block),
            Chunk::End(Timestamp(60)),
        ] = &chunks[..]
        else {
            panic!("wrong chunks: {chunks:?}")
        };
        assert_eq!(threads[0].name, "Thread 4");
        let texts: Vec<_> = strings.iter().map(|s| (&*s.text, s.color)).collect();
        assert_eq!(texts, [("Work", None), ("Load", LOAD.color())]);
        assert_eq!(block.thread, ThreadId(4));
        let begin = EventKind::ZoneBegin {
            name: strings[0].id,
        };
        let kinds: Vec<_> = block.events.iter().map(|event| event.kind).collect();
        let load = EventKind::Counter {
            name: strings[1].id,
            value: 2.0,
        };
        assert_eq!(
            kinds,
            [begin, begin, load, EventKind::ZoneEnd, EventKind::ZoneEnd]
        );
    }

    #[test]
    fn a_finished_thread_is_written_and_released() {
        let (sender, receiver) = channel();
        let mut drainer =
            Drainer::new(receiver, Once(Some(Vec::new())), recording(), program()).unwrap();
        let producer = add_thread(&sender, 1);
        assert!(producer.push(record(5, RecordKind::FrameMark(&WORK))));
        drop(producer);
        drainer.pump(false, Instant::now());
        assert!(drainer.sources.is_empty());
        let chunks = chunks(
            &drainer
                .finish(Timestamp(9), Instant::now())
                .unwrap()
                .unwrap(),
        );
        assert_eq!(blocks(&chunks)[0].events.len(), 1);
    }

    #[test]
    fn the_trace_never_ends_before_its_last_event() {
        let (sender, receiver) = channel();
        let drainer =
            Drainer::new(receiver, Once(Some(Vec::new())), recording(), program()).unwrap();
        let producer = add_thread(&sender, 1);
        assert!(producer.push(record(70, RecordKind::ZoneBegin(&WORK))));
        let chunks = chunks(
            &drainer
                .finish(Timestamp(60), Instant::now())
                .unwrap()
                .unwrap(),
        );
        assert_eq!(chunks.last(), Some(&Chunk::End(Timestamp(70))));
    }

    #[test]
    fn drops_are_reported_once() {
        let (sender, receiver) = channel();
        let mut drainer =
            Drainer::new(receiver, Once(Some(Vec::new())), recording(), program()).unwrap();
        let producer = add_thread(&sender, 1);
        producer.count_drop();
        producer.count_drop();
        drainer.pump(true, Instant::now());
        drainer.pump(true, Instant::now());
        producer.count_drop();
        let chunks = chunks(
            &drainer
                .finish(Timestamp(9), Instant::now())
                .unwrap()
                .unwrap(),
        );
        let dropped: Vec<_> = blocks(&chunks).iter().map(|b| b.dropped).collect();
        assert_eq!(dropped, [2, 1]);
    }

    /// Accepts the header and the program, then behaves like a full disk.
    struct FullDisk {
        writes: u32,
    }

    impl Write for FullDisk {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            if self.writes > 2 {
                return Err(io::ErrorKind::StorageFull.into());
            }
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn a_write_error_is_kept_and_later_threads_are_released() {
        let (sender, receiver) = channel();
        let mut drainer = Drainer::new(
            receiver,
            Once(Some(FullDisk { writes: 0 })),
            recording(),
            program(),
        )
        .unwrap();
        let _first = add_thread(&sender, 1);
        drainer.pump(true, Instant::now());
        let _second = add_thread(&sender, 2);
        drainer.pump(true, Instant::now());
        assert!(drainer.sources.is_empty());
        let Err(WriteError::Io(error)) = drainer.finish(Timestamp(0), Instant::now()) else {
            panic!("the error got lost")
        };
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
    }

    /// A connection that fails while `broken` is set.
    struct Connection {
        bytes: Arc<Mutex<Vec<u8>>>,
        broken: Arc<Mutex<bool>>,
    }

    impl Write for Connection {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            if *self.broken.lock().unwrap() {
                return Err(io::ErrorKind::ConnectionReset.into());
            }
            self.bytes.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }

    /// A viewer that is there or not, as scripted; keeps the bytes of every connection.
    #[derive(Default)]
    struct FakeViewer {
        listening: Arc<Mutex<bool>>,
        broken: Arc<Mutex<bool>>,
        attempts: Arc<Mutex<u32>>,
        streams: Streams,
    }

    impl Sink for FakeViewer {
        type Output = Connection;

        fn open(&mut self) -> io::Result<Connection> {
            *self.attempts.lock().unwrap() += 1;
            if !*self.listening.lock().unwrap() {
                return Err(io::ErrorKind::ConnectionRefused.into());
            }
            let bytes = Arc::default();
            self.streams.lock().unwrap().push(Arc::clone(&bytes));
            *self.broken.lock().unwrap() = false;
            Ok(Connection {
                bytes,
                broken: Arc::clone(&self.broken),
            })
        }

        fn reconnects(&self) -> bool {
            true
        }
    }

    struct Live {
        listening: Arc<Mutex<bool>>,
        broken: Arc<Mutex<bool>>,
        attempts: Arc<Mutex<u32>>,
        streams: Streams,
        state: State,
        drainer: Drainer<FakeViewer>,
        sender: Sender<NewThread>,
    }

    fn live(listening: bool) -> Live {
        let viewer = FakeViewer::default();
        *viewer.listening.lock().unwrap() = listening;
        let (listening, broken, attempts, streams) = (
            Arc::clone(&viewer.listening),
            Arc::clone(&viewer.broken),
            Arc::clone(&viewer.attempts),
            Arc::clone(&viewer.streams),
        );
        let state = recording();
        let (sender, receiver) = channel();
        let drainer = Drainer::new(receiver, viewer, Arc::clone(&state), program()).unwrap();
        Live {
            listening,
            broken,
            attempts,
            streams,
            state,
            drainer,
            sender,
        }
    }

    type Streams = Arc<Mutex<Vec<Arc<Mutex<Vec<u8>>>>>>;

    fn stream(streams: &Streams, index: usize) -> (Vec<Chunk>, Ending) {
        let bytes = streams.lock().unwrap()[index].lock().unwrap().clone();
        let mut reader = TraceReader::new(&bytes[..]).unwrap();
        let chunks = std::iter::from_fn(|| reader.next_chunk().unwrap()).collect();
        (without_program(chunks), reader.ending().unwrap())
    }

    #[test]
    fn without_a_viewer_nothing_records_and_attempts_wait_a_second() {
        let mut live = live(false);
        assert_eq!(phase(live.state.load(Ordering::Relaxed)), WAITING);
        let producer = add_thread(&live.sender, 1);
        let start = Instant::now();
        for step in 0..250 {
            assert!(producer.push(record(step, RecordKind::FrameMark(&WORK))) || step >= 16);
            live.drainer
                .pump(true, start + Duration::from_millis(10 * step));
        }
        // 2.5 s: attempts at 0, 1 and 2 s.
        assert_eq!(*live.attempts.lock().unwrap(), 3);
        assert!(!live.drainer.is_connected());
        assert_eq!(phase(live.state.load(Ordering::Relaxed)), WAITING);
        // The ring was emptied all the time; nothing piles up for a later connection.
        assert!(producer.has_space(16));
        assert!(live.drainer.finish(Timestamp(9), start).unwrap().is_none());
    }

    #[test]
    fn the_background_thread_sleeps_while_nobody_watches() {
        let mut live = live(false);
        let start = Instant::now();
        live.drainer.pump(true, start);
        let later = start + Duration::from_millis(400);
        assert_eq!(live.drainer.pause(later), Duration::from_millis(600));
        *live.listening.lock().unwrap() = true;
        live.drainer.pump(true, start + RETRY_INTERVAL);
        assert_eq!(live.drainer.pause(start + RETRY_INTERVAL), POLL_INTERVAL);
    }

    #[test]
    fn a_new_connection_is_a_whole_trace_with_earlier_threads_and_names() {
        let mut live = live(true);
        let start = Instant::now();
        let producer = add_thread(&live.sender, 3);
        live.drainer.pump(true, start);
        assert_eq!(phase(live.state.load(Ordering::Relaxed)), RECORDING);
        assert!(producer.push(record(5, RecordKind::ZoneBegin(&LOAD))));
        live.drainer.pump(true, start);
        // The viewer goes away and comes back.
        live.drainer
            .lose_output(io::Error::from(io::ErrorKind::BrokenPipe).into(), start);
        assert_eq!(phase(live.state.load(Ordering::Relaxed)), WAITING);
        live.drainer.pump(true, start + Duration::from_millis(500));
        assert_eq!(live.streams.lock().unwrap().len(), 1, "retried too early");
        live.drainer.pump(true, start + RETRY_INTERVAL);
        assert_eq!(phase(live.state.load(Ordering::Relaxed)), RECORDING);
        assert!(producer.push(record(20, RecordKind::ZoneEnd)));
        assert!(producer.push(record(30, RecordKind::FrameMark(&LOAD))));
        assert!(
            live.drainer
                .finish(Timestamp(40), start + RETRY_INTERVAL)
                .unwrap()
                .is_some()
        );

        let (first, first_end) = stream(&live.streams, 0);
        assert_eq!(first_end, Ending::CutOff);
        assert!(matches!(
            &first[..],
            [Chunk::Threads(_), Chunk::Strings(_), Chunk::Events(_)]
        ));
        let (second, second_end) = stream(&live.streams, 1);
        assert_eq!(second_end, Ending::Clean);
        let [
            Chunk::Threads(threads),
            Chunk::Strings(strings),
            Chunk::Events(block),
            Chunk::End(_),
        ] = &second[..]
        else {
            panic!("wrong chunks: {second:?}")
        };
        assert_eq!(
            (threads[0].id, &*threads[0].name),
            (ThreadId(3), "Thread 3")
        );
        assert_eq!(&*strings[0].text, "Load");
        let kinds: Vec<_> = block.events.iter().map(|event| event.kind).collect();
        let mark = EventKind::FrameMark {
            name: strings[0].id,
        };
        // The end of a zone begun on the old connection arrives alone; readers ignore it.
        assert_eq!(kinds, [EventKind::ZoneEnd, mark]);
    }

    #[test]
    fn a_broken_connection_is_replaced_and_old_drops_are_not_reported() {
        let mut live = live(true);
        let start = Instant::now();
        let producer = add_thread(&live.sender, 1);
        live.drainer.pump(true, start);
        producer.count_drop();
        assert!(producer.push(record(5, RecordKind::FrameMark(&WORK))));
        *live.broken.lock().unwrap() = true;
        live.drainer.pump(true, start);
        assert!(!live.drainer.is_connected());
        assert_eq!(phase(live.state.load(Ordering::Relaxed)), WAITING);
        live.drainer.pump(true, start + RETRY_INTERVAL);
        assert!(live.drainer.is_connected());
        assert!(producer.push(record(9, RecordKind::FrameMark(&WORK))));
        live.drainer.pump(true, start + RETRY_INTERVAL);
        let (chunks, _) = stream(&live.streams, 1);
        let dropped: Vec<_> = blocks(&chunks).iter().map(|b| b.dropped).collect();
        assert_eq!(dropped, [0]);
    }

    #[test]
    fn a_thread_added_while_the_connection_breaks_is_announced_on_the_next() {
        let mut live = live(true);
        let start = Instant::now();
        live.drainer.pump(true, start);
        *live.broken.lock().unwrap() = true;
        let producer = add_thread(&live.sender, 7);
        live.drainer.pump(true, start);
        assert!(!live.drainer.is_connected());
        live.drainer.pump(true, start + RETRY_INTERVAL);
        assert!(producer.push(record(9, RecordKind::FrameMark(&WORK))));
        live.drainer.pump(true, start + RETRY_INTERVAL);
        let (chunks, _) = stream(&live.streams, 1);
        let [Chunk::Threads(threads), ..] = &chunks[..] else {
            panic!("{chunks:?}")
        };
        assert_eq!(threads[0].id, ThreadId(7));
        assert_eq!(blocks(&chunks)[0].events.len(), 1);
    }

    #[test]
    fn finishing_does_not_connect_to_a_viewer_that_just_appeared() {
        let mut live = live(false);
        let start = Instant::now();
        live.drainer.pump(true, start);
        *live.listening.lock().unwrap() = true;
        let result = live.drainer.finish(Timestamp(0), start + RETRY_INTERVAL);
        assert!(result.unwrap().is_none());
        assert!(live.streams.lock().unwrap().is_empty());
    }

    #[test]
    fn a_finished_session_stays_finished_when_a_viewer_appears() {
        let mut live = live(false);
        live.state.store(FINISHED, Ordering::Relaxed);
        *live.listening.lock().unwrap() = true;
        live.drainer.pump(true, Instant::now());
        assert_eq!(phase(live.state.load(Ordering::Relaxed)), FINISHED);
    }
}
