//! Typed ids, so that a thread number can never be mistaken for a name number.

/// A thread of the measured program. Unique within one trace.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ThreadId(pub u32);

/// A text (such as a zone name) that is stored once and referred to by number.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StringId(pub u32);

/// One recorded zone. Not stored in files: zones are numbered per thread in the order they began.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ZoneId {
    /// The thread the zone ran on.
    pub thread: ThreadId,
    /// Position among the zones of that thread.
    pub index: u32,
}

/// One frame of a frame series. Not stored in files: frames are numbered from 0 in time order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FrameId(pub u32);
