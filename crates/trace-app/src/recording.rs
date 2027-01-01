//! Keeps a copy of a live recording in memory, so that the window can save it at any time.
//!
//! The chunks are encoded again as they arrive. The copy is small because it is compressed, and
//! nothing is written to disk until the user asks for it.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Read, Write};
use std::mem;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result};
use trace_core::TraceBuilder;
use trace_format::{
    Chunk, Compression, Ending, Event, EventBlock, EventKind, StringId, ThreadId, Timestamp,
    TraceReader, TraceWriter, WriteError,
};

use crate::document::Document;
use crate::language::tr;
use crate::output;

/// Collects the chunks of one recording as the bytes of a trace file.
#[derive(Debug)]
pub(crate) struct Spool {
    /// `None` once something could not be encoded. Then there is nothing to save.
    writer: Option<TraceWriter<Vec<u8>>>,
    /// The header and then one or more chunks each.
    chunks: Vec<Arc<[u8]>>,
    /// For each of `chunks` how many events it has.
    events: Vec<usize>,
    /// How many times the older half was forgotten.
    cuts: u32,
    ending: Arc<OnceLock<Ending>>,
}

/// The recording up to one moment. Cloning it does not copy the data.
#[derive(Clone, Debug)]
pub(crate) struct Recording {
    chunks: Vec<Arc<[u8]>>,
    /// With another number, zones and frames have other positions than before.
    pub(crate) cuts: u32,
    /// Shared with the spool, because it may become known after this moment.
    ending: Arc<OnceLock<Ending>>,
}

/// Tells recordings apart. All pictures of one recording have the same.
#[derive(Clone, Debug)]
pub(crate) struct RecordingId(Arc<OnceLock<Ending>>);

impl PartialEq for RecordingId {
    fn eq(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

impl Recording {
    pub(crate) fn id(&self) -> RecordingId {
        RecordingId(Arc::clone(&self.ending))
    }
}

impl Spool {
    pub(crate) fn new() -> Self {
        let mut spool = Self {
            writer: TraceWriter::new(Vec::new(), Compression::Lz4).ok(),
            chunks: Vec::new(),
            events: Vec::new(),
            cuts: 0,
            ending: Arc::default(),
        };
        // The header.
        spool.keep(Ok(()), 0);
        spool
    }

    /// Adds the next chunk of the trace. The end is not kept; see [`end`](Self::end).
    pub(crate) fn add(&mut self, chunk: &Chunk) {
        let Some(writer) = &mut self.writer else {
            return;
        };
        let written = match chunk {
            Chunk::Strings(strings) => writer.write_strings(strings),
            Chunk::Threads(threads) => writer.write_threads(threads),
            Chunk::Events(block) => writer.write_events(block.thread, block.dropped, &block.events),
            Chunk::Program(program) => writer.write_program(program),
            Chunk::End(_) => return,
        };
        let events = match chunk {
            Chunk::Events(block) => block.events.len(),
            _ => 0,
        };
        self.keep(written, events);
    }

    /// Moves what the writer has written into the list.
    fn keep(&mut self, written: Result<(), WriteError>, events: usize) {
        match (written, &mut self.writer) {
            (Ok(()), Some(writer)) => {
                let bytes = mem::take(writer.output_mut());
                if !bytes.is_empty() {
                    self.chunks.push(bytes.into());
                    self.events.push(events);
                }
            }
            // A recording with a gap must not be saved as if it were complete.
            _ => {
                self.writer = None;
                self.chunks = Vec::new();
                self.events = Vec::new();
            }
        }
    }

    /// The recording so far, or `None` if it cannot be saved.
    pub(crate) fn snapshot(&self) -> Option<Recording> {
        self.writer.as_ref()?;
        Some(Recording {
            chunks: self.chunks.clone(),
            cuts: self.cuts,
            ending: Arc::clone(&self.ending),
        })
    }

    /// Forgets the oldest events until at most this many are left. Names and threads stay, and zones
    /// that go on over the cut begin there. Returns what is left, and how many events that is.
    pub(crate) fn forget_before(&mut self, wanted: usize) -> (TraceBuilder, usize) {
        let mut left: usize = self.events.iter().sum();
        let mut open: BTreeMap<ThreadId, (Timestamp, Vec<StringId>)> = BTreeMap::new();
        let header = self.chunks.first().cloned().unwrap_or_default();
        let old = mem::take(&mut self.chunks).into_iter();
        let mut kept = Vec::new();
        for (bytes, events) in old.zip(mem::take(&mut self.events)) {
            let chunks = read(&header, &bytes);
            if events > 0 && left > wanted {
                left -= events;
                chunks
                    .into_iter()
                    .for_each(|chunk| follow(&mut open, chunk));
            } else {
                kept.push((bytes, events, chunks));
            }
        }
        let times = kept.iter().flat_map(|(.., chunks)| chunks);
        let times = times.filter_map(|chunk| match chunk {
            Chunk::Events(block) => block.events.first(),
            _ => None,
        });
        let cut = times.map(|event| event.time).min().unwrap_or_default();

        let mut builder = TraceBuilder::default();
        for (bytes, events, chunks) in kept {
            if events > 0 {
                // Only before the first events.
                left += self.begin_again(&mut builder, mem::take(&mut open), cut);
            }
            self.chunks.push(bytes);
            self.events.push(events);
            for chunk in chunks {
                // Less than before, so never too much.
                let _ = builder.add(chunk);
            }
        }
        self.cuts += 1;
        (builder, left)
    }

    /// Begins zones at the cut, or after the last event of their thread. Returns how many.
    fn begin_again(
        &mut self,
        builder: &mut TraceBuilder,
        open: BTreeMap<ThreadId, (Timestamp, Vec<StringId>)>,
        cut: Timestamp,
    ) -> usize {
        let mut count = 0;
        for (thread, (last, names)) in open {
            let events = names.into_iter().map(|name| Event {
                time: last.max(cut),
                kind: EventKind::ZoneBegin { name },
            });
            let events: Vec<_> = events.collect();
            if events.is_empty() {
                continue;
            }
            count += events.len();
            let chunk = Chunk::Events(EventBlock {
                thread,
                dropped: 0,
                events,
            });
            self.add(&chunk);
            let _ = builder.add(chunk);
        }
        count
    }

    /// Says how the recording ended. This also reaches the snapshots taken before.
    pub(crate) fn end(&self, ending: Ending) {
        // A recording ends only once.
        let _ = self.ending.set(ending);
    }
}

/// The chunks in some bytes of a trace after its header. They were just written, so they are fine.
fn read(header: &[u8], bytes: &[u8]) -> Vec<Chunk> {
    let mut chunks = Vec::new();
    if bytes == header {
        return chunks;
    }
    if let Ok(mut reader) = TraceReader::new(header.chain(bytes)) {
        while let Ok(Some(chunk)) = reader.next_chunk() {
            chunks.push(chunk);
        }
    }
    chunks
}

/// Keeps track of the zones that are open.
fn follow(open: &mut BTreeMap<ThreadId, (Timestamp, Vec<StringId>)>, chunk: Chunk) {
    let Chunk::Events(block) = chunk else {
        return;
    };
    let (last, names) = open.entry(block.thread).or_default();
    for event in block.events {
        *last = (*last).max(event.time);
        match event.kind {
            EventKind::ZoneBegin { name } => names.push(name),
            EventKind::ZoneEnd => {
                names.pop();
            }
            EventKind::FrameMark { .. } | EventKind::Counter { .. } => {}
        }
    }
}

/// Saves the recording of a document to a file, replacing an existing one. The file appears only
/// once it is complete.
pub(crate) fn save(document: &Document, path: &Path) -> Result<()> {
    let recording = document.recording.as_ref();
    let recording = recording.context(tr!(
        "there is no live recording to save",
        "es gibt keine Live-Aufnahme zum Speichern"
    ))?;
    let ending = recording.ending.get().copied();
    let ending = ending.unwrap_or(document.trace.ending);
    output::create_file(path, true, |file| {
        write(&file, recording, ending, document.trace.end).context(tr!(
            "writing failed; check that there is enough free space",
            "das Schreiben ist misslungen; prüfe, ob genug Platz frei ist"
        ))
    })
}

fn write(file: &File, recording: &Recording, ending: Ending, end: Timestamp) -> Result<()> {
    let mut out = BufWriter::new(file);
    for chunk in &recording.chunks {
        out.write_all(chunk)?;
    }
    // Without this chunk a reader says that the trace is cut off.
    if ending == Ending::Clean {
        out.write_all(&end_chunk(end)?)?;
    }
    out.flush()?;
    drop(out);
    // The old file is replaced next, so the new one has to be on the disk.
    file.sync_all()?;
    Ok(())
}

fn end_chunk(end: Timestamp) -> Result<Vec<u8>, WriteError> {
    let mut writer = TraceWriter::new(Vec::new(), Compression::None)?;
    // The header is there already.
    writer.output_mut().clear();
    writer.finish(end)
}

#[cfg(test)]
pub(crate) mod tests {
    use trace_core::{TraceBuilder, load_file};
    use trace_format::{Event, EventBlock, EventKind, StringId, ThreadId};

    use super::*;
    use crate::output::tests::Folder;

    /// Events of one thread: `zones` zones, the first at `time`.
    fn zones(time: u64, zones: u64) -> Chunk {
        let events = (0..zones).flat_map(|zone| {
            // Irregular times, so that compression cannot make the data tiny.
            let start = time + zone * 100_000 + zone * zone % 65_521;
            let name = StringId(1);
            [
                (start, EventKind::ZoneBegin { name }),
                (start + 1 + zone % 251, EventKind::ZoneEnd),
            ]
        });
        Chunk::Events(EventBlock {
            thread: ThreadId(0),
            dropped: 0,
            events: events
                .map(|(time, kind)| Event {
                    time: Timestamp(time),
                    kind,
                })
                .collect(),
        })
    }

    /// The document of a live recording with this many zones.
    pub(crate) fn recorded(count: u64) -> Document {
        let mut spool = Spool::new();
        let mut builder = TraceBuilder::default();
        let chunk = zones(0, count);
        spool.add(&chunk);
        builder.add(chunk).unwrap();
        document(&spool, &builder)
    }

    fn document(spool: &Spool, builder: &TraceBuilder) -> Document {
        let mut document = Document::new("Live".to_owned(), builder.snapshot());
        document.recording = spool.snapshot();
        document
    }

    #[test]
    fn a_snapshot_learns_the_ending_but_gets_no_later_events() {
        let folder = Folder::new("recording-ending");
        let path = folder.0.join("a.trace");
        let mut spool = Spool::new();
        let mut builder = TraceBuilder::default();
        spool.add(&zones(1_000, 3));
        builder.add(zones(1_000, 3)).unwrap();
        let early = document(&spool, &builder);
        let loaded = || {
            save(&early, &path).unwrap();
            let trace = load_file(&path).unwrap();
            (trace.threads[0].zones.len(), trace.ending)
        };
        assert_eq!(loaded(), (3, Ending::Clean));
        spool.add(&zones(1_000_000, 5));
        spool.end(Ending::CutOff);
        assert_eq!(loaded(), (3, Ending::CutOff));
    }

    #[test]
    fn forgetting_the_oldest_keeps_names_and_open_zones() {
        let folder = Folder::new("recording-cut");
        let path = folder.0.join("a.trace");
        let mut spool = Spool::new();
        let strings = [(1, "Outer"), (2, "Inner")].map(|(id, text)| trace_format::StringDef {
            id: StringId(id),
            text: text.to_owned(),
            color: None,
        });
        spool.add(&Chunk::Strings(strings.into()));
        let events = |thread, events: &[(u64, EventKind)]| {
            let events = events.iter().map(|&(time, kind)| Event {
                time: Timestamp(time),
                kind,
            });
            Chunk::Events(EventBlock {
                thread: ThreadId(thread),
                dropped: 0,
                events: events.collect(),
            })
        };
        let begin = |name| EventKind::ZoneBegin {
            name: StringId(name),
        };
        let end = EventKind::ZoneEnd;
        spool.add(&events(0, &[(10, begin(1)), (11, begin(2)), (12, end)]));
        // This one hangs.
        spool.add(&events(1, &[(13, begin(2))]));
        spool.add(&events(0, &[(30, begin(2)), (31, end)]));
        // Arrives later than events after it.
        spool.add(&events(1, &[(20, end)]));
        spool.add(&events(0, &[(40, end)]));
        let (builder, left) = spool.forget_before(4);
        assert_eq!(left, 6);
        let document = document(&spool, &builder);
        assert_eq!(document.cuts(), 1);
        let found = |trace: &trace_core::Trace| {
            let zones = trace.threads.iter().flat_map(|thread| &thread.zones);
            let zones = zones.map(|zone| {
                let name = trace.name(zone.name).text.clone();
                (name, zone.start.0, zone.end.0, zone.depth)
            });
            zones.collect::<Vec<_>>()
        };
        let expected = [
            ("Outer".to_owned(), 20, 40, 0),
            ("Inner".to_owned(), 30, 31, 1),
            ("Inner".to_owned(), 20, 20, 0),
        ];
        assert_eq!(found(&document.trace), expected);
        // A file has the same.
        save(&document, &path).unwrap();
        assert_eq!(found(&load_file(&path).unwrap()), expected);
        // Again, and everything that comes after it.
        let (_, left) = spool.forget_before(0);
        assert_eq!(left, 0);
        spool.add(&events(0, &[(50, begin(1)), (51, end)]));
        assert_eq!(spool.forget_before(2).1, 2);
    }

    #[test]
    fn a_file_is_replaced_and_a_failure_leaves_nothing_behind() {
        let folder = Folder::new("recording-files");
        let path = folder.0.join("a.trace");
        std::fs::write(&path, "old").unwrap();
        save(&recorded(2), &path).unwrap();
        assert_eq!(load_file(&path).unwrap().threads[0].zones.len(), 2);
        assert_eq!(folder.files(), 1);

        let taken = folder.0.join("folder");
        std::fs::create_dir(&taken).unwrap();
        assert!(save(&recorded(2), &taken).is_err());
        assert!(save(&recorded(2), &folder.0.join("no/such.trace")).is_err());
        assert_eq!(folder.files(), 2);
    }

    #[test]
    fn only_a_live_recording_can_be_saved() {
        let folder = Folder::new("recording-none");
        let path = folder.0.join("a.trace");
        assert!(save(&crate::document::tests::demo(), &path).is_err());
        assert_eq!(folder.files(), 0);
    }

    /// Run with `cargo test --release -p trace-app --lib snapshot_of -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn snapshot_of_a_very_long_recording() {
        // An hour of 16 threads that are written out four times per second.
        let mut spool = Spool::new();
        let chunk = zones(0, 20);
        for _ in 0..3_600 * 4 * 16 {
            spool.add(&chunk);
        }
        let bytes: usize = spool.chunks.iter().map(|chunk| chunk.len()).sum();
        let mut times: Vec<_> = (0..101)
            .map(|_| {
                let start = std::time::Instant::now();
                let snapshot = spool.snapshot();
                let taken = start.elapsed();
                drop(snapshot);
                (taken, start.elapsed() - taken)
            })
            .collect();
        times.sort();
        println!(
            "{} pieces, {bytes} bytes: median snapshot {:?}, freeing it {:?}",
            spool.chunks.len(),
            times[50].0,
            times[50].1
        );
    }

    /// Run with `cargo test --release -p trace-app --lib forgetting_half -- --ignored --nocapture`.
    #[test]
    #[ignore = "a measurement, not a check"]
    fn forgetting_half_of_ten_million_events() {
        let mut spool = Spool::new();
        for block in 0..5_000 {
            spool.add(&zones(block * 1_000_000_000, 1_000));
        }
        let start = std::time::Instant::now();
        let (_builder, left) = spool.forget_before(5_000_000);
        println!("{left} events left after {:?}", start.elapsed());
    }
}
