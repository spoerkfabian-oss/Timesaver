//! Slow work outside of the window's thread, so that the window never freezes.

use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::{self, JoinHandle};
use std::time::SystemTime;

use trace_client::zone;
use trace_core::changes::Changes;
use trace_core::demo::{DemoConfig, write_demo};
use trace_core::search::Hits;
use trace_core::{load, load_file};

use crate::analysis::Analysis;
use crate::args::DEFAULT_PORT;
use crate::document::Document;
use crate::language::{self, Language, problem, trf};
use crate::markers;
use crate::own::Workers;
use crate::recording;
use crate::recordings::{self, Entry};
use crate::reports::{self, Place, Status as Reports, Wish};
use crate::settings;
use crate::signals::Signals;
use crate::state::{Action, Effect, Kept};
use crate::stream::{Status, Stream, Update};
use crate::update::{Installation, UpdateAction, UpdateEffect};

/// Where a trace comes from.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Source {
    Demo,
    File(PathBuf),
    /// What the crash memory of a program has left behind.
    Recording(Box<Entry>),
}

impl fmt::Display for Source {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Demo => write!(f, "Demo"),
            Self::Recording(entry) => write!(f, "{}", entry.program),
            Self::File(path) => match path.file_name() {
                Some(name) => write!(f, "{}", name.display()),
                None => write!(f, "{}", path.display()),
            },
        }
    }
}

/// Asks the user for a file. Returns `None` if they cancel.
pub(crate) type FileDialog = fn() -> Option<PathBuf>;

/// The file dialogs of the system.
#[derive(Clone, Copy)]
pub(crate) struct Dialogs {
    pub(crate) open: FileDialog,
    pub(crate) save: FileDialog,
    /// For a list of markers.
    pub(crate) list: FileDialog,
}

/// Starts the measuring in the background.
pub(crate) type StartCollector = fn() -> std::io::Result<()>;

/// Carries out effects on threads of their own and delivers the resulting actions.
pub(crate) struct Loader {
    sender: Sender<Action>,
    results: Receiver<Action>,
    /// Called when a result is ready.
    wake: Arc<dyn Fn() + Send + Sync>,
    dialogs: Option<Dialogs>,
    /// The latest thread that writes a file.
    saving: Option<JoinHandle<()>>,
    /// The running live view and its number.
    live: Option<(u64, Stream)>,
    /// Where the live view waits for programs.
    port: u16,
    /// Where to ask the collector in the background for that port.
    signals: Option<Signals>,
    /// Where the measuring in the background is switched. `None` if this window leaves it alone.
    pub(crate) background: Option<(Signals, StartCollector)>,
    /// Where reports are sent. Another one only in tests.
    pub(crate) github: String,
    /// The running copy of the program, for updates.
    pub(crate) installation: Arc<Installation>,
    /// The file with the settings, if they are kept.
    pub(crate) settings: Option<PathBuf>,
    /// Where other programs keep their crash memory.
    pub(crate) recordings: Option<PathBuf>,
    /// Records the slow work while the window measures itself.
    pub(crate) workers: Option<Workers>,
}

impl Loader {
    pub(crate) fn new(wake: impl Fn() + Send + Sync + 'static, dialogs: Option<Dialogs>) -> Self {
        let (sender, results) = channel();
        Self {
            sender,
            results,
            wake: Arc::new(wake),
            dialogs,
            saving: None,
            live: None,
            port: DEFAULT_PORT,
            signals: Signals::of_user(),
            background: None,
            github: reports::GITHUB.to_owned(),
            installation: Arc::new(Installation::detect()),
            settings: None,
            recordings: trace_format::recordings_folder(),
            workers: None,
        }
    }

    pub(crate) fn run(&mut self, effect: Effect) {
        match effect {
            Effect::Load(request, source) => {
                self.live = None;
                self.start(move || {
                    zone!("Open a recording");
                    Some(Action::Loaded(request, open(&source)))
                });
            }
            Effect::Explain(number, document, frame) => self.start(move || {
                zone!("Explain a frame");
                Some(Action::Explained(number, document.explain(frame)))
            }),
            Effect::Analyse(number, document, question) => self.start(move || {
                zone!("Analyse");
                let analysis = Analysis::new(&document, question);
                Some(Action::Analysed(number, Box::new(analysis)))
            }),
            Effect::PickBefore => {
                if let Some(Dialogs { open, .. }) = self.dialogs {
                    self.start(move || open().map(Action::OpenBefore));
                }
            }
            Effect::LoadBefore(number, source) => {
                self.start(move || {
                    zone!("Open a recording");
                    Some(Action::BeforeLoaded(number, open(&source)))
                });
            }
            Effect::Compare(number, before, after) => self.start(move || {
                zone!("Compare");
                let changes = Changes::new(&before.trace, &after.trace);
                Some(Action::Compared(number, Box::new(changes)))
            }),
            Effect::Search(number, document, query) => self.start(move || {
                zone!("Search");
                let hits = Hits::new(&document.trace, &query);
                Some(Action::Found(number, Box::new(hits)))
            }),
            Effect::PickFile => {
                if let Some(Dialogs { open, .. }) = self.dialogs {
                    self.start(move || open().map(Action::Open));
                }
            }
            Effect::PickSave(document) => {
                if let Some(Dialogs { save, .. }) = self.dialogs {
                    self.start(move || save().map(|path| Action::SaveTo(document, path)));
                }
            }
            Effect::Save(document, path, kept) => self.write(move || {
                zone!("Save the recording");
                let saved = match recording::save(&document, &path) {
                    Ok(()) => match store_with(&path, &kept) {
                        Ok(()) => Ok(Source::File(path).to_string()),
                        Err(error) => Err(trf!(
                            "The recording was saved, but not its markers: {}",
                            "Die Aufnahme ist gespeichert, aber ihre Marken nicht: {}",
                            problem(&error)
                        )),
                    },
                    Err(error) => Err(trf!(
                        "Could not save: {}",
                        "Nicht gespeichert: {}",
                        problem(&error)
                    )),
                };
                Action::Saved(saved)
            }),
            Effect::PickList(markers) => {
                if let Some(Dialogs { list, .. }) = self.dialogs {
                    self.start(move || list().map(|path| Action::SaveList(markers, path)));
                }
            }
            Effect::StoreMarkers(path, list) => self.write(move || {
                zone!("Save the markers");
                let stored = markers::store(&path, &list);
                Action::MarkersStored(stored.map_err(|error| {
                    trf!(
                        "The markers could not be saved: {}",
                        "Die Marken ließen sich nicht speichern: {}",
                        problem(&error)
                    )
                }))
            }),
            Effect::StoreSettings(kept) => {
                let file = self.settings.clone();
                self.write(move || {
                    zone!("Save the settings");
                    let stored = file.map_or(Ok(()), |file| {
                        let [before, now] = &*kept;
                        settings::store(&file, before, now)
                    });
                    Action::SettingsStored(stored.map_err(|error| {
                        trf!(
                            "The settings could not be saved: {}",
                            "Die Einstellungen ließen sich nicht speichern: {}",
                            problem(&error)
                        )
                    }))
                });
            }
            Effect::ListRecordings { number, delete } => {
                let folder = self.recordings.clone();
                self.start(move || {
                    zone!("List the recordings");
                    let deleted = delete.map_or(Ok(()), |entry| recordings::delete(&entry));
                    let failed = deleted.err().map(|error| {
                        trf!("Not deleted: {}", "Nicht gelöscht: {}", problem(&error))
                    });
                    let list = recordings::list(folder.as_deref(), SystemTime::now());
                    let list = list
                        .map_err(|error| trf!("Recordings: {}", "Aufnahmen: {}", problem(&error)));
                    Some(Action::RecordingsListed(number, list, failed))
                });
            }
            Effect::Measure(on) => {
                if let Some((signals, start)) = self.background.clone() {
                    // One after the other, so that the last click counts.
                    self.write(move || {
                        zone!("Switch the measuring");
                        let on = on.unwrap_or_else(|| !signals.is_off());
                        let switched = if on || !signals.is_off() {
                            signals.switch(on, start)
                        } else {
                            Ok(())
                        };
                        let on = !signals.is_off() && switched.is_ok();
                        let problem = switched.err().map(|error| {
                            trf!(
                                    "Measuring in the background could not be switched: {}. \
                                     Start Timesaver again; if that does not help, install it again.",
                                    "Das Messen im Hintergrund ließ sich nicht umschalten: {}. Starte \
                                     Timesaver neu; hilft das nicht, installiere es neu.",
 problem(&error.into())
                            )
                        });
                        Action::Measuring(on, problem)
                    });
                }
            }
            Effect::Reports(wish) => {
                let recordings = self
                    .background
                    .as_ref()
                    .map(|(signals, _)| signals.folder());
                let place = self.settings.as_deref().zip(recordings);
                let place = place.map(|(settings, folder)| Place::new(settings, folder));
                let github = self.github.clone();
                let ends = wish == Wish::Disconnect;
                let work = move || {
                    zone!("Connect the reports");
                    let status = place.map_or(Ok(Reports::default()), |place| {
                        place.fulfil(wish, &github, SystemTime::now())
                    });
                    Action::ReportsAre(status.map_err(|error| problem(&error)))
                };
                if ends {
                    // Counts also if the window is closed at once.
                    self.write(work);
                } else {
                    // May wait for the network. Nothing that is saved waits for it.
                    self.start(move || Some(work()));
                }
            }
            Effect::StartLive(number) => self.start_live(number),
            Effect::StopLive => {
                if let Some((_, stream)) = &self.live {
                    stream.finish();
                }
            }
            Effect::Watch(program) => {
                if let Some((_, stream)) = &self.live {
                    stream.watch(program);
                }
            }
            Effect::Discard(document) => self.start(move || {
                zone!("Free memory");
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
            if matches!(effect, UpdateEffect::TidyUp) {
                let reason = installation.tidy_up()?;
                return Some(Action::Update(UpdateAction::FailedBefore(reason)));
            }
            Some(Action::Update(match effect {
                UpdateEffect::TidyUpAndCheck => {
                    if let Some(reason) = installation.tidy_up() {
                        // Fails only if the window is gone.
                        let _ = sender.send(Action::Update(UpdateAction::FailedBefore(reason)));
                        wake();
                    }
                    zone!("Look for an update");
                    UpdateAction::Checked(installation.check())
                }
                // Done above.
                UpdateEffect::TidyUp => return None,
                UpdateEffect::Check => {
                    zone!("Look for an update");
                    UpdateAction::Checked(installation.check())
                }
                UpdateEffect::Download(offer, progress) => {
                    zone!("Download the update");
                    let result = installation.download(&offer, &progress, &*wake);
                    UpdateAction::Downloaded(progress, result.map_err(|error| problem(&error)))
                }
                UpdateEffect::Install(package) => {
                    zone!("Install the update");
                    let result = installation.install(&package);
                    UpdateAction::Started(result.map_err(|error| problem(&error)))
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

    /// What is started later takes over the language of this thread by itself.
    pub(crate) fn speak(&self, language: Language) {
        if let Some((_, stream)) = &self.live {
            stream.speak(language);
        }
    }

    fn start_live(&mut self, number: u64) {
        // Frees the port first.
        self.live = None;
        match Stream::start(self.port, self.signals.as_ref(), Arc::clone(&self.wake)) {
            Ok(stream) => self.live = Some((number, stream)),
            Err(error) => {
                let text = trf!(
                    "Live: port {} cannot be used ({}). Close other Timesaver windows and \
                         \"trace-app live\", then try again.",
                    "Live: Anschluss {} ist belegt ({}). Schließe andere Timesaver-Fenster \
                         und \"trace-app live\" und versuche es noch einmal.",
                    self.port,
                    problem(&error.into())
                );
                let update = Update {
                    status: Status::Failed(text),
                    programs: Vec::new(),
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
        self.signals = None;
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

    /// Writes a file once the ones before are written, so that the latest version stays.
    fn write(&mut self, work: impl FnOnce() -> Action + Send + 'static) {
        let before = self.saving.take();
        self.saving = Some(self.spawn(move || {
            if let Some(before) = before {
                // It fails only if that thread crashed; then there is nothing to wait for.
                let _ = before.join();
            }
            Some(work())
        }));
    }

    /// Waits until no file is being written any more and returns what came of it. Everything else
    /// that is ready is thrown away, so this is only for the end.
    pub(crate) fn finish_saving(&mut self) -> Vec<Action> {
        self.join_saving();
        let saved = |action: &Action| {
            matches!(
                action,
                Action::Saved(_) | Action::MarkersStored(_) | Action::SettingsStored(_)
            )
        };
        self.results.try_iter().filter(saved).collect()
    }

    fn join_saving(&mut self) {
        if let Some(saving) = self.saving.take() {
            // It fails only if that thread crashed; then there is nothing to wait for.
            let _ = saving.join();
        }
    }

    fn start(&self, work: impl FnOnce() -> Option<Action> + Send + 'static) {
        self.spawn(work);
    }

    fn spawn(&self, work: impl FnOnce() -> Option<Action> + Send + 'static) -> JoinHandle<()> {
        let sender = self.sender.clone();
        let wake = Arc::clone(&self.wake);
        let workers = self.workers.clone();
        let language = language::spoken();
        thread::spawn(move || {
            language::speak(language);
            let action = match workers {
                Some(workers) => workers.record(work),
                None => work(),
            };
            if let Some(action) = action {
                // Fails only if the window is gone.
                let _ = sender.send(action);
                wake();
            }
        })
    }
}

/// Closing the window while a file is written would leave a temporary file behind.
impl Drop for Loader {
    fn drop(&mut self) {
        self.join_saving();
    }
}

/// Writes the markers next to a trace that was just saved.
fn store_with(trace: &Path, kept: &Kept) -> anyhow::Result<()> {
    let file = markers::file_for(trace);
    if !kept.owned {
        // The list there belongs to a recording that is gone now, or to somebody else.
        markers::set_aside(&file)?;
    }
    markers::store(&file, &kept.list)
}

fn open(source: &Source) -> Result<Arc<Document>, String> {
    read(source)
        .map(Arc::new)
        .map_err(|error| format!("{source}: {}", problem(&error)))
}

fn read(source: &Source) -> anyhow::Result<Document> {
    let trace = match source {
        Source::Demo => load(&write_demo(Vec::new(), DemoConfig::default())?[..])?,
        Source::File(path) => load_file(path)?,
        Source::Recording(entry) => return recordings::open(entry),
    };
    let mut document = Document::new(source.to_string(), trace);
    if let Source::File(path) = source {
        recordings::add_markers(&mut document, path);
    }
    Ok(document)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::tests::Folder;
    use crate::recording::tests::recorded;

    fn loader() -> Loader {
        let dialogs = Dialogs {
            open: || Some("picked.trace".into()),
            save: || Some("saved.trace".into()),
            list: || Some("list.csv".into()),
        };
        Loader::new(|| {}, Some(dialogs))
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
    fn the_picked_name_saves_the_document_that_was_asked_for() {
        let mut loader = loader();
        let document = Arc::new(recorded(1));
        loader.run(Effect::PickSave(Arc::clone(&document)));
        let Some(Action::SaveTo(picked, path)) = loader.wait() else {
            panic!("expected a file name")
        };
        assert!(Arc::ptr_eq(&picked, &document));
        assert_eq!(path, PathBuf::from("saved.trace"));

        drop(picked);
        let cancel = Dialogs {
            open: || None,
            save: || None,
            list: || None,
        };
        let mut loader = Loader::new(|| {}, Some(cancel));
        loader.run(Effect::PickSave(Arc::clone(&document)));
        // Until the dialog's thread is done with the document.
        while Arc::strong_count(&document) > 1 {
            thread::yield_now();
        }
        assert!(loader.poll().is_none());
    }

    #[test]
    fn a_result_is_reported_after_saving() {
        let folder = Folder::new("loader-saved");
        let mut loader = loader();
        let document = Arc::new(recorded(1));
        let path = folder.0.join("a.trace");
        loader.run(Effect::Save(Arc::clone(&document), path, Kept::default()));
        let Some(Action::Saved(Ok(name))) = loader.wait() else {
            panic!("not saved")
        };
        assert_eq!(name, "a.trace");
        loader.run(Effect::Save(document, folder.0.clone(), Kept::default()));
        let Some(Action::Saved(Err(error))) = loader.wait() else {
            panic!("expected an error")
        };
        assert!(error.starts_with("Could not save: "), "{error}");
    }

    #[test]
    fn closing_waits_until_the_file_is_complete() {
        let folder = Folder::new("loader-closed");
        let path = folder.0.join("a.trace");
        // Large enough that it is not written by chance before the check.
        let document = Arc::new(recorded(500_000));
        let mut loader = loader();
        loader.run(Effect::Save(document, path.clone(), Kept::default()));
        drop(loader);
        assert_eq!(folder.files(), 1);
        assert_eq!(load_file(&path).unwrap().threads[0].zones.len(), 500_000);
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
