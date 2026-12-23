//! Loading a trace from bytes or a file.

use std::fs::File;
use std::io::{BufReader, Read};
use std::path::Path;

use trace_format::{Ending, ReadError, TraceReader};

use crate::{TooLarge, Trace, TraceBuilder};

/// Why a trace cannot be loaded.
#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    /// It cannot be read.
    #[error(transparent)]
    Read(#[from] ReadError),
    /// It does not fit into memory.
    #[error(transparent)]
    TooLarge(#[from] TooLarge),
}

/// Loads a whole trace. If it is cut off or damaged, everything before that point is loaded and
/// [`Trace::ending`] says so.
pub fn load(input: impl Read) -> Result<Trace, LoadError> {
    let mut reader = TraceReader::new(input)?;
    let mut builder = TraceBuilder::default();
    while let Some(chunk) = reader.next_chunk()? {
        builder.add(chunk)?;
    }
    Ok(builder.finish(reader.ending().unwrap_or(Ending::CutOff)))
}

/// Loads a `.trace` file.
pub fn load_file(path: impl AsRef<Path>) -> Result<Trace, LoadError> {
    let file = File::open(path).map_err(ReadError::Io)?;
    load(BufReader::new(file))
}
