//! Timesaver measures itself, with the same library as every other program. Only if the user has
//! switched it on.

use std::net::SocketAddr;
use std::sync::{Arc, Mutex, PoisonError};

use trace_client::{Config, Handle, Session, ThreadToken, set_program};

use crate::update::BUILD;

/// What the name of this program is in recordings.
const NAME: &str = "Timesaver";

/// The recording of this window.
#[derive(Debug, Default)]
pub(crate) struct Own {
    /// Where the measuring in the background listens. `None` if this window must not be measured.
    pub(crate) address: Option<SocketAddr>,
    session: Option<Session>,
    workers: Option<Workers>,
}

/// Records what the threads for slow work do. They come and go, so they take turns with a few
/// buffers; otherwise every piece of work would be a new thread in the recording.
#[derive(Clone, Debug)]
pub(crate) struct Workers {
    handle: Handle,
    free: Arc<Mutex<Vec<ThreadToken>>>,
}

impl Workers {
    /// Does the work on the current thread and records its zones.
    pub(crate) fn record<T>(&self, work: impl FnOnce() -> T) -> T {
        let free = || self.free.lock().unwrap_or_else(PoisonError::into_inner);
        let token = free().pop();
        let mut token = token.unwrap_or_else(|| self.handle.prepare_thread("Slow work"));
        let scope = token.enter();
        let result = work();
        drop(scope);
        free().push(token);
        result
    }
}

impl Own {
    /// Begins or ends the recording of the current thread. Call it before every picture.
    pub(crate) fn agree(&mut self, wanted: bool) {
        let address = self.address.filter(|_| wanted);
        if address.is_some() == self.session.is_some() {
            return;
        }
        let Some(address) = address else {
            // An error only means that the last moments are missing.
            self.workers = None;
            let _ = self.session.take().map(Session::finish);
            return;
        };
        let build = BUILD.map_or_else(String::new, |build| format!("build-{build}"));
        set_program(NAME, &build);
        match Session::connect(address, Config::default()) {
            Ok(session) => {
                session.handle().register_thread("Window");
                self.workers = Some(Workers {
                    handle: session.handle().clone(),
                    free: Arc::default(),
                });
                self.session = Some(session);
            }
            // The system has no threads left. Trying again for every picture would not help.
            Err(_) => self.address = None,
        }
    }

    /// For the threads that work for the window, while it is recorded.
    pub(crate) fn workers(&self) -> Option<Workers> {
        self.workers.clone()
    }

    #[cfg(test)]
    pub(crate) fn is_on(&self) -> bool {
        self.session.is_some()
    }

    /// Whether somebody takes in the recording.
    #[cfg(test)]
    pub(crate) fn is_received(&self) -> bool {
        let session = self.session.as_ref();
        session.is_some_and(|session| session.handle().is_connected())
    }
}
