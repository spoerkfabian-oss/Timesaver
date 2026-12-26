//! Turns bytes back into events. Never trusts its input.

use std::io::{self, Read};

use crate::layout::{
    CHECKED_HEADER_LEN, CHUNK_HEADER_LEN, COLOR_PRESENT, FLAG_REQUIRED, FORMAT_MAJOR, HEADER_LEN,
    MAGIC, MAX_CHUNK_LEN, MAX_HEADER_LEN, codec, kind, tag,
};
use crate::wire::{Cursor, Malformed};
use crate::{
    Chunk, Color, Event, EventBlock, EventKind, Program, ReadError, StringDef, StringId, ThreadDef,
    ThreadId, Timestamp,
};

/// LZ4 cannot shrink data further than this. Larger claims are damage.
const MAX_LZ4_RATIO: u32 = 255;

/// The end chunk has at most this many bytes: a header and one number.
pub(crate) const END_LEN: usize = CHUNK_HEADER_LEN + 10;

/// How a trace ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Ending {
    /// The recording was finished properly.
    Clean,
    /// The data stops early, for example because the measured program crashed. A damaged length
    /// can look the same.
    CutOff,
    /// A part is damaged. Everything before it was returned.
    Damaged,
}

/// Reads a trace chunk by chunk from a file or another source.
#[derive(Debug)]
pub struct TraceReader<R: Read> {
    input: R,
    ending: Option<Ending>,
    failed: bool,
}

impl<R: Read> TraceReader<R> {
    /// Reads and checks the header.
    ///
    /// The input must block until data arrives: a read that times out ends the reading.
    /// Wrap files in a [`std::io::BufReader`]; the reader makes many small reads.
    pub fn new(mut input: R) -> Result<Self, ReadError> {
        let header = read_up_to(&mut input, HEADER_LEN)?;
        let mut cursor = Cursor::new(&header);
        if cursor.array() != Ok(MAGIC) {
            return Err(ReadError::NotATrace);
        }
        let (Ok(major), Ok(_minor), Ok(header_len)) =
            (cursor.array(), cursor.array::<2>(), cursor.array())
        else {
            return Err(ReadError::NotATrace);
        };
        match u16::from_le_bytes(major) {
            0 => return Err(ReadError::NotATrace),
            1..=FORMAT_MAJOR => {}
            _ => return Err(ReadError::TooNew),
        }
        let header_len = u32::from_le_bytes(header_len);
        if !(HEADER_LEN..=MAX_HEADER_LEN).contains(&header_len) {
            return Err(ReadError::NotATrace);
        }
        // Fields added by later minor versions.
        read_up_to(&mut input, header_len - HEADER_LEN)?;
        Ok(Self {
            input,
            ending: None,
            failed: false,
        })
    }

    /// The next chunk, or `None` at the end; then [`ending`](Self::ending) says how it ended.
    ///
    /// Chunks of unknown type are skipped. After an error there are no more chunks and no ending.
    pub fn next_chunk(&mut self) -> Result<Option<Chunk>, ReadError> {
        while self.ending.is_none() && !self.failed {
            match self.read_chunk().inspect_err(|_| self.failed = true)? {
                Step::Chunk(chunk) => {
                    if matches!(chunk, Chunk::End(_)) {
                        self.ending = Some(Ending::Clean);
                    }
                    return Ok(Some(chunk));
                }
                Step::Skip => {}
                Step::Stop(ending) => self.ending = Some(ending),
            }
        }
        Ok(None)
    }

    /// How the trace ended, or `None` if that is not known: there may be more chunks,
    /// or reading failed.
    pub fn ending(&self) -> Option<Ending> {
        self.ending
    }

    fn read_chunk(&mut self) -> Result<Step, ReadError> {
        let header = read_up_to(&mut self.input, CHUNK_HEADER_LEN as u32)?;
        let Ok(header) = <[u8; CHUNK_HEADER_LEN]>::try_from(header) else {
            return Ok(Step::Stop(Ending::CutOff));
        };
        let [
            t0,
            t1,
            codec,
            flags,
            s0,
            s1,
            s2,
            s3,
            r0,
            r1,
            r2,
            r3,
            c0,
            c1,
            c2,
            c3,
        ] = header;
        let tag = u16::from_le_bytes([t0, t1]);
        let stored_len = u32::from_le_bytes([s0, s1, s2, s3]);
        let raw_len = u32::from_le_bytes([r0, r1, r2, r3]);
        if stored_len > MAX_CHUNK_LEN || raw_len > MAX_CHUNK_LEN {
            return Ok(Step::Stop(Ending::Damaged));
        }
        let stored = read_up_to(&mut self.input, stored_len)?;
        if stored.len() as u64 != u64::from(stored_len) {
            return Ok(Step::Stop(Ending::CutOff));
        }
        let mut checksum = crc32fast::Hasher::new();
        checksum.update(&header[..CHECKED_HEADER_LEN]);
        checksum.update(&stored);
        if checksum.finalize() != u32::from_le_bytes([c0, c1, c2, c3]) {
            return Ok(Step::Stop(Ending::Damaged));
        }

        if !matches!(
            tag,
            tag::STRINGS | tag::THREADS | tag::EVENTS | tag::END | tag::PROGRAM
        ) {
            return if flags & FLAG_REQUIRED != 0 {
                Err(ReadError::TooNew)
            } else {
                Ok(Step::Skip)
            };
        }
        let raw = match codec {
            codec::RAW if stored_len == raw_len => Ok(stored),
            codec::LZ4_BLOCK if raw_len <= stored_len.saturating_mul(MAX_LZ4_RATIO) => {
                lz4_flex::block::decompress(&stored, raw_len as usize)
                    .ok()
                    .filter(|raw| raw.len() as u64 == u64::from(raw_len))
                    .ok_or(Malformed)
            }
            codec::RAW | codec::LZ4_BLOCK => Err(Malformed),
            _ => return Err(ReadError::TooNew),
        };
        Ok(
            match raw
                .map_err(DecodeError::from)
                .and_then(|raw| decode_chunk(tag, &raw))
            {
                Ok(chunk) => Step::Chunk(chunk),
                Err(DecodeError::Malformed) => Step::Stop(Ending::Damaged),
                Err(DecodeError::TooNew) => return Err(ReadError::TooNew),
            },
        )
    }
}

enum DecodeError {
    Malformed,
    TooNew,
}

impl From<Malformed> for DecodeError {
    fn from(_: Malformed) -> Self {
        Self::Malformed
    }
}

enum Step {
    Chunk(Chunk),
    Skip,
    Stop(Ending),
}

/// Reads `len` bytes, or fewer if the input ends. Memory grows only with data that really arrives.
fn read_up_to(input: &mut impl Read, len: u32) -> io::Result<Vec<u8>> {
    let mut bytes = Vec::new();
    input.take(len.into()).read_to_end(&mut bytes)?;
    Ok(bytes)
}

/// Whether a trace of which `tail` is the last part was finished properly. It looks only at the last
/// chunk, so [`END_LEN`] bytes are enough.
pub(crate) fn ends_properly(tail: &[u8]) -> bool {
    (0..tail.len()).any(|start| {
        let mut reader = TraceReader {
            input: &tail[start..],
            ending: None,
            failed: false,
        };
        // The checksum makes sure that this is not by chance.
        matches!(reader.read_chunk(), Ok(Step::Chunk(Chunk::End(_)))) && reader.input.is_empty()
    })
}

fn decode_chunk(tag: u16, raw: &[u8]) -> Result<Chunk, DecodeError> {
    let mut cursor = Cursor::new(raw);
    Ok(match tag {
        tag::STRINGS => Chunk::Strings(decode_records(cursor, decode_string)?),
        tag::THREADS => Chunk::Threads(decode_records(cursor, decode_thread)?),
        tag::EVENTS => Chunk::Events(decode_events(cursor)?),
        tag::END => Chunk::End(Timestamp(cursor.varint()?)),
        tag::PROGRAM => Chunk::Program(Program {
            name: cursor.text()?,
            build: cursor.text()?,
        }),
        _ => return Err(DecodeError::Malformed),
    })
}

fn decode_records<T>(
    mut cursor: Cursor,
    decode: impl Fn(Cursor) -> Result<T, Malformed>,
) -> Result<Vec<T>, Malformed> {
    let mut records = Vec::new();
    while !cursor.is_empty() {
        records.push(decode(cursor.record()?)?);
    }
    Ok(records)
}

fn decode_string(mut record: Cursor) -> Result<StringDef, Malformed> {
    let id = StringId(record.id()?);
    let text = record.text()?;
    let color = u32::from_le_bytes(record.array()?);
    let [_, r, g, b] = color.to_be_bytes();
    let color = (color & COLOR_PRESENT != 0).then_some(Color { r, g, b });
    Ok(StringDef { id, text, color })
}

fn decode_thread(mut record: Cursor) -> Result<ThreadDef, Malformed> {
    Ok(ThreadDef {
        id: ThreadId(record.id()?),
        name: record.text()?,
    })
}

fn decode_events(mut cursor: Cursor) -> Result<EventBlock, DecodeError> {
    let thread = ThreadId(cursor.id()?);
    let mut time = cursor.varint()?;
    let dropped = cursor.varint()?;
    let mut events = Vec::new();
    while !cursor.is_empty() {
        let [kind] = cursor.array()?;
        let mut payload = cursor.record()?;
        // Every kind starts with the time, so unknown kinds keep the clock right.
        time = time.checked_add(payload.varint()?).ok_or(Malformed)?;
        let kind = match kind {
            kind::ZONE_BEGIN => EventKind::ZoneBegin {
                name: StringId(payload.id()?),
            },
            kind::ZONE_END => EventKind::ZoneEnd,
            kind::FRAME_MARK => EventKind::FrameMark {
                name: StringId(payload.id()?),
            },
            kind::COUNTER => EventKind::Counter {
                name: StringId(payload.id()?),
                value: f64::from_le_bytes(payload.array()?),
            },
            kind::FIRST_REQUIRED.. => return Err(DecodeError::TooNew),
            _ => continue,
        };
        events.push(Event {
            time: Timestamp(time),
            kind,
        });
    }
    Ok(EventBlock {
        thread,
        dropped,
        events,
    })
}
