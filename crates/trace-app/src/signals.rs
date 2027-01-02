//! How the windows and the collector in the background share the port that programs connect to.
//!
//! They meet in the folder of the recordings. Locks say who is there, because the system gives
//! them back when a program ends, however that happens.

use std::fs::{self, File, OpenOptions, TryLockError};
use std::io::{self, ErrorKind, Write as _};
use std::net::{Ipv4Addr, TcpListener};
use std::path::{Path, PathBuf};
use std::thread;
use std::time::{Duration, Instant};

use crate::language::tr;
use crate::output;
use crate::relay::Relay;

/// How long the collector may take to let go of the port or to end.
const PATIENCE: Duration = Duration::from_secs(5);
/// Time between two looks.
const PAUSE: Duration = Duration::from_millis(50);
/// Another collector may be about to end, and someone who only looks may have its lock.
const ATTEMPTS: u32 = 20;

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
        trace_format::create_private_folder(&self.folder)?;
        let mut options = OpenOptions::new();
        let options = options.write(true).create(true).truncate(false);
        options.open(self.folder.join(name))
    }

    /// Makes this process the collector while the file is open. `None` if there is one already.
    pub(crate) fn become_collector(&self) -> io::Result<Option<File>> {
        self.become_collector_after(|| thread::sleep(PAUSE))
    }

    /// Calls `pause` after each attempt that failed because of another collector.
    fn become_collector_after(&self, mut pause: impl FnMut()) -> io::Result<Option<File>> {
        let file = self.open("collect.lock")?;
        // An earlier wish to end is for the one that has the lock now.
        let was_wanted = self.stop_is_wanted();
        for _ in 0..ATTEMPTS {
            match file.try_lock() {
                Ok(()) => return Ok(Some(file)),
                // A new one is for this one too.
                Err(TryLockError::WouldBlock) if !was_wanted && self.stop_is_wanted() => {
                    return Ok(None);
                }
                Err(TryLockError::WouldBlock) => pause(),
                Err(TryLockError::Error(error)) => return Err(error),
            }
        }
        Ok(None)
    }

    pub(crate) fn has_collector(&self) -> bool {
        self.is_held("collect.lock")
    }

    fn is_held(&self, name: &str) -> bool {
        // Without the file nobody ever had it.
        let file = OpenOptions::new().write(true).open(self.folder.join(name));
        file.is_ok_and(|file| matches!(file.try_lock_shared(), Err(TryLockError::WouldBlock)))
    }

    /// Says that the collector has the port while the file is open. Taken before the port and
    /// given back after it. `None` if someone looks at this moment.
    pub(crate) fn claim_port(&self) -> Option<File> {
        let file = self.open("port.lock").ok()?;
        file.try_lock().ok()?;
        Some(file)
    }

    /// Whether the port is taken by the collector, and not by something else.
    fn collector_has_port(&self) -> bool {
        self.is_held("port.lock")
    }

    fn relay_file(&self) -> PathBuf {
        self.folder.join("collect.port")
    }

    /// Says where a live view can pass on what it receives, or that it cannot.
    pub(crate) fn set_relay(&self, port: Option<u16>) -> io::Result<()> {
        match port {
            Some(port) => write(&self.relay_file(), &port.to_string()),
            None => match fs::remove_file(self.relay_file()) {
                Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
                _ => Ok(()),
            },
        }
    }

    /// The connection for what a live view passes on, if there is a collector that wants it.
    pub(crate) fn relay(&self) -> Option<Relay> {
        let port = fs::read_to_string(self.relay_file()).ok()?.parse().ok()?;
        // A collector that was killed has left its number behind.
        if !self.has_collector() {
            return None;
        }
        Relay::connect(port)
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

    fn off_file(&self) -> PathBuf {
        self.folder.join("collect.off")
    }

    /// Whether the user does not want anything to be measured in the background.
    pub(crate) fn is_off(&self) -> bool {
        self.off_file().exists()
    }

    /// Switches the measuring in the background on or off for good, and starts or ends it.
    pub(crate) fn switch(
        &self,
        on: bool,
        start: impl FnOnce() -> io::Result<()>,
    ) -> io::Result<()> {
        if on {
            match fs::remove_file(self.off_file()) {
                Err(error) if error.kind() != ErrorKind::NotFound => Err(error),
                // Also if there is one, because it may be about to end.
                _ => start(),
            }
        } else {
            trace_format::create_private_folder(&self.folder)?;
            write(&self.off_file(), "")?;
            self.stop_collector().map(drop)
        }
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
        write(&self.stop_file(), "")?;
        let start = Instant::now();
        while self.has_collector() {
            if start.elapsed() > PATIENCE {
                self.forget_stop();
                let text = tr!(
                    "the measuring in the background does not end",
                    "das Messen im Hintergrund hört nicht auf"
                );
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
    // It lets go soon. Waiting for anything else would only hold up the window.
    let collector_has_port = || wish.is_some() && signals.is_some_and(Signals::collector_has_port);
    loop {
        // Before and after, because it may let go in between.
        let before = collector_has_port();
        // Only this computer may connect: traces show what a program does.
        match TcpListener::bind((Ipv4Addr::LOCALHOST, port)) {
            Ok(listener) => return Ok((listener, wish)),
            Err(error) => {
                let collector = before || collector_has_port();
                if !collector || start.elapsed() > PATIENCE {
                    return Err(error);
                }
                thread::sleep(PAUSE);
            }
        }
    }
}

/// Never through a link into another file.
fn write(path: &Path, text: &str) -> io::Result<()> {
    let written = output::create_own_file(path, |mut file| Ok(file.write_all(text.as_bytes())?));
    written.map_err(|error| io::Error::other(format!("{error:#}")))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::tests::Folder;

    #[test]
    fn a_new_collector_waits_for_one_that_ends() {
        let folder = Folder::new("ending");
        let signals = Signals::new(folder.0.clone());
        let mut old = signals.become_collector().unwrap();
        fs::write(signals.stop_file(), "").unwrap();
        // The old one ends after the first attempt of the new one.
        let new = signals.become_collector_after(|| drop(old.take()));
        assert!(new.unwrap().is_some());
        assert!(old.is_none());
    }

    #[test]
    fn a_collector_that_waits_ends_if_that_is_wanted() {
        let folder = Folder::new("unwanted");
        let signals = Signals::new(folder.0.clone());
        let _old = signals.become_collector().unwrap().unwrap();
        let mut pauses = 0;
        let new = signals.become_collector_after(|| {
            pauses += 1;
            fs::write(signals.stop_file(), "").unwrap();
        });
        assert!(new.unwrap().is_none());
        assert_eq!(pauses, 1);
    }

    #[cfg(unix)]
    #[test]
    fn a_link_in_the_folder_does_not_lead_to_other_files() {
        let folder = Folder::new("signal-link");
        let signals = Signals::new(folder.0.clone());
        let other = folder.0.join("other.txt");
        fs::write(&other, "precious").unwrap();
        for file in [signals.relay_file(), signals.off_file()] {
            std::os::unix::fs::symlink(&other, file).unwrap();
        }
        signals.set_relay(Some(1)).unwrap();
        signals.switch(false, || Ok(())).unwrap();
        assert_eq!(fs::read(&other).unwrap(), b"precious");
        assert_eq!(fs::read(signals.relay_file()).unwrap(), b"1");
    }

    #[test]
    fn the_switch_is_remembered_and_ends_the_measuring() {
        let folder = Folder::new("switch");
        let signals = Signals::new(folder.0.join("new"));
        assert!(!signals.is_off());
        signals.switch(false, || panic!("started")).unwrap();
        assert!(signals.is_off());
        let mut started = 0;
        let mut on = |signals: &Signals| {
            signals.switch(true, || {
                started += 1;
                Ok(())
            })
        };
        on(&signals).unwrap();
        assert!(!signals.is_off());
        // There may be one that is about to end.
        let _collector = signals.become_collector().unwrap().unwrap();
        on(&signals).unwrap();
        assert_eq!(started, 2);
    }

    #[test]
    fn a_port_that_the_collector_does_not_have_is_not_waited_for() {
        let folder = Folder::new("signals");
        let signals = Signals::new(folder.0.clone());
        // The collector runs, but another live view has the port.
        let _collector = signals.become_collector().unwrap().unwrap();
        let (other, _wish) = listen(0, Some(&signals)).unwrap();
        assert!(signals.has_collector() && signals.live_is_wanted());
        assert!(!signals.collector_has_port());
        let port = other.local_addr().unwrap().port();
        assert!(listen(port, Some(&signals)).is_err());

        let claimed = signals.claim_port().unwrap();
        assert!(signals.collector_has_port());
        drop(claimed);
        assert!(!signals.collector_has_port());
    }
}
