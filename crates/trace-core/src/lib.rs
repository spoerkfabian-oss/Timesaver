//! Data model, statistics and demo data for traces, without any user interface.
//!
//! [`load`] turns bytes into a [`Trace`]; the functions in [`stats`] answer questions about it;
//! [`demo`] makes a trace to try things with; [`live`] sums up a trace while it arrives.

mod builder;
pub mod demo;
pub mod live;
mod load;
mod model;
pub mod stats;

pub use builder::{TooLarge, TraceBuilder};
pub use load::{LoadError, load, load_file};
pub use model::{Counter, Frame, FrameSeries, Name, Sample, Thread, TimeRange, Trace, Zone};
