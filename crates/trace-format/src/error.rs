//! Errors of reading and writing traces. The texts tell the user what to do.
//! The cause given by the system is the error's `source`, as usual in Rust.

use std::io;

/// Why a trace cannot be read at all.
///
/// Damage after the header is not an error: everything before it is still returned, and
/// [`TraceReader::ending`](crate::TraceReader::ending) reports it.
#[derive(Debug, thiserror::Error)]
pub enum ReadError {
    /// The data does not start like a trace.
    #[error("this is not a .trace file, or its beginning is damaged; choose a different file")]
    NotATrace,
    /// Written by a newer version in a way this version cannot read.
    #[error("this trace was recorded by a newer version; update the viewer to open it")]
    TooNew,
    /// The system could not read the data.
    #[error("the trace could not be read; check the file and try again")]
    Io(#[from] io::Error),
}

/// Why a trace could not be written.
#[derive(Debug, thiserror::Error)]
pub enum WriteError {
    /// The system could not write the data.
    #[error("the trace could not be written; check the free disk space and the folder")]
    Io(#[from] io::Error),
}
