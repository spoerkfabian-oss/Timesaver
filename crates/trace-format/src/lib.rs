//! Events, typed ids and the versioned binary format of `.trace` files.
//!
//! The byte layout is described in `docs/FORMAT.md`. The same bytes go into files and, later,
//! over a local TCP connection.

mod error;
mod event;
mod ids;
mod layout;
mod reader;
mod recordings;
mod wire;
mod writer;

pub use error::{ReadError, WriteError};
pub use event::{
    Chunk, Color, Event, EventBlock, EventKind, Program, StringDef, ThreadDef, Timestamp,
};
pub use ids::{FrameId, StringId, ThreadId, ZoneId};
pub use layout::{FORMAT_MAJOR, FORMAT_MINOR, MAX_TEXT_BYTES};
pub use reader::{Ending, TraceReader};
pub use recordings::{
    OwnRecording, Recording, RecordingId, Summary, create_private_folder, list_recordings,
    prune_recordings, recordings_folder,
};
pub use writer::{Compression, TraceWriter};
