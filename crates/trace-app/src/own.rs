//! Timesaver measures itself, with the same library as every other program. Only if the user has
//! switched it on.

use std::net::SocketAddr;

use trace_client::{Config, Session, set_program};

use crate::update::BUILD;

/// What the name of this program is in recordings.
const NAME: &str = "Timesaver";

/// The recording of this window.
#[derive(Debug, Default)]
pub(crate) struct Own {
    /// Where the measuring in the background listens. `None` if this window must not be measured.
    pub(crate) address: Option<SocketAddr>,
    session: Option<Session>,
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
            let _ = self.session.take().map(Session::finish);
            return;
        };
        let build = BUILD.map_or_else(String::new, |build| format!("build-{build}"));
        set_program(NAME, &build);
        match Session::connect(address, Config::default()) {
            Ok(session) => {
                session.handle().register_thread("Window");
                self.session = Some(session);
            }
            // The system has no threads left. Trying again for every picture would not help.
            Err(_) => self.address = None,
        }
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
