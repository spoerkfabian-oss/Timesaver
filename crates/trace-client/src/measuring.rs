//! Starts the measuring in the background of an installed Timesaver, so that programs that are
//! opened directly are measured too.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Where the installers put the program. Copies in other folders are not found.
fn installed() -> Option<PathBuf> {
    if cfg!(windows) {
        let folder = PathBuf::from(std::env::var_os("LOCALAPPDATA")?);
        let program = folder.join("Timesaver").join("timesaver.exe");
        return folder.is_absolute().then_some(program);
    }
    Some(PathBuf::from("/opt/timesaver/timesaver"))
}

/// Starts it if it is installed and the user has not switched it off. If it runs already, the
/// second one ends at once. May take some milliseconds.
pub(crate) fn start() {
    if let (Some(program), Some(folder)) = (installed(), trace_format::recordings_folder()) {
        // Without it, the program is just not measured.
        let _ = start_unless_off(&program, &folder);
    }
}

/// Returns whether it was started.
fn start_unless_off(program: &Path, recordings: &Path) -> io::Result<bool> {
    if !program.is_file() || recordings.join("collect.off").exists() {
        return Ok(false);
    }
    run(program).map(|()| true)
}

/// Whether the program was started with an output for somebody else, such as an editor or a console.
/// The measuring would inherit it and keep it open, so that the other side would wait for its end.
/// A program that is opened with a double click has none.
#[cfg(windows)]
fn is_read_by_others() -> bool {
    use std::os::windows::io::AsRawHandle;
    let handles = [
        io::stdin().as_raw_handle(),
        io::stdout().as_raw_handle(),
        io::stderr().as_raw_handle(),
    ];
    // Some programs have -1 instead of nothing.
    let is_there =
        |handle: &std::os::windows::io::RawHandle| !matches!(handle.addr(), 0 | usize::MAX);
    handles.iter().any(is_there)
}

#[cfg(windows)]
fn run(program: &Path) -> io::Result<()> {
    use std::os::windows::process::CommandExt;
    /// It does not belong to the console of the measured program, if there is one.
    const DETACHED_PROCESS: u32 = 8;
    if is_read_by_others() {
        return Ok(());
    }
    let mut command = Command::new(program);
    command.arg("--collect").creation_flags(DETACHED_PROCESS);
    if let Some(folder) = program.parent() {
        command.current_dir(folder);
    }
    command.spawn().map(drop)
}

#[cfg(not(windows))]
fn run(program: &Path) -> io::Result<()> {
    use std::os::unix::process::CommandExt;
    // The shell ends at once, so the measured program does not have to look after a child.
    let script = "cd / && \"$0\" --collect </dev/null >/dev/null 2>&1 &";
    let mut shell = Command::new("/bin/sh");
    shell.args(["-c", script]).arg(program);
    // Ctrl+C in the terminal of the measured program does not end it.
    shell.process_group(0).status().map(drop)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn it_starts_only_if_it_is_installed_and_not_switched_off() {
        let name = format!("trace-client-measuring-{}", std::process::id());
        let folder = std::env::temp_dir().join(name);
        fs::create_dir(&folder).unwrap();
        let program = folder.join("a program");
        assert!(!start_unless_off(&program, &folder).unwrap());
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            // Renamed when it is complete, so that it is never seen half written.
            let script = "#!/bin/sh\necho \"$1\" > \"$0.new\" && mv \"$0.new\" \"$0.started\"\n";
            fs::write(&program, script).unwrap();
            fs::set_permissions(&program, fs::Permissions::from_mode(0o755)).unwrap();
            assert!(start_unless_off(&program, &folder).unwrap());
            let started = folder.join("a program.started");
            while !started.exists() {
                std::thread::yield_now();
            }
            assert_eq!(fs::read_to_string(started).unwrap(), "--collect\n");
        }
        #[cfg(windows)]
        fs::write(&program, "").unwrap();
        fs::write(folder.join("collect.off"), "").unwrap();
        assert!(!start_unless_off(&program, &folder).unwrap());
        fs::remove_dir_all(&folder).unwrap();
    }
}
