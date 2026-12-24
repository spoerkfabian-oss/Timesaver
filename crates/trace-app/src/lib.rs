//! The profiler program: the window, the command line and the remote control.
//!
//! The program is a library with two small executables, because Windows decides per executable
//! whether it opens a console: `trace-app` is for the command line, `trace-viewer` for
//! double-clicking.

mod analysis;
mod app;
mod args;
pub mod cli;
mod color;
mod document;
mod format;
mod headless;
mod live;
mod loading;
mod output;
mod raster;
mod recording;
mod remote;
mod report;
mod state;
mod stream;
mod ui;
mod view;
pub mod window;
