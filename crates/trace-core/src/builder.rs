//! Puts a trace together from its chunks.

use std::collections::HashMap;

use trace_format::{
    Chunk, Color, Ending, Event, EventBlock, EventKind, Program, StringId, ThreadId, Timestamp,
    ZoneId,
};

use crate::{Counter, FrameSeries, Name, Sample, Thread, Trace, Zone};

/// More events than this would use up the memory of a normal computer.
const MAX_EVENTS: usize = 50_000_000;
/// The same for the names, which a small file can have very many of, because it is compressed. More
/// than a live view accepts from a program, so that everything it saves can be opened.
const MAX_NAMES: usize = 256 << 20;

/// The trace has more events or names than fit into memory.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
#[error(
    "this trace is too large (over {MAX_EVENTS} events, or too many names); record a shorter time"
)]
pub struct TooLarge;

/// About how much memory the names in a chunk need, in bytes.
pub fn size_of_names(chunk: &Chunk) -> usize {
    // The entry in a table counts too, so that empty names are not free.
    let size = |text: &String| text.len() + 64;
    match chunk {
        Chunk::Strings(strings) => strings.iter().map(|one| size(&one.text)).sum(),
        Chunk::Threads(threads) => threads.iter().map(|one| size(&one.name)).sum(),
        Chunk::Program(program) => size(&program.name) + size(&program.build),
        Chunk::Events(_) | Chunk::End(_) => 0,
    }
}

/// Collects chunks and turns them into a [`Trace`].
#[derive(Clone, Debug, Default)]
pub struct TraceBuilder {
    program: Option<Program>,
    texts: HashMap<StringId, (String, Option<Color>)>,
    threads: Vec<ThreadState>,
    /// Position of each thread in `threads`.
    thread_positions: HashMap<ThreadId, usize>,
    marks: HashMap<(StringId, ThreadId), Vec<Timestamp>>,
    /// In the order they arrived, which decides between samples with the same time.
    samples: Vec<(StringId, Sample)>,
    /// The time of the first event.
    start: Option<Timestamp>,
    end: Timestamp,
    events: usize,
    /// See [`size_of_names`].
    names: usize,
}

#[derive(Clone, Debug)]
struct ThreadState {
    thread: Thread,
    /// Positions of the zones that have not ended yet, outermost first.
    open: Vec<u32>,
    last_time: Timestamp,
}

impl TraceBuilder {
    /// Adds the next chunk of the trace.
    pub fn add(&mut self, chunk: Chunk) -> Result<(), TooLarge> {
        self.names = self.names.saturating_add(size_of_names(&chunk));
        if self.names > MAX_NAMES {
            return Err(TooLarge);
        }
        match chunk {
            Chunk::Strings(strings) => {
                for string in strings {
                    self.texts.insert(string.id, (string.text, string.color));
                }
            }
            Chunk::Threads(threads) => {
                for thread in threads {
                    self.thread(thread.id).thread.name = thread.name;
                }
            }
            Chunk::Events(block) => self.add_events(block)?,
            Chunk::Program(program) => self.program = Some(program),
            Chunk::End(time) => self.end = self.end.max(time),
        }
        Ok(())
    }

    /// The trace so far, for watching it grow. Positions of threads, zones and frames stay the same
    /// in later snapshots. The list of frame series is sorted, so positions in it may change.
    pub fn snapshot(&self) -> Trace {
        self.clone().finish(Ending::Clean)
    }

    /// The finished trace.
    pub fn finish(self, ending: Ending) -> Trace {
        let end = self.end;
        let names = group_names(self.texts);
        // Ids without a text form one group of their own.
        let mut ids = (0..=u32::MAX).rev().map(StringId);
        let unknown = ids.find(|id| !names.contains_key(id));
        let unknown = unknown.unwrap_or(StringId(u32::MAX));
        let group = |id: StringId| names.get(&id).map_or(unknown, |name| name.group);

        let threads = self.threads.into_iter().map(|mut state| {
            for index in state.open {
                if let Some(zone) = state.thread.zones.get_mut(index as usize) {
                    zone.end = end;
                    zone.unfinished = true;
                }
            }
            state.thread
        });
        let threads = threads.collect();

        // Ids with the same text are one series or counter.
        let mut marks: HashMap<_, Vec<_>> = HashMap::new();
        for ((name, thread), times) in self.marks {
            marks
                .entry((group(name), thread))
                .or_default()
                .extend(times);
        }
        let mut samples: HashMap<_, Vec<Sample>> = HashMap::new();
        for (name, sample) in self.samples {
            samples.entry(group(name)).or_default().push(sample);
        }
        let text = |id: StringId| names.get(&id).map_or("", |name| &*name.text);

        let mut frame_series: Vec<_> = marks
            .into_iter()
            .map(|((name, thread), mut marks)| {
                marks.sort();
                FrameSeries {
                    name,
                    thread,
                    marks,
                }
            })
            .collect();
        frame_series.sort_by_cached_key(|series| {
            let text = text(series.name);
            (text != "Frame", text, series.name, series.thread)
        });
        let mut counters: Vec<_> = samples
            .into_iter()
            .map(|(name, mut samples)| {
                samples.sort_by_key(|sample| sample.time);
                Counter { name, samples }
            })
            .collect();
        counters.sort_by_cached_key(|counter| (text(counter.name), counter.name));

        Trace {
            program: self.program,
            threads,
            thread_positions: self.thread_positions,
            frame_series,
            counters,
            start: self.start.unwrap_or_default(),
            end,
            ending,
            unknown_name: Name {
                text: "(unknown)".to_owned(),
                color: None,
                group: unknown,
            },
            names,
        }
    }

    fn thread(&mut self, id: ThreadId) -> &mut ThreadState {
        let position = *self.thread_positions.entry(id).or_insert_with(|| {
            self.threads.push(ThreadState {
                thread: Thread {
                    id,
                    name: format!("Thread {}", id.0),
                    zones: Vec::new(),
                    dropped: 0,
                    stray_ends: 0,
                },
                open: Vec::new(),
                last_time: Timestamp(0),
            });
            self.threads.len() - 1
        });
        &mut self.threads[position]
    }

    fn add_events(&mut self, block: EventBlock) -> Result<(), TooLarge> {
        self.events = self.events.saturating_add(block.events.len());
        if self.events > MAX_EVENTS {
            return Err(TooLarge);
        }
        let id = block.thread;
        let state = self.thread(id);
        state.thread.dropped = state.thread.dropped.saturating_add(block.dropped);
        let first = block.events.first();
        let first_time = first.map(|event| event.time.max(state.last_time));
        let mut marks = Vec::new();
        let mut samples = Vec::new();
        for Event { time, kind } in block.events {
            // Times of one thread never go back, so that zones always nest properly.
            let time = time.max(state.last_time);
            state.last_time = time;
            match kind {
                EventKind::ZoneBegin { name } => state.begin_zone(name, time),
                EventKind::ZoneEnd => state.end_zone(time),
                EventKind::FrameMark { name } => marks.push((name, time)),
                EventKind::Counter { name, value } => samples.push((name, Sample { time, value })),
            }
        }
        let last_time = state.last_time;
        self.end = self.end.max(last_time);
        self.start = match (self.start, first_time) {
            (Some(start), Some(first)) => Some(start.min(first)),
            (start, first) => start.or(first),
        };
        for (name, time) in marks {
            self.marks.entry((name, id)).or_default().push(time);
        }
        for (name, sample) in samples {
            self.samples.push((name, sample));
        }
        Ok(())
    }
}

impl ThreadState {
    fn begin_zone(&mut self, name: StringId, time: Timestamp) {
        // `MAX_EVENTS` keeps these numbers far below the limit of `u32`.
        let index = self.thread.zones.len() as u32;
        self.thread.zones.push(Zone {
            name,
            start: time,
            end: time,
            parent: self.open.last().map(|&index| ZoneId {
                thread: self.thread.id,
                index,
            }),
            depth: self.open.len() as u32,
            unfinished: false,
        });
        self.open.push(index);
    }

    fn end_zone(&mut self, time: Timestamp) {
        let index = self.open.pop();
        match index.and_then(|index| self.thread.zones.get_mut(index as usize)) {
            Some(zone) => zone.end = time,
            None => self.thread.stray_ends += 1,
        }
    }
}

/// Gives all ids with the same text the same group: the smallest of these ids.
fn group_names(texts: HashMap<StringId, (String, Option<Color>)>) -> HashMap<StringId, Name> {
    let mut texts: Vec<_> = texts.into_iter().collect();
    texts.sort_by_key(|(id, _)| *id);
    let mut groups = HashMap::new();
    let mut names = HashMap::new();
    for (id, (text, color)) in texts {
        let group = *groups.entry(text.clone()).or_insert(id);
        names.insert(id, Name { text, color, group });
    }
    names
}

#[cfg(test)]
mod tests {
    use super::*;
    use trace_format::{StringDef, ThreadDef};

    const T: ThreadId = ThreadId(1);

    fn strings(texts: &[(u32, &str)]) -> Chunk {
        let defs = texts.iter().map(|&(id, text)| StringDef {
            id: StringId(id),
            text: text.into(),
            color: None,
        });
        Chunk::Strings(defs.collect())
    }

    fn events(thread: ThreadId, events: &[(u64, EventKind)]) -> Chunk {
        let events = events.iter().map(|&(time, kind)| Event {
            time: Timestamp(time),
            kind,
        });
        Chunk::Events(EventBlock {
            thread,
            dropped: 1,
            events: events.collect(),
        })
    }

    fn begin(name: u32) -> EventKind {
        EventKind::ZoneBegin {
            name: StringId(name),
        }
    }

    fn mark(name: u32) -> EventKind {
        EventKind::FrameMark {
            name: StringId(name),
        }
    }

    /// A file of 1 MB can have 250 MB of them.
    #[test]
    fn too_many_names_are_an_error() {
        let text = "x".repeat(4096);
        let chunk = strings(&[(0, &*text); 1000]);
        let mut builder = TraceBuilder::default();
        let fitting = MAX_NAMES / size_of_names(&chunk);
        for _ in 0..fitting {
            builder.add(chunk.clone()).unwrap();
        }
        assert_eq!(builder.add(chunk), Err(TooLarge));
    }

    fn build(chunks: impl IntoIterator<Item = Chunk>) -> Trace {
        let mut builder = TraceBuilder::default();
        for chunk in chunks {
            builder.add(chunk).unwrap();
        }
        builder.finish(Ending::Clean)
    }

    use EventKind::ZoneEnd;

    #[test]
    fn zones_nest_across_chunks() {
        let trace = build([
            Chunk::Threads(vec![ThreadDef {
                id: T,
                name: "Render".into(),
            }]),
            events(T, &[(10, begin(0)), (20, begin(1))]),
            events(
                T,
                &[(30, ZoneEnd), (40, begin(2)), (40, ZoneEnd), (50, ZoneEnd)],
            ),
            events(T, &[(60, begin(3)), (70, ZoneEnd)]),
        ]);
        let thread = &trace.threads[0];
        assert_eq!((&*thread.name, thread.dropped), ("Render", 3));
        let zones: Vec<_> = thread
            .zones
            .iter()
            .map(|z| (z.start.0, z.end.0, z.depth, z.parent.map(|p| p.index)))
            .collect();
        assert_eq!(
            zones,
            [
                (10, 50, 0, None),
                (20, 30, 1, Some(0)),
                (40, 40, 1, Some(0)),
                (60, 70, 0, None)
            ]
        );
        let parent = trace.zone(thread.zones[1].parent.unwrap()).unwrap();
        assert_eq!(parent.name, StringId(0));
        assert_eq!(trace.end, Timestamp(70));
    }

    #[test]
    fn a_snapshot_shows_the_trace_so_far_and_keeps_all_positions() {
        let mut builder = TraceBuilder::default();
        let block = [(5_000, begin(0)), (5_010, begin(1)), (5_020, ZoneEnd)];
        builder.add(events(T, &block)).unwrap();
        let early = builder.snapshot();
        assert!(early.threads[0].zones[0].unfinished);
        assert_eq!(early.threads[0].zones[0].end, Timestamp(5_020));

        builder
            .add(events(ThreadId(2), &[(4_990, begin(0))]))
            .unwrap();
        builder.add(events(T, &[(5_100, ZoneEnd)])).unwrap();
        let late = builder.finish(Ending::Clean);
        assert_eq!(late.threads[0].id, early.threads[0].id);
        assert_eq!(late.threads[0].zones[1], early.threads[0].zones[1]);
        assert_eq!(late.threads[0].zones[0].end, Timestamp(5_100));
        // The program had run for a while before the first event.
        assert_eq!(early.range().start, Timestamp(5_000));
        assert_eq!(late.range().start, Timestamp(4_990));
        assert_eq!(late.range().duration(), 110);
    }

    #[test]
    fn unbalanced_zones_are_repaired_and_reported() {
        let trace = build([
            events(
                T,
                &[(5, ZoneEnd), (10, begin(0)), (20, begin(1)), (30, ZoneEnd)],
            ),
            Chunk::End(Timestamp(100)),
        ]);
        let thread = &trace.threads[0];
        assert_eq!(thread.name, "Thread 1");
        assert_eq!(thread.stray_ends, 1);
        assert_eq!(thread.zones[0].end, Timestamp(100));
        assert!(thread.zones[0].unfinished);
        assert!(!thread.zones[1].unfinished);
    }

    #[test]
    fn times_that_go_back_are_held() {
        let trace = build([events(T, &[(50, begin(0))]), events(T, &[(10, ZoneEnd)])]);
        assert_eq!(trace.threads[0].zones[0].duration(), 0);
    }

    #[test]
    fn very_deep_nesting_works() {
        let depth = 100_000;
        let mut list = vec![(1, begin(0)); depth];
        list.extend(vec![(2, ZoneEnd); depth]);
        let trace = build([events(T, &list)]);
        assert_eq!(trace.threads[0].zones.last().unwrap().depth, 99_999);
    }

    #[test]
    fn names_with_the_same_text_belong_together() {
        let trace = build([
            strings(&[(7, "wrong"), (3, "Audio"), (5, "Frame"), (9, "Frame")]),
            strings(&[(7, "Audio")]),
            events(T, &[(1, mark(3)), (2, mark(5)), (3, mark(9)), (4, mark(7))]),
            events(ThreadId(2), &[(8, mark(5))]),
        ]);
        assert_eq!(trace.name(StringId(7)).text, "Audio");
        assert_eq!(trace.name(StringId(7)).group, StringId(3));
        assert_eq!(trace.name(StringId(1234)).text, "(unknown)");
        let series: Vec<_> = trace
            .frame_series
            .iter()
            .map(|s| (s.name.0, s.thread.0, s.marks.len()))
            .collect();
        assert_eq!(series, [(5, 1, 2), (5, 2, 1), (3, 1, 2)]);
    }

    #[test]
    fn frames_lie_between_marks() {
        let trace = build([events(T, &[(10, mark(0)), (30, mark(0)), (35, mark(0))])]);
        let frames: Vec<_> = trace.frame_series[0].frames().collect();
        let short: Vec<_> = frames
            .iter()
            .map(|f| (f.id.0, f.range.start.0, f.range.duration()))
            .collect();
        assert_eq!(short, [(0, 10, 20), (1, 30, 5)]);
    }

    #[test]
    fn samples_with_the_same_time_keep_their_order() {
        // Two ids with one text; hash maps would mix them up at random.
        let samples: Vec<_> = (0..100u32)
            .map(|i| {
                let name = StringId(i % 10);
                let value = f64::from(i);
                (5, EventKind::Counter { name, value })
            })
            .collect();
        let texts: Vec<_> = (0..10).map(|id| (id, "Load")).collect();
        let trace = build([strings(&texts), events(T, &samples)]);
        let values: Vec<_> = trace.counters[0].samples.iter().map(|s| s.value).collect();
        assert_eq!(values, (0..100).map(f64::from).collect::<Vec<_>>());
    }

    #[test]
    fn ids_without_a_text_never_join_a_real_name() {
        let trace = build([
            strings(&[(u32::MAX, "Physics")]),
            events(T, &[(1, mark(1)), (2, mark(2)), (3, mark(u32::MAX))]),
        ]);
        let unknown = trace.name(StringId(1));
        assert_eq!(unknown.text, "(unknown)");
        assert_ne!(unknown.group, StringId(u32::MAX));
        let marks: Vec<_> = trace.frame_series.iter().map(|s| s.marks.len()).collect();
        assert_eq!(marks, [2, 1]);
    }

    #[test]
    fn very_many_threads_stay_fast_and_in_order() {
        // With a linear search per thread this takes minutes.
        let count = 200_000;
        let ids = (0..count).rev().map(ThreadId);
        let defs = ids.clone().map(|id| ThreadDef {
            id,
            name: String::new(),
        });
        let trace = build([Chunk::Threads(defs.collect())]);
        assert!(trace.threads.iter().map(|thread| thread.id).eq(ids));
    }

    #[test]
    fn counters_merge_all_threads_in_time_order() {
        let value = |value| EventKind::Counter {
            name: StringId(0),
            value,
        };
        let trace = build([
            events(T, &[(10, value(1.0)), (30, value(3.0))]),
            events(ThreadId(2), &[(20, value(2.0))]),
        ]);
        let values: Vec<_> = trace.counters[0].samples.iter().map(|s| s.value).collect();
        assert_eq!(values, [1.0, 2.0, 3.0]);
    }
}
