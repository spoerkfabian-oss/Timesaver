//! What the user sees of an update, step by step.

use std::sync::Arc;

use super::{Offer, Package, Progress};
use crate::language::{tr, trf};

/// Something the user or the background work wants.
#[derive(Debug)]
pub(crate) enum UpdateAction {
    /// The window has just opened.
    Start,
    /// The same, if the user does not want to look for a newer version.
    TidyUp,
    /// The user wants to know whether there is an update.
    Check,
    Checked(Result<Option<Offer>, String>),
    /// The update before this start could not be installed, maybe with a reason.
    FailedBefore(String),
    Download,
    Downloaded(Arc<Progress>, Result<Package, String>),
    /// Close the program and install.
    Install,
    /// The script that installs is waiting for the program to end.
    Started(Result<(), String>),
    /// Cancel, or not now.
    Later,
    CloseNotice,
}

/// Work for another thread.
#[derive(Debug)]
pub(crate) enum UpdateEffect {
    /// Tidy up, and report whether the last update failed.
    TidyUp,
    /// The same, and then look for a newer version.
    TidyUpAndCheck,
    Check,
    Download(Offer, Arc<Progress>),
    Install(Package),
}

#[derive(Debug, Default)]
pub(crate) enum Step {
    #[default]
    Idle,
    /// Only a check that the user wanted reports that there is nothing new.
    Checking {
        wanted: bool,
    },
    Offered(Offer),
    Downloading(Offer, Arc<Progress>),
    Ready(Package),
    Installing,
}

#[derive(Debug, Default)]
pub(crate) struct Updates {
    pub(crate) step: Step,
    /// A message for the user.
    pub(crate) notice: Option<String>,
    /// The program has to end now.
    pub(crate) quit: bool,
}

fn try_again() -> &'static str {
    tr!(
        "Try again with \"Help\", \"Check for updates\", or get the newest version from \
         https://github.com/spoerkfabian-oss/Timesaver/releases",
        "Versuche es noch einmal mit \"Hilfe\", \"Nach Updates suchen\", oder hole die neueste \
         Version von https://github.com/spoerkfabian-oss/Timesaver/releases",
    )
}

impl Updates {
    pub(crate) fn apply(&mut self, action: UpdateAction) -> Option<UpdateEffect> {
        match action {
            UpdateAction::TidyUp => return Some(UpdateEffect::TidyUp),
            UpdateAction::Start => {
                self.step = Step::Checking { wanted: false };
                return Some(UpdateEffect::TidyUpAndCheck);
            }
            UpdateAction::Check => match &mut self.step {
                Step::Idle => {
                    self.notice = None;
                    self.step = Step::Checking { wanted: true };
                    return Some(UpdateEffect::Check);
                }
                Step::Checking { wanted } => *wanted = true,
                // The answer is on the screen already.
                _ => {}
            },
            UpdateAction::Checked(result) => {
                let wanted = matches!(self.step, Step::Checking { wanted: true });
                self.step = Step::Idle;
                match result {
                    Ok(Some(offer)) => self.step = Step::Offered(offer),
                    Ok(None) if wanted => {
                        self.notice = Some(
                            tr!(
                                "Timesaver is up to date.",
                                "Timesaver ist auf dem neuesten Stand."
                            )
                            .to_owned(),
                        );
                    }
                    Err(error) if wanted => {
                        self.notice = Some(trf!("No update: {error}.", "Kein Update: {error}."));
                    }
                    // Nobody asked, for example without a network.
                    Ok(None) | Err(_) => {}
                }
            }
            UpdateAction::FailedBefore(reason) => {
                let hint = if cfg!(windows) {
                    tr!(
                        "Close all other Timesaver windows first",
                        "Schließe zuerst alle anderen Timesaver-Fenster"
                    )
                } else {
                    tr!(
                        "The password window was closed, or the system reported an error",
                        "Das Passwort-Fenster wurde geschlossen, oder das System meldete einen Fehler"
                    )
                };
                let reason = match &*reason {
                    "" => String::new(),
                    reason => format!(" ({reason})"),
                };
                self.notice = Some(trf!(
                    "The last update was not installed{reason}. {hint}. {}",
                    "Das letzte Update wurde nicht installiert{reason}. {hint}. {}",
                    try_again()
                ));
            }
            UpdateAction::Download => {
                if let Step::Offered(offer) = &self.step {
                    let offer = offer.clone();
                    let progress = Arc::new(Progress::default());
                    self.step = Step::Downloading(offer.clone(), Arc::clone(&progress));
                    return Some(UpdateEffect::Download(offer, progress));
                }
            }
            UpdateAction::Downloaded(download, result) => {
                // Otherwise it was cancelled.
                if let Step::Downloading(_, current) = &self.step
                    && Arc::ptr_eq(current, &download)
                {
                    match result {
                        Ok(package) => self.step = Step::Ready(package),
                        Err(error) => self.fail(&error),
                    }
                }
            }
            UpdateAction::Install => {
                if let Step::Ready(package) = &self.step {
                    let package = package.clone();
                    self.step = Step::Installing;
                    return Some(UpdateEffect::Install(package));
                }
            }
            UpdateAction::Started(Ok(())) => self.quit = true,
            UpdateAction::Started(Err(error)) => self.fail(&error),
            UpdateAction::Later => {
                if let Step::Downloading(_, progress) = &self.step {
                    progress.cancel();
                }
                self.step = Step::Idle;
            }
            UpdateAction::CloseNotice => self.notice = None,
        }
        None
    }

    fn fail(&mut self, error: &str) {
        self.step = Step::Idle;
        self.notice = Some(trf!(
            "The update failed: {error}. {}",
            "Das Update ist misslungen: {error}. {}",
            try_again()
        ));
    }

    /// Whether a thread is at work.
    pub(crate) fn busy(&self) -> bool {
        matches!(
            self.step,
            Step::Checking { .. } | Step::Downloading(..) | Step::Installing
        ) && !self.quit
    }
}

#[cfg(test)]
mod tests {
    use super::super::Kind;
    use super::*;

    fn offer() -> Offer {
        Offer {
            build: 12,
            current: 11,
            notes: String::new(),
            kind: Kind::Deb,
            url: String::new(),
            size: 1,
            sha256: String::new(),
        }
    }

    fn package() -> Package {
        Package {
            kind: Kind::Deb,
            file: "file".into(),
        }
    }

    #[test]
    fn only_a_wanted_check_reports_that_there_is_nothing_new() {
        for result in [Ok(None), Err("no network".to_owned())] {
            let mut updates = Updates::default();
            updates.apply(UpdateAction::Start);
            updates.apply(UpdateAction::Checked(result.clone()));
            assert_eq!(updates.notice, None);

            assert!(updates.apply(UpdateAction::Check).is_some());
            // One question at a time.
            assert!(updates.apply(UpdateAction::Check).is_none());
            updates.apply(UpdateAction::Checked(result));
            assert!(updates.notice.is_some() && !updates.busy());
        }
        // The user asks while the program is asking already.
        let mut updates = Updates::default();
        updates.apply(UpdateAction::Start);
        assert!(updates.apply(UpdateAction::Check).is_none());
        updates.apply(UpdateAction::Checked(Ok(None)));
        assert!(updates.notice.is_some());
    }

    #[test]
    fn a_cancelled_download_changes_nothing_later() {
        let mut updates = Updates::default();
        updates.apply(UpdateAction::Checked(Ok(Some(offer()))));
        let mut start = || {
            updates.step = Step::Offered(offer());
            match updates.apply(UpdateAction::Download) {
                Some(UpdateEffect::Download(_, progress)) => progress,
                other => panic!("{other:?}"),
            }
        };
        let first = start();
        let second = start();
        updates.apply(UpdateAction::Downloaded(first, Ok(package())));
        assert!(matches!(updates.step, Step::Downloading(..)));
        updates.apply(UpdateAction::Later);
        assert!(second.cancelled());
        updates.apply(UpdateAction::Downloaded(second, Err("cancelled".into())));
        assert!(matches!(updates.step, Step::Idle));
        assert_eq!(updates.notice, None);
    }

    #[test]
    fn the_program_ends_only_when_the_script_is_waiting() {
        let mut updates = Updates {
            step: Step::Ready(package()),
            ..Default::default()
        };
        assert!(matches!(
            updates.apply(UpdateAction::Install),
            Some(UpdateEffect::Install(_))
        ));
        assert!(!updates.quit);
        updates.apply(UpdateAction::Started(Err("no shell".into())));
        assert!(!updates.quit);
        assert!(updates.notice.as_ref().unwrap().contains("no shell"));
        updates.apply(UpdateAction::Started(Ok(())));
        assert!(updates.quit);
    }
}
