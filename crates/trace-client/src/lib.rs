//! Records zones, frame marks and counters from real-time programs into a `.trace` file.
//!
//! ```
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! # let path = std::env::temp_dir().join(format!("trace-client-doc-{}.trace", std::process::id()));
//! use trace_client::{Session, counter, frame_mark, zone};
//!
//! let session = Session::start(&path)?;
//! session.handle().register_thread("Main");
//!
//! for _ in 0..3 {
//!     zone!("Frame work");
//!     {
//!         zone!("Physics", color: (80, 160, 255));
//!     }
//!     counter!("Draw calls", 1250.0);
//!     frame_mark!();
//! }
//!
//! session.finish()?;
//! # std::fs::remove_file(&path)?;
//! # Ok(())
//! # }
//! ```
//!
//! # Real-time threads
//! `zone!`, `frame_mark!` and `counter!` never allocate, lock, wait, do I/O or panic.
//! On a thread that is not registered they do nothing.
//! [`Handle::register_thread`] and [`Name::intern`] are for setup: they allocate, so call them
//! before the real-time loop starts.
//!
//! # Threads the program does not start
//! Audio callbacks run on a thread of the audio driver, which may even change. Prepare a
//! [`ThreadToken`] during setup and enter it at the start of every callback. Entering and
//! leaving follow the real-time rules above, also the first time on a new thread.
//!
//! ```
//! # fn main() -> Result<(), Box<dyn std::error::Error>> {
//! use trace_client::{Config, Session, zone};
//!
//! let session = Session::start_with(std::io::sink(), Config::default())?;
//! let mut token = session.handle().prepare_thread("Audio");
//! let mut audio_callback = move || {
//!     let _scope = token.enter();
//!     zone!("Audio block");
//! };
//! # std::thread::spawn(move || audio_callback()).join().unwrap();
//! # session.finish()?;
//! # Ok(())
//! # }
//! ```
//!
//! - End a zone at the level where it began: neither after its scope nor inside another scope.
//!   Ordinary blocks do this by themselves. Zones still open when a scope ends, end with it.
//!   A zone of the thread's own registration that ends inside a scope is never closed. It also blocks
//!   one place in the buffer until the next connection, so doing that again and again stops the thread
//!   from recording.
//! - Do not drop the token on the audio thread: that can free the buffer.
//! - A token belongs to one session. A new session needs a new token.
//!
//! # Name and build
//! The viewer can watch several programs at once. [`set_program`] tells it which one this is.
//!
//! # Crash memory
//! [`enable_crash_memory`] keeps the last 30 to 60 seconds on disk, also without a viewer. They stay if
//! the program crashes, and the viewer lists them. [`save_recent`] keeps them after an error that is
//! no crash. [`disable_crash_memory`] is for a switch in the settings of a program.
//!
//! # Lost events
//! When a thread records faster than the background thread can write, events are dropped and
//! counted. Zones always stay balanced.

mod adopted;
mod drain;
mod measuring;
mod memory;
mod name;
mod program;
mod recorder;
mod ring;
mod session;

pub use adopted::{ThreadScope, ThreadToken};
pub use memory::{disable_crash_memory, enable_crash_memory, enable_crash_memory_in, save_recent};
pub use name::Name;
pub use program::set_program;
pub use recorder::{ZoneGuard, begin_zone, mark_frame, record_counter};
pub use session::{Config, DEFAULT_PORT, Handle, Session};
pub use trace_format::{Color, WriteError};

/// Measures from here to the end of the surrounding block.
///
/// `zone!("Physics")`, or with a colour `zone!("Physics", color: (80, 160, 255))`.
/// The name must be a constant; use [`begin_zone`] with [`Name::intern`] for other names.
#[macro_export]
macro_rules! zone {
    ($text:expr $(,)?) => {
        let _guard = {
            static __TRACE_CLIENT_NAME: $crate::Name = $crate::Name::new($text);
            $crate::begin_zone(&__TRACE_CLIENT_NAME)
        };
    };
    ($text:expr, color: ($r:expr, $g:expr, $b:expr) $(,)?) => {
        let _guard = {
            static __TRACE_CLIENT_NAME: $crate::Name =
                $crate::Name::new($text).with_color($r, $g, $b);
            $crate::begin_zone(&__TRACE_CLIENT_NAME)
        };
    };
}

/// Marks the end of a frame. Call it once per frame, always on the same thread.
///
/// `frame_mark!()` uses the series "Frame"; `frame_mark!("Audio block")` starts another one.
#[macro_export]
macro_rules! frame_mark {
    () => {
        $crate::frame_mark!("Frame")
    };
    ($text:expr $(,)?) => {{
        static __TRACE_CLIENT_NAME: $crate::Name = $crate::Name::new($text);
        $crate::mark_frame(&__TRACE_CLIENT_NAME)
    }};
}

/// Records a value (`f64`), for example `counter!("Audio load %", load)`.
#[macro_export]
macro_rules! counter {
    ($text:expr, $value:expr $(,)?) => {
        $crate::record_counter(
            {
                static __TRACE_CLIENT_NAME: $crate::Name = $crate::Name::new($text);
                &__TRACE_CLIENT_NAME
            },
            $value,
        )
    };
}
