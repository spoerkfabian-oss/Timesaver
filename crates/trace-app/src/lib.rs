//! The profiler program: the window, the command line and the remote control.
//!
//! The program is a library with two small executables, because Windows decides per executable
//! whether it opens a console: `trace-app` is for the command line, `timesaver` for
//! double-clicking.

mod analysis;
mod app;
mod args;
pub mod cli;
pub mod collect;
mod color;
mod document;
mod format;
mod headless;
mod input;
mod language;
mod limits;
mod live;
mod loading;
mod markers;
mod measurements;
mod output;
mod own;
mod queue;
mod raster;
mod recording;
mod recordings;
mod relay;
mod remote;
mod report;
mod reports;
mod settings;
mod signals;
mod state;
mod stream;
mod stutters;
mod ui;
mod update;
mod view;
pub mod window;
