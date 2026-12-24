//! Tests of the byte format through the public API.

use std::fs;
use std::io::{ErrorKind, Write};

use trace_format::*;

fn string(id: u32, text: &str, color: Option<Color>) -> StringDef {
    StringDef {
        id: StringId(id),
        text: text.into(),
        color,
    }
}

fn event(time: u64, kind: EventKind) -> Event {
    Event {
        time: Timestamp(time),
        kind,
    }
}

/// A small trace that uses every feature of format version 1.
fn sample_chunks() -> Vec<Chunk> {
    let orange = Color {
        r: 255,
        g: 128,
        b: 0,
    };
    let mut events = vec![event(1_000, EventKind::FrameMark { name: StringId(0) })];
    for i in 0..8 {
        let start = 2_000 + i * 1_000;
        events.push(event(start, EventKind::ZoneBegin { name: StringId(1) }));
        events.push(event(start + 700, EventKind::ZoneEnd));
    }
    events.push(event(
        20_000,
        EventKind::Counter {
            name: StringId(300),
            value: -12.5,
        },
    ));
    vec![
        Chunk::Strings(vec![
            string(0, "Frame", None),
            string(1, "Physik für alle", Some(orange)),
            string(300, "Audio load %", None),
        ]),
        Chunk::Threads(vec![ThreadDef {
            id: ThreadId(7),
            name: "Render Thread".into(),
        }]),
        Chunk::Events(EventBlock {
            thread: ThreadId(7),
            dropped: 3,
            events,
        }),
        Chunk::End(Timestamp(21_000)),
    ]
}

fn write(chunks: &[Chunk], compression: Compression) -> Vec<u8> {
    let mut writer = TraceWriter::new(Vec::new(), compression).unwrap();
    for chunk in chunks {
        match chunk {
            Chunk::Strings(strings) => writer.write_strings(strings).unwrap(),
            Chunk::Threads(threads) => writer.write_threads(threads).unwrap(),
            Chunk::Events(b) => writer.write_events(b.thread, b.dropped, &b.events).unwrap(),
            Chunk::Program(program) => writer.write_program(program).unwrap(),
            Chunk::End(end) => return writer.finish(*end).unwrap(),
        }
    }
    panic!("the last chunk must be the end")
}

fn read(bytes: &[u8]) -> Result<(Vec<Chunk>, Ending), ReadError> {
    let mut reader = TraceReader::new(bytes)?;
    let mut chunks = Vec::new();
    while let Some(chunk) = reader.next_chunk()? {
        chunks.push(chunk);
    }
    Ok((chunks, reader.ending().unwrap()))
}

/// Builds a chunk by hand, to test things this version never writes.
fn raw_chunk(tag: u16, codec: u8, flags: u8, raw_len: u32, stored: &[u8]) -> Vec<u8> {
    let mut chunk = tag.to_le_bytes().to_vec();
    chunk.extend([codec, flags]);
    chunk.extend((stored.len() as u32).to_le_bytes());
    chunk.extend(raw_len.to_le_bytes());
    let mut checksum = crc32fast::Hasher::new();
    checksum.update(&chunk);
    checksum.update(stored);
    chunk.extend(checksum.finalize().to_le_bytes());
    chunk.extend(stored);
    chunk
}

fn plain_chunk(tag: u16, flags: u8, raw: &[u8]) -> Vec<u8> {
    raw_chunk(tag, 0, flags, raw.len() as u32, raw)
}

const HEADER: [u8; 16] = *b"\x89TRC\r\n\x1a\n\x01\0\x01\0\x10\0\0\0";

#[test]
fn everything_survives_a_round_trip() {
    for compression in [Compression::Lz4, Compression::None] {
        let bytes = write(&sample_chunks(), compression);
        let (chunks, ending) = read(&bytes).unwrap();
        assert_eq!(chunks, sample_chunks());
        assert_eq!(ending, Ending::Clean);
    }
    assert!(
        write(&sample_chunks(), Compression::Lz4).len()
            < write(&sample_chunks(), Compression::None).len()
    );
}

/// The reference for other writers, such as the C++ header.
#[test]
fn uncompressed_bytes_are_exactly_as_documented() {
    let mut writer = TraceWriter::new(Vec::new(), Compression::None).unwrap();
    let blue = Color { r: 1, g: 2, b: 3 };
    writer.write_strings(&[string(0, "A", Some(blue))]).unwrap();
    writer
        .write_threads(&[ThreadDef {
            id: ThreadId(1),
            name: "T".into(),
        }])
        .unwrap();
    writer
        .write_events(
            ThreadId(1),
            2,
            &[
                event(300, EventKind::ZoneBegin { name: StringId(0) }),
                event(301, EventKind::ZoneEnd),
                event(301, EventKind::FrameMark { name: StringId(0) }),
                event(
                    303,
                    EventKind::Counter {
                        name: StringId(0),
                        value: 1.0,
                    },
                ),
            ],
        )
        .unwrap();
    let bytes = writer.finish(Timestamp(400)).unwrap();

    let mut expected = HEADER.to_vec();
    expected.extend(plain_chunk(1, 0, &[7, 0, 1, b'A', 3, 2, 1, 1]));
    expected.extend(plain_chunk(2, 0, &[3, 1, 1, b'T']));
    #[rustfmt::skip]
    let events = [
        1, 0xac, 0x02, 2, // thread, base time 300, dropped
        1, 2, 0, 0,
        2, 1, 1,
        3, 2, 0, 0,
        4, 10, 2, 0, 0, 0, 0, 0, 0, 0, 0xf0, 0x3f,
    ];
    expected.extend(plain_chunk(3, 0, &events));
    expected.extend(plain_chunk(4, 0, &[0x90, 0x03]));
    assert_eq!(bytes, expected);
}

#[test]
fn unknown_additions_are_skipped() {
    // A longer header of a newer minor version.
    let mut bytes = HEADER.to_vec();
    bytes[10] = 9;
    bytes[12] = 18;
    bytes.extend([1, 2]);
    bytes.extend(plain_chunk(999, 0, b"future"));
    // A thread and an event with extra fields, and an unknown event that takes 5 ns.
    bytes.extend(plain_chunk(2, 0, &[5, 1, 1, b'T', 9, 9]));
    #[rustfmt::skip]
    bytes.extend(plain_chunk(3, 0, &[
        1, 100, 0,
        2, 3, 1, 9, 9,
        127, 2, 5, 9,
        2, 1, 1,
    ]));
    bytes.extend(plain_chunk(4, 0, &[127, 9]));
    let (chunks, ending) = read(&bytes).unwrap();
    assert_eq!(ending, Ending::Clean);
    assert_eq!(
        chunks,
        [
            Chunk::Threads(vec![ThreadDef {
                id: ThreadId(1),
                name: "T".into()
            }]),
            Chunk::Events(EventBlock {
                thread: ThreadId(1),
                dropped: 0,
                events: vec![
                    event(101, EventKind::ZoneEnd),
                    event(107, EventKind::ZoneEnd)
                ],
            }),
            Chunk::End(Timestamp(127)),
        ]
    );
}

#[test]
fn traces_that_need_a_newer_version_are_refused() {
    let mut newer_major = HEADER.to_vec();
    newer_major[8] = 2;
    assert!(matches!(read(&newer_major), Err(ReadError::TooNew)));

    let mut required_chunk = HEADER.to_vec();
    required_chunk.extend(plain_chunk(999, 1, b"future"));
    assert!(matches!(read(&required_chunk), Err(ReadError::TooNew)));

    let mut required_event = HEADER.to_vec();
    required_event.extend(plain_chunk(3, 0, &[1, 0, 0, 128, 1, 0]));
    assert!(matches!(read(&required_event), Err(ReadError::TooNew)));

    let mut unknown_codec = HEADER.to_vec();
    unknown_codec.extend(raw_chunk(4, 77, 0, 1, &[1]));
    assert!(matches!(read(&unknown_codec), Err(ReadError::TooNew)));
}

#[test]
fn an_error_is_final() {
    let mut bytes = HEADER.to_vec();
    bytes.extend(plain_chunk(999, 1, b"future"));
    bytes.extend(plain_chunk(4, 0, &[1]));
    let mut reader = TraceReader::new(&bytes[..]).unwrap();
    assert!(reader.next_chunk().is_err());
    assert_eq!(reader.next_chunk().unwrap(), None);
    assert_eq!(reader.ending(), None);
}

#[test]
fn other_files_are_refused() {
    for bytes in [
        &b""[..],
        b"\x89TRC",
        b"PK\x03\x04 some other file",
        &HEADER[..12],
    ] {
        assert!(matches!(read(bytes), Err(ReadError::NotATrace)));
    }
    let mut version_zero = HEADER.to_vec();
    version_zero[8] = 0;
    assert!(matches!(read(&version_zero), Err(ReadError::NotATrace)));
    let mut huge_header = HEADER.to_vec();
    huge_header[14] = 1;
    assert!(matches!(read(&huge_header), Err(ReadError::NotATrace)));
}

#[test]
fn a_cut_off_trace_keeps_everything_before_the_cut() {
    let bytes = write(&sample_chunks(), Compression::Lz4);
    let all = sample_chunks();
    let mut most = 0;
    for len in HEADER.len()..bytes.len() {
        let (chunks, ending) = read(&bytes[..len]).unwrap();
        assert_eq!(ending, Ending::CutOff, "cut at {len}");
        assert!(chunks.len() >= most && all.starts_with(&chunks));
        most = chunks.len();
    }
    assert_eq!(most, all.len() - 1);
}

#[test]
fn every_damaged_byte_is_noticed() {
    let bytes = write(&sample_chunks(), Compression::Lz4);
    for position in HEADER.len()..bytes.len() {
        for bit in 0..8 {
            let mut damaged = bytes.clone();
            damaged[position] ^= 1 << bit;
            let (chunks, ending) = read(&damaged).unwrap();
            assert_ne!(ending, Ending::Clean, "byte {position}, bit {bit}");
            assert!(sample_chunks().starts_with(&chunks));
        }
    }
}

#[test]
fn impossible_contents_with_a_valid_checksum_are_damage() {
    let bad: [Vec<u8>; 8] = [
        plain_chunk(1, 0, &[200]),                  // record length cut off
        plain_chunk(2, 0, &[3, 1, 9, b'T']),        // text longer than its record
        plain_chunk(3, 0, &[1, 0, 0, 1, 1, 0]),     // zone without a name
        plain_chunk(4, 0, &[]),                     // end without a time
        raw_chunk(4, 0, 0, 2, &[1]),                // raw data with two lengths
        raw_chunk(4, 1, 0, 16 * 1024 * 1024, &[1]), // claims to unpack to 16 MiB
        raw_chunk(4, 1, 0, 3, &[0xff, 0xff]),       // broken LZ4 data
        raw_chunk(4, 1, 0, 100, &[0x10, 1]),        // unpacks to 1 byte instead of 100
    ];
    for chunk in bad {
        let mut bytes = HEADER.to_vec();
        bytes.extend(&chunk);
        assert_eq!(
            read(&bytes).unwrap(),
            (vec![], Ending::Damaged),
            "{chunk:?}"
        );
    }
    // Times that overflow.
    let mut raw = vec![1];
    raw.extend([0xff; 9]);
    raw.extend([1, 0, 2, 1, 1]);
    let mut bytes = HEADER.to_vec();
    bytes.extend(plain_chunk(3, 0, &raw));
    assert_eq!(read(&bytes).unwrap().1, Ending::Damaged);
}

#[test]
fn claimed_sizes_above_the_limit_are_damage() {
    let mut bytes = HEADER.to_vec();
    let mut chunk = plain_chunk(3, 0, &[]);
    chunk[4..8].fill(0xff);
    bytes.extend(chunk);
    assert_eq!(read(&bytes).unwrap(), (vec![], Ending::Damaged));
}

#[test]
fn long_runs_and_long_texts_are_split_or_shortened() {
    let events: Vec<_> = (0..250_000).map(|i| event(i, EventKind::ZoneEnd)).collect();
    let mut writer = TraceWriter::new(Vec::new(), Compression::Lz4).unwrap();
    writer.write_events(ThreadId(1), 5, &events).unwrap();
    // 4 bytes per letter, and one byte in front, so that the limit falls inside a letter.
    let long = format!("a{}", "🎵".repeat(2_000));
    writer.write_strings(&[string(1, &long, None)]).unwrap();
    let bytes = writer.finish(Timestamp(0)).unwrap();

    let (chunks, ending) = read(&bytes).unwrap();
    assert_eq!(ending, Ending::Clean);
    let mut found = Vec::new();
    let mut dropped = Vec::new();
    for chunk in &chunks {
        match chunk {
            Chunk::Events(block) => {
                found.extend_from_slice(&block.events);
                dropped.push(block.dropped);
            }
            Chunk::Strings(strings) => {
                assert_eq!(strings[0].text.len(), MAX_TEXT_BYTES - 3);
                assert!(long.starts_with(&strings[0].text));
            }
            _ => {}
        }
    }
    assert!(found == events);
    assert_eq!(dropped, [5, 0, 0]);
}

#[test]
fn an_event_out_of_order_never_goes_back_in_time() {
    let mut writer = TraceWriter::new(Vec::new(), Compression::None).unwrap();
    let times = [10, 5, 12].map(|time| event(time, EventKind::ZoneEnd));
    writer.write_events(ThreadId(1), 0, &times).unwrap();
    let bytes = writer.finish(Timestamp(12)).unwrap();
    let Chunk::Events(block) = &read(&bytes).unwrap().0[0] else {
        panic!("expected events")
    };
    let times: Vec<_> = block.events.iter().map(|event| event.time.0).collect();
    assert_eq!(times, [10, 10, 12]);
}

const SAMPLE_FILE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/data/v1.trace");

/// If this fails, files that users already have can no longer be opened. Fix the code, not the file.
#[test]
fn stored_version_1_file_still_loads() {
    let (chunks, ending) = read(&fs::read(SAMPLE_FILE).unwrap()).unwrap();
    assert_eq!(chunks, sample_chunks());
    assert_eq!(ending, Ending::Clean);
}

/// Created the stored file once. Never replaces it.
#[test]
#[ignore = "only needed when a new format version gets its own sample file"]
fn create_missing_sample_file() {
    match fs::File::create_new(SAMPLE_FILE) {
        Ok(mut file) => file
            .write_all(&write(&sample_chunks(), Compression::Lz4))
            .unwrap(),
        Err(error) => assert_eq!(error.kind(), ErrorKind::AlreadyExists),
    }
}

#[test]
fn pieces_taken_from_the_output_add_up_to_the_same_trace() {
    let mut writer = TraceWriter::new(Vec::new(), Compression::Lz4).unwrap();
    let mut pieces = vec![std::mem::take(writer.output_mut())];
    for chunk in sample_chunks() {
        match chunk {
            Chunk::Strings(strings) => writer.write_strings(&strings).unwrap(),
            Chunk::Threads(threads) => writer.write_threads(&threads).unwrap(),
            Chunk::Events(b) => writer.write_events(b.thread, b.dropped, &b.events).unwrap(),
            Chunk::Program(program) => writer.write_program(&program).unwrap(),
            Chunk::End(end) => {
                pieces.push(writer.finish(end).unwrap());
                break;
            }
        }
        pieces.push(std::mem::take(writer.output_mut()));
    }
    assert_eq!(pieces.len(), 5);
    assert_eq!(pieces.concat(), write(&sample_chunks(), Compression::Lz4));
}

#[test]
fn the_program_is_written_with_its_build() {
    let mut chunks = sample_chunks();
    let program = Program {
        name: "Größe".into(),
        build: "1.4".into(),
    };
    chunks.insert(0, Chunk::Program(program));
    for compression in [Compression::None, Compression::Lz4] {
        let bytes = write(&chunks, compression);
        assert_eq!(read(&bytes).unwrap(), (chunks.clone(), Ending::Clean));
    }
    // Later versions may add more to it.
    let mut bytes = write(&[Chunk::End(Timestamp(0))], Compression::None)[..16].to_vec();
    bytes.extend(raw_chunk(5, 0, 0, 6, b"\x01a\x01b??"));
    let (chunks, _) = read(&bytes).unwrap();
    assert!(matches!(&chunks[..], [Chunk::Program(p)] if (&*p.name, &*p.build) == ("a", "b")));
}
