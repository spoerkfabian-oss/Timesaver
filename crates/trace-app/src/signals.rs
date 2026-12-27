//! How the windows and the collector in the background share the port that programs connect to.
//!
//! They meet in the folder of the recordings. Locks say who is there, because the system gives
//! them back when a program ends, however that happens.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

/// How long the collector may take to let go of the port or to end.
const PATIENCE: Duration = Duration::from_secs(5);
/// Time between two looks.
const PAUSE: Duration = Duration::from_millis(50);
/// Someone who only looks may have the lock of the collector for a moment.
const ATTEMPTS: u32 = 5;

/// The files that windows and the collector use to find each other.
#[derive(Clone, Debug)]
pub(crate) struct Signals {
    folder: PathBuf,
}

impl Signals {
    pub(crate) fn new(folder: PathBuf) -> Self {
        Self { folder }
    }

    /// Those of the current user, unless the system does not name a folder.
    pub(crate) fn of_user() -> Option<Self> {
        trace_format::recordings_folder().map(Self::new)
    }

    pub(crate) fn folder(&self) -> &Path {
        &self.folder
    }

    fn open(&self, name: &str) -> io::Result<File> {
        fs::create_dir_all(&self.folder)?;
        let mut options = OpenOptions::new();
        let options = options.write(true).create(true).truncate(false);
        options.open(self.folder.join(name))
    }

    /// Makes this process the collector while the file is open. `None` if there is one already.
    pub(crate) fn become_collector(&self) -> io::Result<Option<File>> {
        let file = self.open("collect.lock")?;
        for _ in 0..ATTEMPTS {
            match file.try_lock() {
                Ok(()) => return Ok(Some(file)),
                Err(TryLockError::WouldBlock) => thread::sleep(PAUSE),
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
        Ok(None)
    }

    pub(crate) fn has_collector(&self) -> bool {
        // Without the file there never was one.
        let file = OpenOptions::new()
            .write(true)
            .open(self.folder.join("collect.lock"));
        file.is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
    }

    /// Says that a live view wants the port while the file is open. Several may.
    fn want_live(&self) -> io::Result<File> {
        let file = self.open("live.lock")?;
        // Waits at most for the short look of the collector.
        file.lock_shared()?;
        Ok(file)
    }

    pub(crate) fn live_is_wanted(&self) -> bool {
        let file = self.open("live.lock");
        file.is_ok_and(|file| matches!(file.try_lock(), Err(TryLockError::WouldBlock)))
    }

    fn stop_file(&self) -> PathBuf {
        self.folder.join("collect.stop")
    }

    pub(crate) fn stop_is_wanted(&self) -> bool {
        self.stop_file().exists()
    }

    /// The wish to stop is fulfilled, or was meant for an earlier collector.
    pub(crate) fn forget_stop(&self) {
        // Fails only if there is none.
        let _ = fs::remove_file(self.stop_file());
    }

    /// Ends the collector and waits for that. Returns whether there was one.
    pub(crate) fn stop_collector(&self) -> io::Result<bool> {
        if !self.has_collector() {
            return Ok(false);
        }
        fs::write(self.stop_file(), "")?;
        let start = Instant::now();
        while self.has_collector() {
            if start.elapsed() > PATIENCE {
                self.forget_stop();
                let text = "the measuring in the background does not end";
                return Err(io::Error::new(ErrorKind::TimedOut, text));
            }
            thread::sleep(PAUSE);
        }
        Ok(true)
    }
}

/// Waits for programs on this computer. If the collector has the port, it is asked to let go of
/// it as long as the returned file is open. Port 0 lets the system choose one.
pub(crate) fn listen(
    port: u16,
    signals: Option<&Signals>,
) -> io::Result<(TcpListener, Option<File>)> {
    // Without the lock, it still works while there is no collector.
    let wish = signals.and_then(|signals| signals.want_live().ok());
    let start = Instant::now();
    loop {
        // Only this computer may connect: traces show what a program does.
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
            Ok(listener) => return Ok((listener, wish)),
            Err(error) => {
                let collector = wish.is_some() && signals.is_some_and(Signals::has_collector);
                if !collector || start.elapsed() > PATIENCE {
                    return Err(error);
                }
                thread::sleep(PAUSE);
            }
        }
    }
}
