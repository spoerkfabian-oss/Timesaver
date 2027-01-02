//! Data model, statistics and demo data for traces, without any user interface.
//!
//! [`load`] turns bytes into a [`Trace`]; the functions in [`stats`] answer questions about it;
//! [`timeline`] and [`frames`] prepare it for drawing; [`live`] sums up a trace while it arrives;
//! [`measure`] sums up a whole run without keeping it;
//! [`changes`] compares two recordings; [`explain`] tells why a frame took long;
//! [`read_parts`] joins the files of the crash memory; [`search`] finds zones by name; [`demo`] makes a trace to try things with.

mod builder;
pub mod changes;
pub mod demo;
pub mod explain;
pub mod flame;
pub mod frames;
pub mod live;
mod load;
pub mod measure;
mod model;
mod parts;
pub mod search;
pub mod stats;
pub mod timeline;

pub use builder::{TooLarge, TraceBuilder, size_of_names};
pub use load::{LoadError, load, load_file};
pub use model::{Counter, Frame, FrameSeries, Name, Sample, Thread, TimeRange, Trace, Zone};
pub use parts::read_parts;
