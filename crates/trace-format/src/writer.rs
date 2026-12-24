//! Turns events into bytes.

use std::io::Write;

use crate::layout::{
    CHECKED_HEADER_LEN, CHUNK_HEADER_LEN, COLOR_PRESENT, FORMAT_MAJOR, FORMAT_MINOR, HEADER_LEN,
    MAGIC, MAX_TEXT_BYTES, codec, kind, tag,
};
use crate::wire::{put_text, put_varint};
use crate::{Event, EventKind, Program, StringDef, ThreadDef, ThreadId, Timestamp, WriteError};

/// Longer runs of events are split, which keeps every chunk far below the size limit
/// (an event takes at most 25 bytes).
const MAX_EVENTS_PER_CHUNK: usize = 100_000;
/// A new chunk is started once definitions reach this size.
const DEFINITIONS_CHUNK_LEN: usize = 1024 * 1024;

/// Whether chunks are compressed.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Compression {
    /// LZ4, where it makes the chunk smaller.
    #[default]
    Lz4,
    /// Never.
    None,
}

/// Writes a trace. Each call writes complete chunks at once, so if the program crashes,
/// everything written before stays readable.
#[derive(Debug)]
pub struct TraceWriter<W: Write> {
    out: W,
    compression: Compression,
    raw: Vec<u8>,
    chunk: Vec<u8>,
}

impl<W: Write> TraceWriter<W> {
    /// Starts a trace by writing its header.
    pub fn new(mut out: W, compression: Compression) -> Result<Self, WriteError> {
        let mut header = MAGIC.to_vec();
        header.extend(FORMAT_MAJOR.to_le_bytes());
        header.extend(FORMAT_MINOR.to_le_bytes());
        header.extend(HEADER_LEN.to_le_bytes());
        out.write_all(&header)?;
        Ok(Self {
            out,
            compression,
            raw: Vec::new(),
            chunk: Vec::new(),
        })
    }

    /// Says which program is measured. Belongs at the start of the trace.
    pub fn write_program(&mut self, program: &Program) -> Result<(), WriteError> {
        self.raw.clear();
        put_text(&mut self.raw, shortened(&program.name));
        put_text(&mut self.raw, shortened(&program.build));
        self.flush_chunk(tag::PROGRAM)
    }

    /// Writes texts. They must be written before events that use them.
    pub fn write_strings(&mut self, strings: &[StringDef]) -> Result<(), WriteError> {
        self.write_definitions(tag::STRINGS, strings, |out, def| {
            put_varint(out, def.id.0.into());
            put_text(out, shortened(&def.text));
            let color = def.color.map_or(0, |c| {
                COLOR_PRESENT | u32::from_be_bytes([0, c.r, c.g, c.b])
            });
            out.extend(color.to_le_bytes());
        })
    }

    /// Writes thread names. They must be written before events of these threads.
    pub fn write_threads(&mut self, threads: &[ThreadDef]) -> Result<(), WriteError> {
        self.write_definitions(tag::THREADS, threads, |out, def| {
            put_varint(out, def.id.0.into());
            put_text(out, shortened(&def.name));
        })
    }

    /// Writes consecutive events of one thread, in time order.
    ///
    /// `dropped` says how many events were lost since the previous call for this thread.
    pub fn write_events(
        &mut self,
        thread: ThreadId,
        mut dropped: u64,
        events: &[Event],
    ) -> Result<(), WriteError> {
        let mut rest = events;
        while dropped > 0 || !rest.is_empty() {
            let (now, later) = rest.split_at(rest.len().min(MAX_EVENTS_PER_CHUNK));
            rest = later;
            self.raw.clear();
            let base = now.first().map_or(0, |event| event.time.0);
            put_varint(&mut self.raw, thread.0.into());
            put_varint(&mut self.raw, base);
            put_varint(&mut self.raw, dropped);
            dropped = 0;
            let mut last = base;
            for event in now {
                put_event(&mut self.raw, last, event);
                last = last.max(event.time.0);
            }
            self.flush_chunk(tag::EVENTS)?;
        }
        Ok(())
    }

    /// The output, so that a caller can take away what has been written so far. Every call writes
    /// complete chunks, so the pieces taken in between and put together again are the same trace.
    pub fn output_mut(&mut self) -> &mut W {
        &mut self.out
    }

    /// Marks the trace as properly finished at `end` and returns the output.
    pub fn finish(mut self, end: Timestamp) -> Result<W, WriteError> {
        self.raw.clear();
        put_varint(&mut self.raw, end.0);
        self.flush_chunk(tag::END)?;
        self.out.flush()?;
        Ok(self.out)
    }

    fn write_definitions<T>(
        &mut self,
        tag: u16,
        definitions: &[T],
        encode: impl Fn(&mut Vec<u8>, &T),
    ) -> Result<(), WriteError> {
        self.raw.clear();
        let mut record = Vec::new();
        for definition in definitions {
            record.clear();
            encode(&mut record, definition);
            put_varint(&mut self.raw, record.len() as u64);
            self.raw.extend_from_slice(&record);
            if self.raw.len() >= DEFINITIONS_CHUNK_LEN {
                self.flush_chunk(tag)?;
            }
        }
        if !self.raw.is_empty() {
            self.flush_chunk(tag)?;
        }
        Ok(())
    }

    /// Writes `self.raw` as one chunk and empties it.
    fn flush_chunk(&mut self, tag: u16) -> Result<(), WriteError> {
        let compressed = match self.compression {
            Compression::Lz4 => Some(lz4_flex::block::compress(&self.raw)),
            Compression::None => None,
        }
        .filter(|compressed| compressed.len() < self.raw.len());
        let (codec, stored) = match &compressed {
            Some(compressed) => (codec::LZ4_BLOCK, compressed),
            None => (codec::RAW, &self.raw),
        };

        // Lengths fit into u32: chunks are split far below the format's limit.
        self.chunk.clear();
        self.chunk.extend(tag.to_le_bytes());
        self.chunk.extend([codec, 0]);
        self.chunk.extend((stored.len() as u32).to_le_bytes());
        self.chunk.extend((self.raw.len() as u32).to_le_bytes());
        debug_assert_eq!(self.chunk.len(), CHECKED_HEADER_LEN);
        let mut checksum = crc32fast::Hasher::new();
        checksum.update(&self.chunk);
        checksum.update(stored);
        self.chunk.extend(checksum.finalize().to_le_bytes());
        debug_assert_eq!(self.chunk.len(), CHUNK_HEADER_LEN);
        self.chunk.extend_from_slice(stored);
        self.raw.clear();
        self.out.write_all(&self.chunk)?;
        Ok(())
    }
}

fn put_event(out: &mut Vec<u8>, last: u64, event: &Event) {
    let mut payload = Vec::with_capacity(24);
    // An event out of order gets the time of the one before it.
    put_varint(&mut payload, event.time.0.saturating_sub(last));
    let kind = match event.kind {
        EventKind::ZoneBegin { name } => {
            put_varint(&mut payload, name.0.into());
            kind::ZONE_BEGIN
        }
        EventKind::ZoneEnd => kind::ZONE_END,
        EventKind::FrameMark { name } => {
            put_varint(&mut payload, name.0.into());
            kind::FRAME_MARK
        }
        EventKind::Counter { name, value } => {
            put_varint(&mut payload, name.0.into());
            payload.extend(value.to_le_bytes());
            kind::COUNTER
        }
    };
    out.push(kind);
    put_varint(out, payload.len() as u64);
    out.extend_from_slice(&payload);
}

fn shortened(text: &str) -> &str {
    &text[..text.floor_char_boundary(MAX_TEXT_BYTES)]
}
