//! The things a trace consists of.

use crate::{StringId, ThreadId};

/// Whole nanoseconds since the start of the trace.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Timestamp(pub u64);

impl Timestamp {
    /// Nanoseconds from `earlier` to `self`; 0 if `earlier` is actually later.
    pub fn since(self, earlier: Timestamp) -> u64 {
        self.0.saturating_sub(earlier.0)
    }
}

/// A colour chosen by the measured program.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Color {
    /// Red, 0 to 255.
    pub r: u8,
    /// Green, 0 to 255.
    pub g: u8,
    /// Blue, 0 to 255.
    pub b: u8,
}

/// Something that happened at one moment on one thread.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Event {
    /// When it happened.
    pub time: Timestamp,
    /// What happened.
    pub kind: EventKind,
}

/// What an [`Event`] says.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum EventKind {
    /// A zone (a named stretch of work) starts. Zones nest.
    ZoneBegin {
        /// Name of the zone.
        name: StringId,
    },
    /// The innermost open zone of this thread ends.
    ZoneEnd,
    /// One frame of the series `name` ends and the next one starts.
    FrameMark {
        /// Name of the frame series.
        name: StringId,
    },
    /// A measured value, such as audio load or draw calls.
    Counter {
        /// Name of the counter.
        name: StringId,
        /// The new value.
        value: f64,
    },
}

/// Gives a [`StringId`] its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct StringDef {
    /// The id that events use.
    pub id: StringId,
    /// The text.
    pub text: String,
    /// Colour for zones with this name, if the program chose one.
    pub color: Option<Color>,
}

/// Gives a [`ThreadId`] its name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ThreadDef {
    /// The id that event blocks use.
    pub id: ThreadId,
    /// Name to show to the user.
    pub name: String,
}

/// The measured program.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Program {
    /// Name to show to the user.
    pub name: String,
    /// Which build of the program it is, such as a build number. Empty if that is not known.
    pub build: String,
}

/// Consecutive events of one thread.
#[derive(Clone, Debug, PartialEq)]
pub struct EventBlock {
    /// The thread that recorded the events.
    pub thread: ThreadId,
    /// How many events were lost on this thread since its previous block. A zone lost with both
    /// its begin and its end counts once.
    pub dropped: u64,
    /// The events in time order.
    pub events: Vec<Event>,
}

/// One block of a trace.
#[derive(Clone, Debug, PartialEq)]
pub enum Chunk {
    /// Texts. The same definition may appear more than once.
    Strings(Vec<StringDef>),
    /// Threads. The same definition may appear more than once.
    Threads(Vec<ThreadDef>),
    /// Events of one thread.
    Events(EventBlock),
    /// The recording was finished properly at this time.
    End(Timestamp),
    /// The measured program. Traces from before format 1.1 do not have it.
    Program(Program),
}
