//! Compares two recordings of the same program: what became faster or slower?
//!
//! Recordings are not equally long, so times are averages: per frame if the thread has frames,
//! else per frame of the main series, else per second. With frames, only the time from the first
//! to the last frame mark counts.

use std::collections::HashMap;

use trace_format::ThreadId;

use crate::stats::{DurationStats, frame_stats, top_consumers};
use crate::{FrameSeries, Thread, TimeRange, Trace};

/// What the times of a [`Change`] are divided by.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Unit {
    /// The number of frames of the series with this name.
    Frame(String),
    /// The length of the recording.
    Second,
}

/// How the time of one name has changed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Change {
    /// The name of the zones.
    pub name: String,
    /// What the times are divided by. A name on threads with different units has several entries.
    pub unit: Unit,
    /// Average self time before, in nanoseconds.
    pub before: u64,
    /// Average self time after.
    pub after: u64,
}

/// Frame times of a series that both recordings have.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FrameChange {
    /// The name of the series.
    pub name: String,
    /// Frame times before.
    pub before: DurationStats,
    /// Frame times after.
    pub after: DurationStats,
}

/// The differences between two recordings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Changes {
    /// The first series that both recordings have.
    pub frames: Option<FrameChange>,
    /// All names, sorted by the size of the difference, largest first.
    pub names: Vec<Change>,
}

impl Changes {
    /// Compares two recordings. Names, threads and frame series are matched by their texts.
    pub fn new(before: &Trace, after: &Trace) -> Self {
        let mut names: HashMap<(String, Unit), [f64; 2]> = HashMap::new();
        let sides = [before, after].map(groups);
        for (side, trace) in [before, after].into_iter().enumerate() {
            for (thread, group) in &sides[side] {
                let other = sides[1 - side].get(thread);
                // Times with different units cannot be compared.
                let agreed = other.is_none_or(|other| other.unit == group.unit);
                let (unit, parts, ranges) = if agreed && group.unit != Unit::Second {
                    (group.unit.clone(), group.frames as f64, &group.ranges)
                } else {
                    (Unit::Second, seconds(trace), &HashMap::new())
                };
                for thread in &group.threads {
                    let range = ranges.get(&thread.id).copied().unwrap_or(trace.range());
                    for consumer in top_consumers(trace, range, Some(thread.id)) {
                        let name = trace.name(consumer.name).text.clone();
                        let sums = names.entry((name, unit.clone())).or_default();
                        sums[side] += consumer.self_time as f64 / parts;
                    }
                }
            }
        }
        let changes = names.into_iter().map(|((name, unit), sums)| Change {
            name,
            unit,
            before: sums[0].round() as u64,
            after: sums[1].round() as u64,
        });
        let mut names: Vec<_> = changes.collect();
        names.sort_by(|a, b| {
            let by_size = b.before.abs_diff(b.after).cmp(&a.before.abs_diff(a.after));
            by_size.then_with(|| (&a.name, &a.unit).cmp(&(&b.name, &b.unit)))
        });
        Self {
            frames: frame_change(before, after),
            names,
        }
    }
}

/// All threads with the same name, such as workers, or an audio thread that was started again.
struct Group<'a> {
    threads: Vec<&'a Thread>,
    unit: Unit,
    /// How many frames their times are divided by.
    frames: usize,
    /// The time that these frames cover for each thread. What happened before the first frame,
    /// such as loading, would make the frames look slow.
    ranges: HashMap<ThreadId, TimeRange>,
}

fn groups(trace: &Trace) -> HashMap<&str, Group<'_>> {
    let mut threads: HashMap<&str, Vec<&Thread>> = HashMap::new();
    for thread in &trace.threads {
        threads.entry(&*thread.name).or_default().push(thread);
    }
    let named = threads.into_iter();
    named
        .map(|(name, threads)| (name, Group::new(trace, threads)))
        .collect()
}

impl<'a> Group<'a> {
    fn new(trace: &Trace, threads: Vec<&'a Thread>) -> Self {
        let mut series = trace.frame_series.iter();
        let main = series.find(|series| series.frames().len() > 0);
        let own: Vec<_> = threads
            .iter()
            .map(|thread| own_series(trace, thread))
            .collect();
        let text = |series: &FrameSeries| &trace.name(series.name).text;
        let first = own.first().copied().flatten();
        let same = own.iter().all(|series| series.map(text) == first.map(text));
        let (unit, frames) = match (first, main) {
            _ if !same => (Unit::Second, 0),
            (Some(series), _) => {
                let frames = own.iter().flatten().map(|series| series.frames().len());
                (Unit::Frame(text(series).clone()), frames.sum())
            }
            (None, Some(main)) => (Unit::Frame(text(main).clone()), main.frames().len()),
            (None, None) => (Unit::Second, 0),
        };
        let ranges = threads.iter().zip(&own).filter_map(|(thread, own)| {
            let marks = &own.or(main)?.marks;
            let (start, end) = (*marks.first()?, *marks.last()?);
            Some((thread.id, TimeRange { start, end }))
        });
        Self {
            unit,
            frames,
            ranges: ranges.collect(),
            threads,
        }
    }
}

/// The first series that this thread marked, if it has a complete frame.
fn own_series<'a>(trace: &'a Trace, thread: &Thread) -> Option<&'a FrameSeries> {
    let mut series = trace.frame_series.iter();
    series.find(|series| series.thread == thread.id && series.frames().len() > 0)
}

fn frame_change(before: &Trace, after: &Trace) -> Option<FrameChange> {
    after.frame_series.iter().find_map(|series| {
        let name = &after.name(series.name).text;
        let mut others = before.frame_series.iter();
        let other = others.find(|other| before.name(other.name).text == *name)?;
        Some(FrameChange {
            name: name.clone(),
            before: frame_stats(other)?,
            after: frame_stats(series)?,
        })
    })
}

fn seconds(trace: &Trace) -> f64 {
    // At least a nanosecond, so that nothing is divided by zero.
    trace.range().duration().max(1) as f64 / 1e9
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::TraceBuilder;
    use trace_format::{
        Chunk, Ending, Event, EventBlock, EventKind, StringDef, StringId, ThreadDef, ThreadId,
        Timestamp,
    };

    /// `count` frames of 1000 ns on the thread "Main" with a zone "Work" of `work` ns in each, and
    /// a thread "Audio" with 4 zones "Mix" of 50 ns per frame.
    fn trace(count: u64, work: u64, main_frames: bool, audio_frames: bool) -> Trace {
        // Other ids than in a program that uses the names in another order.
        let shift = work as u32;
        let id = |number: u32| StringId(number + shift);
        let mut builder = TraceBuilder::default();
        let texts = ["Frame", "Work", "Block", "Mix"];
        let strings = texts.iter().zip(0..).map(|(text, number)| StringDef {
            id: id(number),
            text: (*text).to_owned(),
            color: None,
        });
        builder.add(Chunk::Strings(strings.collect())).unwrap();
        let threads = [(0, "Main"), (1, "Audio")].map(|(id, name)| ThreadDef {
            id: ThreadId(id),
            name: name.to_owned(),
        });
        builder.add(Chunk::Threads(threads.into())).unwrap();
        let mut events = [Vec::new(), Vec::new()];
        for frame in 0..count {
            let start = frame * 1_000;
            if main_frames {
                events[0].push((start, EventKind::FrameMark { name: id(0) }));
            }
            events[0].push((start, EventKind::ZoneBegin { name: id(1) }));
            events[0].push((start + work, EventKind::ZoneEnd));
            for block in 0..4 {
                let start = start + block * 250;
                if audio_frames {
                    events[1].push((start, EventKind::FrameMark { name: id(2) }));
                }
                events[1].push((start, EventKind::ZoneBegin { name: id(3) }));
                events[1].push((start + 50, EventKind::ZoneEnd));
            }
        }
        // The last frames need an end.
        let end = Timestamp(count * 1_000);
        if main_frames {
            events[0].push((end.0, EventKind::FrameMark { name: id(0) }));
        }
        if audio_frames {
            events[1].push((end.0, EventKind::FrameMark { name: id(2) }));
        }
        for (events, thread) in events.into_iter().zip(0..) {
            let events = events.into_iter().map(|(time, kind)| Event {
                time: Timestamp(time),
                kind,
            });
            let block = EventBlock {
                thread: ThreadId(thread),
                dropped: 0,
                events: events.collect(),
            };
            builder.add(Chunk::Events(block)).unwrap();
        }
        builder.add(Chunk::End(end)).unwrap();
        builder.finish(Ending::Clean)
    }

    fn change(name: &str, unit: Unit, before: u64, after: u64) -> Change {
        Change {
            name: name.to_owned(),
            unit,
            before,
            after,
        }
    }

    fn frame(name: &str) -> Unit {
        Unit::Frame(name.to_owned())
    }

    #[test]
    fn times_are_averages_so_the_length_does_not_matter() {
        let changes = Changes::new(&trace(10, 300, true, true), &trace(25, 200, true, true));
        assert_eq!(
            changes.names,
            [
                change("Work", frame("Frame"), 300, 200),
                // Four blocks per frame, but this thread is measured by its blocks.
                change("Mix", frame("Block"), 50, 50),
            ]
        );
        let frames = changes.frames.unwrap();
        assert_eq!(frames.name, "Frame");
        assert_eq!((frames.before.count, frames.after.count), (10, 25));
    }

    #[test]
    fn a_thread_without_frames_is_measured_by_the_main_ones() {
        let changes = Changes::new(&trace(10, 300, true, false), &trace(20, 300, true, false));
        assert!(
            changes
                .names
                .contains(&change("Mix", frame("Frame"), 200, 200))
        );
    }

    #[test]
    fn different_units_are_never_mixed() {
        // The audio thread has blocks only in the second recording.
        let changes = Changes::new(&trace(10, 300, true, false), &trace(20, 300, true, true));
        let mix: Vec<_> = changes.names.iter().filter(|c| c.name == "Mix").collect();
        assert_eq!(
            mix,
            [&change("Mix", Unit::Second, 200_000_000, 200_000_000)]
        );

        let changes = Changes::new(&trace(10, 300, false, false), &trace(20, 100, false, false));
        assert_eq!(changes.frames, None);
        let work = change("Work", Unit::Second, 300_000_000, 100_000_000);
        assert_eq!(changes.names[0], work);
    }

    #[test]
    fn names_of_only_one_recording_and_empty_ones_are_fine() {
        let empty = TraceBuilder::default().finish(Ending::Clean);
        let full = trace(10, 300, true, true);
        let changes = Changes::new(&empty, &full);
        assert!(
            changes
                .names
                .contains(&change("Work", frame("Frame"), 0, 300))
        );
        assert_eq!(changes.frames, None);
        let changes = Changes::new(&full, &empty);
        assert!(
            changes
                .names
                .contains(&change("Work", frame("Frame"), 300, 0))
        );
        assert!(Changes::new(&empty, &empty).names.is_empty());
    }

    /// A thread: name, own frame marks, and zones "Work" with start and end.
    type Lane<'a> = (&'a str, &'a [u64], &'a [(u64, u64)]);

    fn threads(all: &[Lane]) -> Trace {
        let mut builder = TraceBuilder::default();
        let strings = [(0, "Work"), (1, "Job")].map(|(id, text)| StringDef {
            id: StringId(id),
            text: text.to_owned(),
            color: None,
        });
        builder.add(Chunk::Strings(strings.into())).unwrap();
        for (id, (name, marks, zones)) in (0..).map(ThreadId).zip(all) {
            let name = (*name).to_owned();
            builder
                .add(Chunk::Threads(vec![ThreadDef { id, name }]))
                .unwrap();
            let mark = |&time| (time, EventKind::FrameMark { name: StringId(1) });
            let mut events: Vec<_> = marks.iter().map(mark).collect();
            for &(start, end) in *zones {
                events.push((start, EventKind::ZoneBegin { name: StringId(0) }));
                events.push((end, EventKind::ZoneEnd));
            }
            events.sort_by_key(|(time, _)| *time);
            let events = events.into_iter().map(|(time, kind)| Event {
                time: Timestamp(time),
                kind,
            });
            let block = EventBlock {
                thread: id,
                dropped: 0,
                events: events.collect(),
            };
            builder.add(Chunk::Events(block)).unwrap();
        }
        builder.add(Chunk::End(Timestamp(1_000))).unwrap();
        builder.finish(Ending::Clean)
    }

    #[test]
    fn the_order_of_threads_with_the_same_name_does_not_matter() {
        let marked: Lane = ("Worker", &[0, 500, 1_000], &[(100, 200)]);
        let plain: Lane = ("Worker", &[], &[(300, 330)]);
        let changes = Changes::new(&threads(&[marked, plain]), &threads(&[plain, marked]));
        // 130 ns in a recording of 1000 ns.
        let work = change("Work", Unit::Second, 130_000_000, 130_000_000);
        assert_eq!(changes.names, [work]);
    }

    #[test]
    fn a_thread_that_was_started_again_counts_as_one() {
        let once = threads(&[("Audio", &[0, 100, 200], &[(0, 50), (100, 150)])]);
        let twice = threads(&[
            ("Audio", &[0, 100], &[(0, 50)]),
            ("Audio", &[100, 200], &[(100, 150)]),
        ]);
        let changes = Changes::new(&once, &twice);
        assert_eq!(changes.names, [change("Work", frame("Job"), 50, 50)]);
    }

    #[test]
    fn work_before_the_first_and_after_the_last_frame_does_not_count() {
        let short = threads(&[("Main", &[100, 200], &[(0, 90), (110, 140), (300, 900)])]);
        let changes = Changes::new(&short, &short);
        assert_eq!(changes.names, [change("Work", frame("Job"), 30, 30)]);
    }
}
