//! What the measured program calls itself.

use std::env::{self, consts::EXE_SUFFIX};
use std::sync::{Mutex, PoisonError};

use trace_format::Program;

static CHOSEN: Mutex<Option<Program>> = Mutex::new(None);

/// Tells the viewer which program this is and which build, such as `"1.4.2"` or `"build-87"`.
///
/// **Setup only**: call it once, before the [`Session`](crate::Session) starts. Later calls count
/// for later sessions. Without it the viewer shows the name of the executable file.
pub fn set_program(name: &str, build: &str) {
    let program = Program {
        name: name.to_owned(),
        build: build.to_owned(),
    };
    *CHOSEN.lock().unwrap_or_else(PoisonError::into_inner) = Some(program);
}

/// What to write into the trace.
pub(crate) fn current() -> Program {
    let chosen = CHOSEN.lock().unwrap_or_else(PoisonError::into_inner);
    chosen.clone().unwrap_or_else(|| Program {
        name: executable(),
        build: String::new(),
    })
}

/// The name of the executable file, or nothing if the system does not tell.
fn executable() -> String {
    let path = env::current_exe().unwrap_or_default();
    let name = path.file_name().unwrap_or_default().to_string_lossy();
    name.strip_suffix(EXE_SUFFIX).unwrap_or(&name).to_owned()
}
