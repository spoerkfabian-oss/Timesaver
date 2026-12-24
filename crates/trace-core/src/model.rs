//! A loaded trace.

use std::collections::HashMap;

use trace_format::{Color, Ending, FrameId, Program, StringId, ThreadId, Timestamp, ZoneId};

/// A loaded trace. Built by [`TraceBuilder`](crate::TraceBuilder).
#[derive(Clone, Debug)]
pub struct Trace {
    pub(crate) names: HashMap<StringId, Name>,
    pub(crate) unknown_name: Name,
    pub(crate) thread_positions: HashMap<ThreadId, usize>,
    /// The measured program, unless the trace is from before the format had it.
    pub program: Option<Program>,
    /// All threads, in the order they first appeared.
    pub threads: Vec<Thread>,
    /// All frame series. A series called "Frame" comes first.
    pub frame_series: Vec<FrameSeries>,
    /// All counters, sorted by name.
    pub counters: Vec<Counter>,
    /// The time of the first event, or 0 without events. Late if a viewer connected to a program
    /// that was already running.
    pub start: Timestamp,
    /// The end of the trace.
    pub end: Timestamp,
    /// Whether the trace is complete.
    pub ending: Ending,
}

/// The text behind a [`StringId`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Name {
    /// The text.
    pub text: String,
    /// The colour chosen by the measured program.
    pub color: Option<Color>,
    /// The same for all names with this text. Use it to group zones by name.
    pub group: StringId,
}

/// One thread of the measured program.
#[derive(Clone, Debug, PartialEq)]
pub struct Thread {
    /// Its id.
    pub id: ThreadId,
    /// Its name.
    pub name: String,
    /// All zones in the order they began, so each parent comes before its children.
    /// The position is [`ZoneId::index`].
    pub zones: Vec<Zone>,
    /// How many events were lost because the buffer was full.
    pub dropped: u64,
    /// How many zone ends had no begin and were ignored.
    pub stray_ends: u64,
}

/// One recorded stretch of work.
#[derive(Clone, Debug, PartialEq)]
pub struct Zone {
    /// Its name.
    pub name: StringId,
    /// When it began.
    pub start: Timestamp,
    /// When it ended.
    pub end: Timestamp,
    /// The zone around it.
    pub parent: Option<ZoneId>,
    /// How many zones are around it.
    pub depth: u32,
    /// The trace ended before the zone did; `end` is the end of the trace.
    pub unfinished: bool,
}

impl Zone {
    /// How long it took, in nanoseconds.
    pub fn duration(&self) -> u64 {
        self.end.since(self.start)
    }
}

/// Frames of one kind, such as rendered frames or audio blocks, marked on one thread.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameSeries {
    /// Its name.
    pub name: StringId,
    /// The thread that marked the frames.
    pub thread: ThreadId,
    /// The frame marks in time order. A frame lasts from one mark to the next.
    pub marks: Vec<Timestamp>,
}

/// One frame.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Frame {
    /// Its number within the series.
    pub id: FrameId,
    /// From its first mark to the next one.
    pub range: TimeRange,
}

impl FrameSeries {
    /// All complete frames in time order.
    pub fn frames(&self) -> impl ExactSizeIterator<Item = Frame> + '_ {
        self.marks
            .windows(2)
            .enumerate()
            .map(|(index, marks)| Frame {
                id: FrameId(index as u32),
                range: TimeRange {
                    start: marks[0],
                    end: marks[1],
                },
            })
    }
}

/// A stretch of time. The start belongs to it, the end does not.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TimeRange {
    /// Its first moment.
    pub start: Timestamp,
    /// The first moment after it.
    pub end: Timestamp,
}

impl TimeRange {
    /// Its length in nanoseconds.
    pub fn duration(self) -> u64 {
        self.end.since(self.start)
    }
}

/// A measured value over time.
#[derive(Clone, Debug, PartialEq)]
pub struct Counter {
    /// Its name.
    pub name: StringId,
    /// All values in time order, from all threads.
    pub samples: Vec<Sample>,
}

/// The value of a counter from one moment on.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Sample {
    /// When it was recorded.
    pub time: Timestamp,
    /// The value.
    pub value: f64,
}

impl Trace {
    /// The name behind an id. Damaged traces may lack it; then its text is "(unknown)".
    pub fn name(&self, id: StringId) -> &Name {
        self.names.get(&id).unwrap_or(&self.unknown_name)
    }

    /// What [`name`](Self::name) returns for ids without a name.
    pub fn unknown_name(&self) -> &Name {
        &self.unknown_name
    }

    /// All names with their ids, in no particular order.
    pub fn names(&self) -> impl Iterator<Item = (StringId, &Name)> {
        self.names.iter().map(|(id, name)| (*id, name))
    }

    /// The zone with this id.
    pub fn zone(&self, id: ZoneId) -> Option<&Zone> {
        self.thread(id.thread)?.zones.get(id.index as usize)
    }

    /// The thread with this id.
    pub fn thread(&self, id: ThreadId) -> Option<&Thread> {
        self.threads.get(self.thread_position(id)?)
    }

    /// The position of the thread with this id in [`threads`](Self::threads).
    pub fn thread_position(&self, id: ThreadId) -> Option<usize> {
        self.thread_positions.get(&id).copied()
    }

    /// The whole trace as a range, from its first event.
    pub fn range(&self) -> TimeRange {
        TimeRange {
            start: self.start,
            end: self.end,
        }
    }

    /// How many events were lost on all threads together.
    pub fn dropped(&self) -> u64 {
        let dropped = self.threads.iter().map(|thread| thread.dropped);
        dropped.fold(0, u64::saturating_add)
    }
}
