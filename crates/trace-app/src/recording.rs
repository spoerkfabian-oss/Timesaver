//! Keeps a copy of a live recording in memory, so that the window can save it at any time.
//!
//! The chunks are encoded again as they arrive. The copy is small because it is compressed, and
//! nothing is written to disk until the user asks for it.

use std::fs::File;
use std::io::{BufWriter, Write};
use std::mem;
use std::path::Path;
use std::sync::{Arc, OnceLock};

use anyhow::{Context, Result};
use trace_format::{Chunk, Compression, Ending, Timestamp, TraceWriter, WriteError};

use crate::document::Document;
use crate::output;

/// Collects the chunks of one recording as the bytes of a trace file.
#[derive(Debug)]
pub(crate) struct Spool {
    /// `None` once something could not be encoded. Then there is nothing to save.
    writer: Option<TraceWriter<Vec<u8>>>,
    /// The header and then one or more chunks each.
    chunks: Vec<Arc<[u8]>>,
    ending: Arc<OnceLock<Ending>>,
}

/// The recording up to one moment. Cloning it does not copy the data.
#[derive(Clone, Debug)]
pub(crate) struct Recording {
    chunks: Vec<Arc<[u8]>>,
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
            ending: Arc::default(),
        };
        // The header.
        spool.keep(Ok(()));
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
        self.keep(written);
    }

    /// Moves what the writer has written into the list.
    fn keep(&mut self, written: Result<(), WriteError>) {
        match (written, &mut self.writer) {
            (Ok(()), Some(writer)) => {
                let bytes = mem::take(writer.output_mut());
                if !bytes.is_empty() {
                    self.chunks.push(bytes.into());
                }
            }
            // A recording with a gap must not be saved as if it were complete.
            _ => {
                self.writer = None;
                self.chunks = Vec::new();
            }
        }
    }

    /// The recording so far, or `None` if it cannot be saved.
    pub(crate) fn snapshot(&self) -> Option<Recording> {
        self.writer.as_ref()?;
        Some(Recording {
            chunks: self.chunks.clone(),
            ending: Arc::clone(&self.ending),
        })
    }

    /// Says how the recording ended. This also reaches the snapshots taken before.
    pub(crate) fn end(&self, ending: Ending) {
        // A recording ends only once.
        let _ = self.ending.set(ending);
    }
}

/// Saves the recording of a document to a file, replacing an existing one. The file appears only
/// once it is complete.
pub(crate) fn save(document: &Document, path: &Path) -> Result<()> {
    let recording = document.recording.as_ref();
    let recording = recording.context("there is no live recording to save")?;
    let ending = recording.ending.get().copied();
    let ending = ending.unwrap_or(document.trace.ending);
    output::create_file(path, true, |file| {
        write(&file, recording, ending, document.trace.end)
            .context("writing failed; check that there is enough free space")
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
}
