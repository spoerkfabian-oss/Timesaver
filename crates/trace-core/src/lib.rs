//! Data model, statistics and demo data for traces, without any user interface.
//!
//! [`load`] turns bytes into a [`Trace`]; the functions in [`stats`] answer questions about it;
//! [`timeline`] prepares it for drawing; [`demo`] makes a trace to try things with.

mod builder;
pub mod demo;
mod load;
mod model;
pub mod stats;
pub mod timeline;

pub use builder::{TooLarge, TraceBuilder};
pub use load::{LoadError, load, load_file};
pub use model::{Counter, Frame, FrameSeries, Name, Sample, Thread, TimeRange, Trace, Zone};
