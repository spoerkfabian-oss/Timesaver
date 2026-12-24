//! Reads a recording that is spread over several files, as the crash memory writes it.

use std::collections::HashMap;
use std::io::Read;

use trace_format::{
    Chunk, Ending, Event, EventBlock, EventKind, ReadError, ThreadId, Timestamp, TraceReader,
};

use crate::{LoadError, TooLarge};

/// Reads the parts of one recording, oldest first, as if they were one trace, and gives each chunk
/// to `take`. Returns how the last part ended, or [`Ending::Damaged`] if any part is damaged.
///
/// Each part is a whole trace. It begins with a "begin" for every zone that is open at that time, so
/// that it can also be read alone. Together with the part before, these begins would be repetitions,
/// so they are left out.
///
/// Parts without a readable header are left out: the program may have ended just when it began one.
/// It is an error only if no part is readable.
pub fn read_parts<R: Read>(
    parts: impl IntoIterator<Item = R>,
    mut take: impl FnMut(Chunk) -> Result<(), TooLarge>,
) -> Result<Ending, LoadError> {
    let mut threads: HashMap<ThreadId, Zones> = HashMap::new();
    let mut damaged = false;
    let mut end = None;
    let mut ending = None;
    let mut problem = None;
    for part in parts {
        let mut reader = match TraceReader::new(part) {
            Ok(reader) => reader,
            Err(error @ ReadError::TooNew) => return Err(error.into()),
            Err(error) => {
                problem = Some(error);
                continue;
            }
        };
        let first = ending.is_none();
        if ending.is_some_and(|ending| ending != Ending::Clean) {
            // Something is missing in between, so nobody knows which zones went on.
            for (&thread, zones) in &mut threads {
                zones.end_all(thread, &mut take)?;
            }
        }
        for zones in threads.values_mut() {
            zones.repeated = zones.open;
        }
        end = None;
        while let Some(chunk) = reader.next_chunk()? {
            match chunk {
                Chunk::Events(mut block) => {
                    threads.entry(block.thread).or_default().add(&mut block);
                    take(Chunk::Events(block))?;
                }
                // Only the last one counts.
                Chunk::End(time) => end = Some(time),
                Chunk::Program(_) if !first => {}
                chunk => take(chunk)?,
            }
        }
        let reached = reader.ending().unwrap_or(Ending::CutOff);
        damaged |= reached == Ending::Damaged;
        ending = Some(reached);
    }
    let Some(ending) = ending else {
        return Err(problem.unwrap_or(ReadError::NotATrace).into());
    };
    if let Some(end) = end {
        take(Chunk::End(end))?;
    }
    // A part that could not even be begun means that the program ended early.
    Ok(match ending {
        _ if damaged => Ending::Damaged,
        _ if problem.is_some() => Ending::CutOff,
        ending => ending,
    })
}

/// The open zones of one thread.
#[derive(Default)]
struct Zones {
    open: usize,
    /// How many begins at the start of the current part repeat zones of the part before.
    repeated: usize,
    last_time: Timestamp,
}

impl Zones {
    /// Counts the events and takes out the repeated begins.
    fn add(&mut self, block: &mut EventBlock) {
        let begins = |event: &&Event| matches!(event.kind, EventKind::ZoneBegin { .. });
        let repeated = block.events.iter().take(self.repeated);
        let repeated = repeated.take_while(begins).count();
        block.events.drain(..repeated);
        self.repeated -= repeated;
        for event in &block.events {
            // Anything else ends the repetition.
            self.repeated = 0;
            self.last_time = self.last_time.max(event.time);
            match event.kind {
                EventKind::ZoneBegin { .. } => self.open += 1,
                EventKind::ZoneEnd => self.open = self.open.saturating_sub(1),
                _ => {}
            }
        }
    }

    fn end_all(
        &mut self,
        thread: ThreadId,
        take: &mut impl FnMut(Chunk) -> Result<(), TooLarge>,
    ) -> Result<(), TooLarge> {
        let end = Event {
            time: self.last_time,
            kind: EventKind::ZoneEnd,
        };
        let events = vec![end; std::mem::take(&mut self.open)];
        take(Chunk::Events(EventBlock {
            thread,
            dropped: 0,
            events,
        }))
    }
}

#[cfg(test)]
mod tests {
    use trace_format::{Compression, Program, StringDef, StringId, ThreadDef, TraceWriter};

    use super::*;
    use crate::{Trace, TraceBuilder};

    const MAIN: ThreadId = ThreadId(3);
    const LOOP: EventKind = EventKind::ZoneBegin { name: StringId(0) };
    const WORK: EventKind = EventKind::ZoneBegin { name: StringId(1) };
    const END: EventKind = EventKind::ZoneEnd;

    fn part(events: &[(u64, EventKind)], end: Option<u64>) -> Vec<u8> {
        let mut writer = TraceWriter::new(Vec::new(), Compression::Lz4).unwrap();
        let program = Program {
            name: "Game".to_owned(),
            build: "7".to_owned(),
        };
        writer.write_program(&program).unwrap();
        let thread = ThreadDef {
            id: MAIN,
            name: "Main".to_owned(),
        };
        writer.write_threads(&[thread]).unwrap();
        let strings = [(0, "Loop"), (1, "Work")].map(|(id, text)| StringDef {
            id: StringId(id),
            text: text.to_owned(),
            color: None,
        });
        writer.write_strings(&strings).unwrap();
        // One event per block, so that nothing depends on how they are divided.
        for &(time, kind) in events {
            let time = Timestamp(time);
            writer
                .write_events(MAIN, 0, &[Event { time, kind }])
                .unwrap();
        }
        match end {
            Some(end) => writer.finish(Timestamp(end)).unwrap(),
            None => std::mem::take(writer.output_mut()),
        }
    }

    fn read(parts: &[&[u8]]) -> Result<(Trace, usize), LoadError> {
        let mut builder = TraceBuilder::default();
        let mut programs = 0;
        let ending = read_parts(parts.iter().copied(), |chunk| {
            programs += usize::from(matches!(chunk, Chunk::Program(_)));
            builder.add(chunk)
        })?;
        Ok((builder.finish(ending), programs))
    }

    /// Start, end, depth and whether it has no end.
    fn zones(trace: &Trace) -> Vec<(u64, u64, u32, bool)> {
        assert_eq!(trace.threads[0].stray_ends, 0);
        let zones = trace.threads[0].zones.iter();
        zones
            .map(|zone| (zone.start.0, zone.end.0, zone.depth, zone.unfinished))
            .collect()
    }

    #[test]
    fn a_zone_over_several_parts_is_one_zone() {
        let first = part(&[(10, LOOP), (20, WORK)], Some(29));
        let second = part(&[(30, LOOP), (30, WORK), (35, END), (36, WORK)], Some(39));
        let third = part(&[(40, LOOP), (40, WORK), (45, END), (50, END)], None);
        let (trace, programs) = read(&[&first, &second, &third]).unwrap();
        assert_eq!(
            zones(&trace),
            [(10, 50, 0, false), (20, 35, 1, false), (36, 45, 1, false)]
        );
        assert_eq!((trace.ending, programs), (Ending::CutOff, 1));

        // Alone, a later part shows the zones that were open.
        let (trace, _) = read(&[&third]).unwrap();
        assert_eq!(zones(&trace), [(40, 50, 0, false), (40, 45, 1, false)]);
    }

    #[test]
    fn a_program_that_ends_while_it_begins_a_part_loses_nothing() {
        let first = part(&[(10, LOOP), (20, END)], Some(25));
        for last in [&[][..], &first[..7]] {
            let (trace, _) = read(&[&first, last]).unwrap();
            assert_eq!(zones(&trace), [(10, 20, 0, false)]);
            assert_eq!(trace.ending, Ending::CutOff);
        }
        assert!(matches!(
            read(&[&[]]),
            Err(LoadError::Read(ReadError::NotATrace))
        ));
        assert!(read(&[]).is_err());
    }

    #[test]
    fn a_saved_recording_ends_properly() {
        let first = part(&[(10, LOOP)], Some(20));
        let second = part(&[(20, LOOP)], Some(40));
        let (trace, _) = read(&[&first, &second]).unwrap();
        assert_eq!(zones(&trace), [(10, 40, 0, true)]);
        assert_eq!((trace.ending, trace.end), (Ending::Clean, Timestamp(40)));
    }

    #[test]
    fn a_damaged_part_does_not_spoil_the_next() {
        let whole = part(&[(10, LOOP), (20, WORK), (22, END), (25, END)], Some(29));
        let mut damaged = whole.clone();
        // The checksum of the last event before the END chunk no longer fits.
        let position = whole.len() - 30;
        damaged[position] ^= 0xff;
        let next = part(&[(30, WORK), (35, END)], None);
        let (trace, _) = read(&[&damaged, &next]).unwrap();
        let zones = zones(&trace);
        assert_eq!(zones.last(), Some(&(30, 35, 0, false)), "{zones:?}");
        assert!(zones.iter().all(|zone| !zone.3));
        assert_eq!(trace.ending, Ending::Damaged);
    }
}
