//! The background work: empties the ring buffers and writes the trace.

use std::collections::HashMap;
use std::io::Write;
use std::sync::mpsc::Receiver;

use trace_format::{
    Color, Compression, Event, EventKind, StringDef, StringId, ThreadDef, ThreadId, Timestamp,
    TraceWriter, WriteError,
};

use crate::Name;
use crate::recorder::{Record, RecordKind};
use crate::ring::Consumer;

/// A thread's events are written once this many are waiting (roughly 50 KB).
const EVENTS_PER_BLOCK: usize = 8192;

/// A newly registered thread.
pub(crate) struct NewThread {
    pub(crate) id: ThreadId,
    pub(crate) name: String,
    pub(crate) records: Consumer<Record>,
}

struct Source {
    thread: ThreadId,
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
    unwritten: Vec<StringDef>,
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
                        self.unwritten.push(StringDef {
                            id: next,
                            text: name.text().to_owned(),
                            color: name.color(),
                        });
                        next
                    })
            })
    }
}

/// Moves events from the ring buffers into the trace.
pub(crate) struct Drainer<W: Write> {
    new_threads: Receiver<NewThread>,
    sources: Vec<Source>,
    names: Names,
    writer: TraceWriter<W>,
    /// The latest event so far.
    last_time: Timestamp,
    /// After the first error nothing is written any more and all buffers are let go.
    error: Option<WriteError>,
}

impl<W: Write> Drainer<W> {
    pub(crate) fn new(new_threads: Receiver<NewThread>, output: W) -> Result<Self, WriteError> {
        Ok(Self {
            new_threads,
            sources: Vec::new(),
            names: Names::default(),
            writer: TraceWriter::new(output, Compression::Lz4)?,
            last_time: Timestamp(0),
            error: None,
        })
    }

    /// Empties all buffers once. Writes full blocks, or everything if `write_all` is set.
    pub(crate) fn pump(&mut self, write_all: bool) {
        if self.error.is_none()
            && let Err(error) = self.try_pump(write_all)
        {
            self.error = Some(error);
        }
        if self.error.is_some() {
            self.discard();
        }
    }

    /// Writes the rest and the end of the trace.
    ///
    /// The trace ends at `end`, or later if a thread was still recording after that.
    pub(crate) fn finish(mut self, end: Timestamp) -> Result<W, WriteError> {
        self.pump(true);
        match self.error {
            Some(error) => Err(error),
            None => self.writer.finish(end.max(self.last_time)),
        }
    }

    fn try_pump(&mut self, write_all: bool) -> Result<(), WriteError> {
        for new in self.new_threads.try_iter() {
            self.writer.write_threads(&[ThreadDef {
                id: new.id,
                name: new.name,
            }])?;
            self.sources.push(Source {
                thread: new.id,
                records: new.records,
                waiting: Vec::new(),
                reported_drops: 0,
            });
        }

        let mut closed = Vec::new();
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
            if write_all || is_closed || source.waiting.len() >= EVENTS_PER_BLOCK {
                self.writer.write_strings(&self.names.unwritten)?;
                self.names.unwritten.clear();
                let dropped = source.records.dropped();
                let new_drops = dropped.wrapping_sub(source.reported_drops);
                self.writer
                    .write_events(source.thread, new_drops, &source.waiting)?;
                source.reported_drops = dropped;
                source.waiting.clear();
            }
        }
        let mut closed = closed.into_iter();
        self.sources.retain(|_| closed.next() != Some(true));
        Ok(())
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
    use crate::ring::{Producer, ring};
    use std::io;
    use std::sync::mpsc::{Sender, channel};
    use trace_format::{Chunk, EventBlock, TraceReader};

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
        std::iter::from_fn(|| reader.next_chunk().unwrap()).collect()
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
        let mut drainer = Drainer::new(receiver, Vec::new()).unwrap();
        let producer = add_thread(&sender, 4);
        for (time, kind) in [
            (10, RecordKind::ZoneBegin(&WORK)),
            (20, RecordKind::ZoneBegin(&SAME_TEXT)),
            (30, RecordKind::Counter(&LOAD, 2.0)),
            (40, RecordKind::ZoneEnd),
        ] {
            assert!(producer.push(record(time, kind)));
        }
        drainer.pump(false);
        assert!(producer.push(record(50, RecordKind::ZoneEnd)));
        let chunks = chunks(&drainer.finish(Timestamp(60)).unwrap());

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
        let mut drainer = Drainer::new(receiver, Vec::new()).unwrap();
        let producer = add_thread(&sender, 1);
        assert!(producer.push(record(5, RecordKind::FrameMark(&WORK))));
        drop(producer);
        drainer.pump(false);
        assert!(drainer.sources.is_empty());
        let chunks = chunks(&drainer.finish(Timestamp(9)).unwrap());
        assert_eq!(blocks(&chunks)[0].events.len(), 1);
    }

    #[test]
    fn the_trace_never_ends_before_its_last_event() {
        let (sender, receiver) = channel();
        let drainer = Drainer::new(receiver, Vec::new()).unwrap();
        let producer = add_thread(&sender, 1);
        assert!(producer.push(record(70, RecordKind::ZoneBegin(&WORK))));
        let chunks = chunks(&drainer.finish(Timestamp(60)).unwrap());
        assert_eq!(chunks.last(), Some(&Chunk::End(Timestamp(70))));
    }

    #[test]
    fn drops_are_reported_once() {
        let (sender, receiver) = channel();
        let mut drainer = Drainer::new(receiver, Vec::new()).unwrap();
        let producer = add_thread(&sender, 1);
        producer.count_drop();
        producer.count_drop();
        drainer.pump(true);
        drainer.pump(true);
        producer.count_drop();
        let chunks = chunks(&drainer.finish(Timestamp(9)).unwrap());
        let dropped: Vec<_> = blocks(&chunks).iter().map(|b| b.dropped).collect();
        assert_eq!(dropped, [2, 1]);
    }

    /// Accepts the header, then behaves like a full disk.
    struct FullDisk {
        writes: u32,
    }

    impl Write for FullDisk {
        fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
            self.writes += 1;
            if self.writes > 1 {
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
        let mut drainer = Drainer::new(receiver, FullDisk { writes: 0 }).unwrap();
        let _first = add_thread(&sender, 1);
        drainer.pump(true);
        let _second = add_thread(&sender, 2);
        drainer.pump(true);
        assert!(drainer.sources.is_empty());
        let Err(WriteError::Io(error)) = drainer.finish(Timestamp(0)) else {
            panic!("the error got lost")
        };
        assert_eq!(error.kind(), io::ErrorKind::StorageFull);
    }
}
