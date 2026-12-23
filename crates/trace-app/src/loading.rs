//! Slow work outside of the window's thread, so that the window never freezes.

use std::fmt;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread;

use trace_core::demo::{DemoConfig, write_demo};
use trace_core::{Trace, load, load_file};

use crate::analysis::Analysis;
use crate::args::DEFAULT_PORT;
use crate::document::Document;
use crate::state::{Action, Effect};
use crate::stream::{Status, Stream, Update};
use crate::update::{Installation, UpdateAction, UpdateEffect};

/// Where a trace comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Demo,
    File(PathBuf),
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Demo => write!(f, "Demo"),
            Self::File(path) => match path.file_name() {
                Some(name) => write!(f, "{}", name.display()),
                None => write!(f, "{}", path.display()),
            },
        }
    }
}

/// Asks the user for a file. Returns `None` if they cancel.
pub(crate) type FileDialog = fn() -> Option<PathBuf>;

/// Carries out effects on threads of their own and delivers the resulting actions.
pub(crate) struct Loader {
    sender: Sender<Action>,
    results: Receiver<Action>,
    /// Called when a result is ready.
    wake: Arc<dyn Fn() + Send + Sync>,
    dialog: Option<FileDialog>,
    /// The running live view and its number.
    live: Option<(u64, Stream)>,
    /// Where the live view waits for programs.
    port: u16,
    /// The running copy of the program, for updates.
    pub(crate) installation: Arc<Installation>,
}

impl Loader {
    pub(crate) fn new(wake: impl Fn() + Send + Sync + 'static, dialog: Option<FileDialog>) -> Self {
        let (sender, results) = channel();
        Self {
            sender,
            results,
            wake: Arc::new(wake),
            dialog,
            live: None,
            port: DEFAULT_PORT,
            installation: Arc::new(Installation::detect()),
        }
    }

    pub(crate) fn run(&mut self, effect: Effect) {
        match effect {
            Effect::Load(request, source) => {
                self.live = None;
                self.start(move || Some(Action::Loaded(request, open(&source))));
            }
            Effect::Analyse(number, document, question) => self.start(move || {
                let analysis = Analysis::new(&document, question);
                Some(Action::Analysed(number, Box::new(analysis)))
            }),
            Effect::PickFile => {
                if let Some(dialog) = self.dialog {
                    self.start(move || dialog().map(Action::Open));
                }
            }
            Effect::StartLive(number) => self.start_live(number),
            Effect::StopLive => {
                if let Some((_, stream)) = &self.live {
                    stream.finish();
                }
            }
            Effect::Discard(document) => self.start(move || {
                drop(document);
                None
            }),
            Effect::Update(effect) => self.update(effect),
        }
    }

    fn update(&self, effect: UpdateEffect) {
        let installation = Arc::clone(&self.installation);
        let wake = Arc::clone(&self.wake);
        let sender = self.sender.clone();
        self.start(move || {
            Some(Action::Update(match effect {
                UpdateEffect::TidyUpAndCheck => {
                    if let Some(reason) = installation.tidy_up() {
                        // Fails only if the window is gone.
                        let _ = sender.send(Action::Update(UpdateAction::FailedBefore(reason)));
                        wake();
                    }
                    UpdateAction::Checked(installation.check())
                }
                UpdateEffect::Check => UpdateAction::Checked(installation.check()),
                UpdateEffect::Download(offer, progress) => {
                    let result = installation.download(&offer, &progress, &*wake);
                    UpdateAction::Downloaded(progress, result.map_err(|error| format!("{error:#}")))
                }
                UpdateEffect::Install(package) => {
                    let result = installation.install(&package);
                    UpdateAction::Started(result.map_err(|error| format!("{error:#}")))
                }
            }))
        });
    }

    /// The next result, if one is ready.
    pub(crate) fn poll(&self) -> Option<Action> {
        self.results.try_recv().ok().or_else(|| {
            let (number, stream) = self.live.as_ref()?;
            Some(Action::LiveUpdate(*number, stream.take_update()?))
        })
    }

    fn start_live(&mut self, number: u64) {
        // Frees the port first.
        self.live = None;
        match Stream::start(self.port, Arc::clone(&self.wake)) {
            Ok(stream) => self.live = Some((number, stream)),
            Err(error) => {
                let text = format!(
                    "Live: port {} cannot be used ({error}). Close other Timesaver windows and \
                     \"trace-app live\", then try again.",
                    self.port
                );
                let update = Update {
                    status: Status::Failed(text),
                    document: None,
                };
                // Cannot fail, because the receiver is part of `self`.
                let _ = self.sender.send(Action::LiveUpdate(number, update));
                (self.wake)();
            }
        }
    }

    /// Uses another port for the next live view. 0 lets the system choose.
    #[cfg(test)]
    pub(crate) fn set_port(&mut self, port: u16) {
        self.port = port;
    }

    /// Where the live view waits for programs.
    #[cfg(test)]
    pub(crate) fn live_address(&self) -> Option<std::net::SocketAddr> {
        Some(self.live.as_ref()?.1.address())
    }

    /// Waits for the next result. The live view is not waited for.
    pub(crate) fn wait(&self) -> Option<Action> {
        self.results.recv().ok()
    }

    fn start(&self, work: impl FnOnce() -> Option<Action> + Send + 'static) {
        let sender = self.sender.clone();
        let wake = Arc::clone(&self.wake);
        thread::spawn(move || {
            if let Some(action) = work() {
                // Fails only if the window is gone.
                let _ = sender.send(action);
                wake();
            }
        });
    }
}

fn open(source: &Source) -> Result<Arc<Document>, String> {
    let trace = read(source).map_err(|error| format!("{source}: {error:#}"))?;
    Ok(Arc::new(Document::new(source.to_string(), trace)))
}

fn read(source: &Source) -> anyhow::Result<Trace> {
    Ok(match source {
        Source::Demo => load(&write_demo(Vec::new(), DemoConfig::default())?[..])?,
        Source::File(path) => load_file(path)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn loader() -> Loader {
        Loader::new(|| {}, Some(|| Some("picked.trace".into())))
    }

    #[test]
    fn the_demo_loads_in_the_background() {
        let mut loader = loader();
        loader.run(Effect::Load(7, Source::Demo));
        let Some(Action::Loaded(7, Ok(document))) = loader.wait() else {
            panic!("the demo did not load")
        };
        assert_eq!(document.title, "Demo");
        assert_eq!(document.trace.threads.len(), 3);
    }

    #[test]
    fn a_bad_file_gives_a_readable_error() {
        let mut loader = loader();
        loader.run(Effect::Load(1, Source::File("no/such.trace".into())));
        let Some(Action::Loaded(1, Err(error))) = loader.wait() else {
            panic!("expected an error")
        };
        assert!(error.starts_with("such.trace: the trace could not be read"));
    }

    #[test]
    fn a_picked_file_is_opened() {
        let mut loader = loader();
        loader.run(Effect::PickFile);
        let Some(Action::Open(path)) = loader.wait() else {
            panic!("expected a file")
        };
        assert_eq!(path, PathBuf::from("picked.trace"));
    }
}
