//! Everything the window shows, and the only place that changes it.

use std::mem;
use std::path::PathBuf;
use std::sync::Arc;

use trace_core::TimeRange;
use trace_core::changes::Changes;
use trace_core::explain::Explanation;
use trace_core::search::Hits;
use trace_format::{Timestamp, ZoneId};

use crate::analysis::{Analysis, FrameRef, Question, Tab};
use crate::document::Document;
use crate::language::{tr, trf};
use crate::limits::{self, Frames};
use crate::loading::Source;
use crate::markers::{MAX_MARKERS, Marker, Markers, clean_name, file_for};
use crate::recording::{Recording, RecordingId};
use crate::recordings::Entry;
use crate::reports::{self, Wish};
use crate::settings::{self, Settings};
use crate::stream::{Program, Status, Update};
use crate::update::{UpdateAction, UpdateEffect, Updates};
use crate::view::{Limits, View};

/// Something the user or the program wants to happen.
#[derive(Debug)]
pub(crate) enum Action {
    LoadDemo,
    /// Ask the user for a file.
    PickFile,
    Open(PathBuf),
    /// A trace has been loaded, or an error text. The number tells which request this answers.
    Loaded(u64, Result<Arc<Document>, String>),
    CloseError,
    /// Look for what crashed programs have left behind, and show the list.
    OpenRecordings,
    CloseRecordings,
    /// Open or close the window with the settings.
    OpenSettings(bool),
    /// Switch the measuring in the background on or off, or with `None` start it if it is not
    /// switched off.
    Measure(Option<bool>),
    /// Whether there is measuring in the background now, and an error text.
    Measuring(bool, Option<String>),
    /// Connect the reports with a repository, end that, or see how it is.
    Reports(Wish),
    /// How sending reports is set up now, or why a wish could not be fulfilled.
    ReportsAre(Result<reports::Status, String>),
    /// Change the settings.
    Set(Settings),
    /// The settings of the last time have been read, or an error text.
    Remembered(Result<settings::Kept, String>),
    /// The settings have been written, or an error text.
    SettingsStored(Result<(), String>),
    /// Remove the limit for these frames.
    ForgetLimit(Frames),
    /// Open the book that explains the program at this chapter, or close it.
    Read(Option<usize>),
    /// The list with this number, or an error text. Then the reason why a recording was not deleted.
    RecordingsListed(u64, Result<Vec<Entry>, String>, Option<String>),
    /// Show the recording at this position of the list.
    OpenRecording(usize),
    /// Ask whether the recording at this position may be deleted, or stop asking.
    AskDelete(Option<usize>),
    /// Delete the recording that was asked about.
    DeleteRecording,
    /// The timeline has this many pixels.
    Resize {
        width: f64,
        height: f64,
    },
    /// Make everything this much wider around a pixel.
    Zoom {
        factor: f64,
        x: f64,
    },
    /// Move the contents by this many pixels.
    Move {
        dx: f64,
        dy: f64,
    },
    Show(TimeRange),
    ShowAll,
    Pin(ZoneId),
    Unpin,
    /// Pin a zone and bring it into view, also when its thread is scrolled away.
    Reveal(ZoneId),
    /// Highlight all zones whose name contains this text. Nothing if it is empty.
    Search(String),
    /// The search with this number is ready.
    Found(u64, Box<Hits>),
    /// Go to the next hit of the search, or to the one before.
    Jump(Direction),
    /// The user is marking the time from the first moment to the second one, which can be earlier.
    Mark(Timestamp, Timestamp),
    /// Select what is marked. If that has no length, nothing changes.
    SelectMarked,
    /// Forget what is being marked.
    StopMarking,
    /// Select a frame and show it, or select the whole trace.
    SelectFrame(Option<FrameRef>),
    /// Choose the frame to compare the selected one with.
    CompareWith(Option<FrameRef>),
    /// Set how long the frames of this series may take in nanoseconds, or remove the limit.
    SetLimit(usize, Option<u64>),
    /// Mark a place: what is selected, or else this moment, or else the middle of the view. While
    /// the view follows a program, the newest moment.
    AddMarker(Option<Timestamp>),
    /// These name a marker by its position in the list.
    RenameMarker(usize, String),
    /// Give a marker the next colour.
    ColorMarker(usize),
    DeleteMarker(usize),
    /// Bring a marker into view.
    ShowMarker(usize),
    /// Ask the user where to save a copy of the list of markers.
    PickList,
    /// Save the list that they saw when they clicked.
    SaveList(Vec<Marker>, PathBuf),
    /// The markers have been written, or an error text.
    MarkersStored(Result<(), String>),
    /// Ask the user for a recording to compare the shown one with.
    PickBefore,
    /// Compare what is shown with this file.
    OpenBefore(PathBuf),
    /// The recording to compare with has been loaded, or an error text.
    BeforeLoaded(u64, Result<Arc<Document>, String>),
    /// Remember the shown recording, to compare later ones with it.
    KeepAsBefore,
    /// Forget the recording to compare with.
    ForgetBefore,
    /// The comparison with this number is ready.
    Compared(u64, Box<Changes>),
    /// Open a page of the analysis panel, or close the panel.
    OpenTab(Option<Tab>),
    /// Why a frame took so long, unless there is too little to compare with.
    Explained(u64, Option<Explanation>),
    /// The analysis with this number is ready.
    Analysed(u64, Box<Analysis>),
    /// Show only this bar of the flame graph (its position) and what is inside it, or everything.
    FocusFlame(Option<usize>),
    /// Wait for a running program and show it while it runs.
    StartLive,
    /// End the live view. What was recorded until now stays.
    StopLive,
    /// News of the live view with this number.
    LiveUpdate(u64, Update),
    /// Show this program of the live view.
    ShowProgram(u32),
    /// Keep the newest moment in view, also if the program has started again since.
    Follow,
    /// Show the newest version of the shown recording, and its end.
    ShowNewest,
    /// About a newer version of this program.
    Update(UpdateAction),
    /// Ask the user where to save the live recording that is shown.
    PickSave,
    /// Save the recording of this document to this file.
    SaveTo(Arc<Document>, PathBuf),
    /// Save the recording that is shown to this file.
    Save(PathBuf),
    /// Saving has finished: the name of the file, or an error text.
    Saved(Result<String, String>),
}

/// Where to look for another hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Direction {
    Next,
    Previous,
}

/// The markers that are saved with a recording.
#[derive(Debug, Default)]
pub(crate) struct Kept {
    pub(crate) list: Vec<Marker>,
    /// Whether the list next to the file already belongs to this recording. Any other list there is
    /// not lost, but renamed.
    pub(crate) owned: bool,
}

/// Work that [`State::apply`] asks for but does not do itself.
#[derive(Debug)]
pub(crate) enum Effect {
    /// Load a trace. Ends the live view.
    Load(u64, Source),
    /// Start the live view with this number. Ends the one before.
    StartLive(u64),
    /// End the live view, but deliver what has arrived.
    StopLive,
    /// The live view should make new pictures of this program.
    Watch(u32),
    /// Tell why this frame took so long.
    Explain(u64, Arc<Document>, FrameRef),
    /// Answer a question about a trace.
    Analyse(u64, Arc<Document>, Question),
    PickBefore,
    /// Delete a recording if there is one, then list all.
    ListRecordings {
        number: u64,
        delete: Option<Box<Entry>>,
    },
    /// Load a recording to compare with. The live view goes on.
    LoadBefore(u64, Source),
    /// Switch the measuring in the background, or with `None` start it if it is not switched off.
    Measure(Option<bool>),
    /// Compare two recordings: before and after.
    Compare(u64, Arc<Document>, Arc<Document>),
    /// Search the names of a trace for a text.
    Search(u64, Arc<Document>, String),
    PickFile,
    /// Ask the user where to save this document. It is the one they saw when they clicked, even
    /// if a newer one arrives while the dialog is open.
    PickSave(Arc<Document>),
    /// Save a recording with its markers.
    Save(Arc<Document>, PathBuf, Kept),
    /// Do something with the connection for the reports.
    Reports(Wish),
    /// Write what has changed in the settings: how they were before, and now.
    StoreSettings(Box<[settings::Kept; 2]>),
    PickList(Vec<Marker>),
    /// Write the markers to this file.
    StoreMarkers(PathBuf, Vec<Marker>),
    /// Free the memory of a trace, which can take a while.
    Discard(Arc<Document>),
    Update(UpdateEffect),
}

/// The page with the recordings that crashed programs have left behind.
#[derive(Debug, Default)]
pub(crate) struct Recordings {
    /// The newest first. `None` until it is known.
    pub(crate) list: Option<Vec<Entry>>,
    /// The position of the recording that the user may want to delete.
    pub(crate) asking: Option<usize>,
}

/// A hit that is jumped to is at least this many pixels wide.
const MIN_HIT: f64 = 60.0;
/// And at most this part of the width.
const MAX_HIT: f64 = 0.8;

/// The search for names.
#[derive(Debug, Default)]
pub(crate) struct Search {
    /// What the user has typed.
    pub(crate) text: String,
    /// What was found last. It can still belong to an earlier text.
    pub(crate) hits: Option<Box<Hits>>,
    /// Number of the latest search.
    number: u64,
    /// Whether the latest search is still on its way.
    calculating: bool,
    /// The text or the trace has changed since the latest search began.
    outdated: bool,
    /// The user wants to go to a hit as soon as the hits are known.
    jump: Option<Direction>,
}

impl Search {
    /// The hits were those of another trace, also those that are on their way.
    fn forget_hits(&mut self) {
        *self = Self {
            text: mem::take(&mut self.text),
            number: self.number + 1,
            ..Self::default()
        };
        self.outdated = !self.query().is_empty();
    }

    /// Spaces around the text do not count.
    fn query(&self) -> &str {
        self.text.trim()
    }

    /// The hits for the current text.
    pub(crate) fn answer(&self) -> Option<&Hits> {
        let hits = self.hits.as_deref();
        hits.filter(|hits| hits.query() == self.query())
    }
}

/// The comparison of two recordings.
#[derive(Debug, Default)]
pub(crate) struct Comparison {
    /// The other recording. The one that is shown is compared with it.
    pub(crate) before: Option<Arc<Document>>,
    /// The latest answer.
    pub(crate) changes: Option<Box<Changes>>,
    pub(crate) work: Work,
    /// Number of the latest work.
    number: u64,
    /// One of the recordings has changed since the latest comparison began.
    outdated: bool,
}

/// What is being done for the comparison. Only one thing at a time.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Work {
    #[default]
    Nothing,
    Loading,
    Comparing,
}

impl Comparison {
    /// Begins new work. The result of the one before no longer counts.
    fn begin(&mut self, work: Work) -> u64 {
        // An answer that will not count has to be asked for again.
        self.outdated |= self.work == Work::Comparing;
        self.number += 1;
        self.work = work;
        self.number
    }

    /// One of the recordings is another one now.
    fn restart(&mut self) {
        self.changes = None;
        self.outdated = true;
        if self.work == Work::Comparing {
            self.begin(Work::Nothing);
        }
    }
}

/// How much time the live view shows until the user zooms.
const NS_PER_SECOND: f64 = 1e9;
/// The part of the width that stays free to the right of the newest moment.
const LIVE_GAP: f64 = 0.02;

/// The live view.
#[derive(Debug)]
pub(crate) struct Live {
    /// Whether the program that is shown is connected.
    pub(crate) running: bool,
    /// Whether no program at all is connected.
    pub(crate) waiting: bool,
    /// How many nanoseconds are visible while the view follows the newest moment. `None` while the
    /// user looks at something else.
    pub(crate) follow: Option<f64>,
    /// The user has ended it, and the last data are on their way.
    pub(crate) stopping: bool,
}

/// Why the selected frame took so long.
#[derive(Debug, Default)]
pub(crate) struct Reason {
    /// The frame that was asked about.
    frame: Option<FrameRef>,
    /// Changes with every question, so that late answers are known.
    number: u64,
    /// `None` until it is calculated. `Some(None)` if there is too little to compare with.
    pub(crate) answer: Option<Option<Explanation>>,
}

impl Reason {
    fn forget(&mut self) {
        *self = Self {
            number: self.number + 1,
            ..Self::default()
        };
    }

    /// Whether an answer is on its way.
    pub(crate) fn is_calculating(&self) -> bool {
        self.frame.is_some() && self.answer.is_none()
    }
}

/// The programs of the latest live view. They stay after it has ended.
#[derive(Debug, Default)]
pub(crate) struct Programs {
    /// In the order they connected.
    pub(crate) list: Vec<Program>,
    /// The id of the one that is shown.
    pub(crate) shown: Option<u32>,
    /// Its name. The list forgets it once the program starts again.
    name: String,
    /// The latest program that could be shown so far.
    seen: u32,
}

impl Programs {
    fn get(&self, id: u32) -> Option<&Program> {
        self.list.iter().find(|program| program.id == id)
    }

    /// Whether the program that is shown is connected.
    fn is_running(&self) -> bool {
        let shown = self.shown.and_then(|id| self.get(id));
        shown.is_some_and(|program| program.connected)
    }

    /// The latest program that has something to show.
    fn latest(&self) -> Option<&Program> {
        self.list
            .iter()
            .rev()
            .find(|program| program.document.is_some())
    }

    /// The same program as the one that is shown, if that has ended and was started again.
    pub(crate) fn newer(&self) -> Option<u32> {
        let shown = self.shown.filter(|_| !self.is_running())?;
        let latest = self.list.iter().rfind(|program| {
            program.id > shown && program.document.is_some() && program.name == self.name
        });
        latest.map(|program| program.id)
    }
}

/// Everything the window shows.
#[derive(Debug)]
pub(crate) struct State {
    pub(crate) document: Option<Arc<Document>>,
    pub(crate) view: View,
    /// Size of the timeline in pixels.
    pub(crate) width: f64,
    pub(crate) height: f64,
    /// How far the rows are scrolled up.
    pub(crate) scroll: f64,
    /// The zone whose details are shown.
    pub(crate) pinned: Option<ZoneId>,
    pub(crate) search: Search,
    pub(crate) comparison: Comparison,
    pub(crate) error: Option<String>,
    /// What is being loaded.
    pub(crate) loading: Option<Source>,
    /// What the user is marking: where the mouse button was pressed and where the pointer is.
    pub(crate) marking: Option<(Timestamp, Timestamp)>,
    /// Which stretch of time or which frames are selected.
    pub(crate) question: Question,
    /// The frame series of the chart, once the user has chosen one.
    pub(crate) series: Option<usize>,
    /// The name of the series that the user has chosen last. It may appear only later.
    series_name: Option<String>,
    pub(crate) limits: limits::Limits,
    /// The open page of the analysis panel.
    pub(crate) tab: Option<Tab>,
    /// The answer to `question`. Only calculated while a page is open.
    pub(crate) analysis: Option<Box<Analysis>>,
    /// Why the selected frame took so long.
    pub(crate) reason: Reason,
    /// The enlarged bar of the flame graph.
    pub(crate) flame_focus: Option<usize>,
    /// The live view, while it is on.
    pub(crate) live: Option<Live>,
    pub(crate) programs: Programs,
    /// Traces that are not needed any more. Freeing them takes a while.
    garbage: Vec<Arc<Document>>,
    pub(crate) updates: Updates,
    pub(crate) settings: Settings,
    /// Whether the window with the settings is open. The rest can be used meanwhile.
    pub(crate) settings_open: bool,
    /// Whether programs are measured in the background. `None` where that is not possible.
    pub(crate) measuring: Option<bool>,
    /// How many times the measuring is being switched.
    pub(crate) switching: usize,
    /// How sending reports is set up, as far as this window knows.
    pub(crate) reports: reports::Status,
    /// Why the last wish about it could not be fulfilled.
    pub(crate) reports_error: Option<String>,
    /// What to do next with it.
    reports_wish: Option<Wish>,
    pub(crate) reports_busy: bool,
    /// The settings have changed since they were last written.
    settings_changed: bool,
    /// The settings as this window knows them from the file.
    settings_in_file: settings::Kept,
    /// The settings that are being written.
    pub(crate) settings_storing: Option<settings::Kept>,
    /// The open chapter of the book. The book covers everything but the toolbar.
    pub(crate) book: Option<usize>,
    /// The page with the recordings, while it is open.
    pub(crate) recordings: Option<Recordings>,
    /// Number of the latest list of recordings.
    recordings_number: u64,
    /// The recording that is being written to a file.
    pub(crate) saving: Option<RecordingId>,
    /// To which file, and with which markers.
    saving_to: (PathBuf, Vec<Marker>),
    /// The markers of the shown trace.
    pub(crate) markers: Markers,
    /// The markers of recordings that were shown before and could be shown again.
    other_markers: Vec<(RecordingId, Markers)>,
    /// How many lists of markers are being written.
    pub(crate) storing: usize,
    /// The name of the file that was saved last, until another trace is shown.
    pub(crate) saved: Option<String>,
    /// Number of the latest request to load something or to start the live view.
    request: u64,
    /// Number of the latest analysis.
    analysis_number: u64,
    /// Whether the latest analysis is still on its way.
    calculating: bool,
    /// The trace has grown since the latest analysis began.
    outdated: bool,
}

impl Default for State {
    fn default() -> Self {
        Self {
            programs: Programs::default(),
            garbage: Vec::new(),
            document: None,
            view: View {
                start_ns: 0.0,
                ns_per_px: 1.0,
            },
            width: 1_000.0,
            height: 600.0,
            scroll: 0.0,
            pinned: None,
            search: Search::default(),
            comparison: Comparison::default(),
            error: None,
            loading: None,
            marking: None,
            question: Question::default(),
            series: None,
            series_name: None,
            limits: limits::Limits::default(),
            tab: None,
            analysis: None,
            reason: Reason::default(),
            flame_focus: None,
            request: 0,
            analysis_number: 0,
            calculating: false,
            outdated: false,
            live: None,
            updates: Updates::default(),
            settings: Settings::default(),
            settings_open: false,
            measuring: None,
            switching: 0,
            reports: reports::Status::default(),
            reports_error: None,
            reports_wish: None,
            reports_busy: false,
            settings_changed: false,
            settings_in_file: settings::Kept::default(),
            settings_storing: None,
            book: None,
            recordings: None,
            recordings_number: 0,
            saving: None,
            saving_to: Default::default(),
            markers: Markers::default(),
            other_markers: Vec::new(),
            storing: 0,
            saved: None,
        }
    }
}

impl State {
    /// Carries out an action.
    #[must_use = "effects have to be carried out"]
    pub(crate) fn apply(&mut self, action: Action) -> Option<Effect> {
        match action {
            Action::Update(action) => return self.updates.apply(action).map(Effect::Update),
            Action::LoadDemo => return Some(self.load(Source::Demo)),
            Action::Open(path) => return Some(self.load(Source::File(path))),
            Action::PickFile => return Some(Effect::PickFile),
            Action::Loaded(request, result) if request == self.request => {
                self.loading = None;
                match result {
                    Ok(document) => {
                        self.forget_programs();
                        self.tab = self.tab.filter(|tab| *tab != Tab::Programs);
                        self.show(document);
                    }
                    Err(error) => self.error = Some(error),
                }
            }
            // The user has asked for something else since.
            Action::Loaded(_, result) => return result.ok().map(Effect::Discard),
            Action::CloseError => self.error = None,
            Action::OpenRecordings => {
                self.error = None;
                return Some(self.list_recordings(None));
            }
            Action::CloseRecordings => self.recordings = None,
            Action::Read(chapter) => self.book = chapter,
            Action::OpenSettings(open) => {
                self.settings_open = open;
                // Creative Hub has a switch for it too.
                if open && self.measuring.is_some() {
                    // The collector may have failed to send something.
                    self.reports_wish.get_or_insert(Wish::Look);
                    return self.apply(Action::Measure(None));
                }
            }
            Action::Measure(on) => {
                self.switching += 1;
                self.measuring = on.or(self.measuring);
                return Some(Effect::Measure(on));
            }
            Action::Measuring(on, problem) => {
                self.switching = self.switching.saturating_sub(1);
                self.measuring = Some(on);
                self.error = problem.or(self.error.take());
            }
            Action::Reports(wish) => {
                self.reports_error = None;
                self.reports_wish = Some(wish);
            }
            Action::ReportsAre(result) => {
                self.reports_busy = false;
                match result {
                    Ok(status) => self.reports = status,
                    Err(error) => self.reports_error = Some(error),
                }
            }
            Action::Set(settings) => {
                let settings = settings.within_limits();
                if settings != self.settings {
                    let span = settings.live_seconds * NS_PER_SECOND;
                    let new_span = settings.live_seconds != self.settings.live_seconds;
                    if let Some(document) = &self.document {
                        // What is at the top edge stays there.
                        let (old, new) = (self.settings.bar_height, settings.bar_height);
                        self.scroll = document.moved(self.scroll, old, new);
                    }
                    self.settings = settings;
                    self.settings_changed = true;
                    // While looking at something else, it counts from the next "Follow" on.
                    let follow = self.live.as_mut().and_then(|live| live.follow.as_mut());
                    if let (Some(follow), true) = (follow, new_span) {
                        *follow = span;
                        self.follow();
                    }
                }
            }
            Action::Remembered(Ok(kept)) => {
                self.settings_in_file = kept.clone();
                self.settings = kept.settings;
                self.limits.restore(kept.limits);
            }
            Action::Remembered(Err(error)) => self.error = Some(error),
            Action::SettingsStored(result) => {
                let stored = self.settings_storing.take();
                match result {
                    Ok(()) => self.settings_in_file = stored.unwrap_or_default(),
                    // The next change tries to write everything again.
                    Err(error) => self.error = Some(error),
                }
            }
            Action::ForgetLimit(frames) => {
                self.limits.forget(&frames);
                if let Some(document) = &self.document {
                    self.limits.update(document);
                }
                self.settings_changed = true;
            }
            Action::RecordingsListed(number, list, problem) => {
                let page = self.recordings.as_mut();
                let page = page.filter(|_| number == self.recordings_number)?;
                self.error = problem;
                match list {
                    Ok(list) => page.list = Some(list),
                    Err(error) => {
                        self.recordings = None;
                        self.error = Some(error);
                    }
                }
            }
            Action::OpenRecording(position) => {
                let entry = self.recording_entry(position)?;
                return Some(self.load(Source::Recording(entry)));
            }
            Action::AskDelete(position) => self.recordings.as_mut()?.asking = position,
            Action::DeleteRecording => {
                let position = self.recordings.as_ref()?.asking?;
                let entry = self.recording_entry(position)?;
                return Some(self.list_recordings(Some(entry)));
            }
            Action::Resize { width, height } => {
                self.width = width;
                self.height = height;
                self.follow();
            }
            Action::Zoom { factor, x } => {
                self.view = self.view.zoomed(factor, x, self.limits());
                if let Some(follow) = self.live.as_mut().and_then(|live| live.follow.as_mut()) {
                    *follow = self.view.ns_per_px * self.width;
                }
            }
            Action::Move { dx, dy } => {
                if dx != 0.0 {
                    self.stop_following();
                }
                self.view = self.view.moved(dx, self.limits());
                self.scroll -= dy;
            }
            Action::Show(range) => {
                self.stop_following();
                self.view = View::of(range, self.limits());
            }
            Action::ShowAll => {
                self.stop_following();
                if let Some(document) = &self.document {
                    self.view = View::of(document.trace.range(), self.limits());
                }
            }
            Action::Pin(zone) => {
                self.stop_following();
                self.pinned = Some(zone);
            }
            Action::Unpin => self.pinned = None,
            Action::Reveal(zone) => self.reveal(zone),
            Action::Search(text) => {
                let search = &mut self.search;
                search.text = text;
                search.jump = None;
                search.outdated = !search.query().is_empty();
                if !search.outdated {
                    search.hits = None;
                }
            }
            Action::Found(number, hits) => {
                // Otherwise the user has opened another trace or cleared the search since.
                if number == self.search.number {
                    self.search.calculating = false;
                    if !self.search.query().is_empty() {
                        self.search.hits = Some(hits);
                    }
                }
                if self.search.answer().is_some()
                    && let Some(direction) = self.search.jump.take()
                {
                    self.jump(direction);
                }
            }
            Action::Jump(direction) => {
                if self.searching() {
                    self.search.jump = Some(direction);
                } else {
                    self.jump(direction);
                }
            }
            Action::Mark(from, to) => {
                self.stop_following();
                self.marking = Some((from, to));
            }
            Action::SelectMarked => {
                let range = self.marked();
                self.marking = None;
                range?;
                return self.ask(Question {
                    range,
                    ..Question::default()
                });
            }
            Action::StopMarking => self.marking = None,
            Action::SelectFrame(frame) => {
                if let Some(frame) = frame {
                    // The place at the bottom now tells about the frame.
                    self.pinned = None;
                    self.choose_series(frame.series);
                }
                let range =
                    frame.and_then(|frame| Some(self.document.as_ref()?.frame(frame)?.range));
                if let Some(range) = range {
                    self.stop_following();
                    self.view = View::of(range, self.limits());
                }
                return self.ask(Question {
                    range: None,
                    frame,
                    ..self.question
                });
            }
            Action::CompareWith(other) => {
                return self.ask(Question {
                    other,
                    ..self.question
                });
            }
            Action::SetLimit(series, limit) => {
                self.choose_series(series);
                if let Some(document) = &self.document {
                    self.limits.set(document, series, limit);
                    self.settings_changed = true;
                }
            }
            Action::AddMarker(moment) => {
                let range = self.place_to_mark(moment)?;
                if !self.markers.add(range) {
                    self.error = Some(trf!(
                        "There can be only {MAX_MARKERS} markers.",
                        "Es kann nur {MAX_MARKERS} Marken geben."
                    ));
                    return None;
                }
                // Whoever watches a running program wants to go on watching.
                if self.live.as_ref().is_none_or(|live| live.follow.is_none()) {
                    self.tab = Some(Tab::Markers);
                    if self.question.range == Some(range) {
                        // The marker takes its place. No analysis is shown, so nothing is asked.
                        self.ask(Question::default());
                    }
                }
                return self.store_markers();
            }
            Action::RenameMarker(position, name) => {
                self.markers.get_mut(position)?.name = clean_name(&name);
                return self.store_markers();
            }
            Action::ColorMarker(position) => {
                self.markers.get_mut(position)?.next_color();
                return self.store_markers();
            }
            Action::DeleteMarker(position) => {
                self.markers.delete(position);
                return self.store_markers();
            }
            Action::ShowMarker(position) => {
                let range = self.markers.list().get(position)?.range;
                self.stop_following();
                if range.duration() > 0 {
                    self.view = View::of(range, self.limits());
                } else {
                    let half = self.width / 2.0 * self.view.ns_per_px;
                    self.view.start_ns = range.start.0 as f64 - half;
                }
            }
            Action::PickList => return Some(Effect::PickList(self.markers.list().to_vec())),
            Action::SaveList(list, path) => {
                self.storing += 1;
                return Some(Effect::StoreMarkers(path, list));
            }
            Action::MarkersStored(result) => {
                self.storing = self.storing.saturating_sub(1);
                if let Err(error) = result {
                    self.error = Some(error);
                }
            }
            Action::PickBefore => return Some(Effect::PickBefore),
            Action::OpenBefore(path) => {
                self.error = None;
                let number = self.comparison.begin(Work::Loading);
                return Some(Effect::LoadBefore(number, Source::File(path)));
            }
            Action::BeforeLoaded(number, result) if number == self.comparison.number => {
                self.comparison.work = Work::Nothing;
                match result {
                    Ok(document) => return self.compare_with(Some(document)),
                    Err(error) => self.error = Some(error),
                }
            }
            // The user has chosen something else since.
            Action::BeforeLoaded(_, result) => return result.ok().map(Effect::Discard),
            Action::KeepAsBefore => {
                self.comparison.begin(Work::Nothing);
                return self.compare_with(self.document.clone());
            }
            Action::ForgetBefore => {
                self.comparison.begin(Work::Nothing);
                return self.compare_with(None);
            }
            Action::Compared(number, changes) => {
                if number == self.comparison.number {
                    self.comparison.work = Work::Nothing;
                    self.comparison.changes = Some(changes);
                }
            }
            Action::OpenTab(tab) => {
                self.tab = tab;
                if tab == Some(Tab::Limit) {
                    // It would be confusing if a new series took its place.
                    self.choose_series(self.shown_series());
                }
                return self.ask(self.question);
            }
            Action::Explained(number, explanation) => {
                if number == self.reason.number {
                    self.reason.answer = Some(explanation);
                }
            }
            Action::Analysed(number, analysis) if number == self.analysis_number => {
                self.calculating = false;
                if self.flame_focus.is_some() && self.analysis.is_some() {
                    // In the new flame graph the enlarged bar may be at another position.
                    self.outdated = true;
                    return None;
                }
                self.analysis = Some(analysis);
                return self.update_analysis();
            }
            // The user has asked something else since.
            Action::Analysed(..) => {}
            Action::FocusFlame(bar) => {
                self.flame_focus = bar;
                return self.update_analysis();
            }
            Action::StartLive => {
                self.request += 1;
                self.uncover();
                self.loading = None;
                self.error = None;
                self.live = Some(Live {
                    running: false,
                    follow: None,
                    waiting: true,
                    stopping: false,
                });
                self.forget_programs();
                return Some(Effect::StartLive(self.request));
            }
            Action::StopLive => {
                self.live.as_mut()?.stopping = true;
                return Some(Effect::StopLive);
            }
            Action::LiveUpdate(number, update) => return self.update_live(number, update),
            Action::ShowProgram(id) => return self.show_program(id),
            Action::Follow => {
                let span = self.settings.live_seconds * NS_PER_SECOND;
                let live = self.live.as_mut()?;
                // Once the program has ended, the next one must not replace what is shown.
                live.follow = live.running.then_some(span);
                self.uncover();
                if let Some(newer) = self.programs.newer() {
                    return self.show_program(newer);
                }
                return self.show_newest();
            }
            Action::ShowNewest => {
                self.newest()?;
                self.uncover();
                return self.show_newest();
            }
            Action::PickSave => {
                return self.recorded().map(Effect::PickSave);
            }
            Action::SaveTo(document, path) => return self.save(document, path),
            Action::Save(path) => match self.recorded() {
                Some(document) => return self.save(document, path),
                None if self.saving.is_some() => {}
                None => {
                    self.error = Some(
                        tr!("There is nothing to save. Only recordings can be saved: click \
                             \"Live\" and start your program.", "Es gibt nichts zu speichern. Nur Aufnahmen lassen sich speichern: Klicke auf \
                             \"Live\" und starte dein Programm.")
                            .to_owned(),
                    );
                }
            },
            Action::Saved(result) => {
                let saved = self.saving.take();
                match result {
                    // Another trace may be on the screen by now. The name is not about that one.
                    Ok(name) => {
                        self.saved = (saved == self.shown_recording()).then_some(name);
                        return self.keep_markers(&saved?);
                    }
                    Err(error) => self.error = Some(error),
                }
            }
        }
        self.view = self.view.limited(self.limits());
        let content = self
            .document
            .as_ref()
            .map_or(0.0, |doc| doc.height(self.settings.bar_height));
        self.scroll = self.scroll.clamp(0.0, (content - self.height).max(0.0));
        None
    }

    fn reveal(&mut self, id: ZoneId) {
        let Some(document) = &self.document else {
            return;
        };
        let Some((_, zone)) = document.zone(id) else {
            return;
        };
        let range = TimeRange {
            start: zone.start,
            end: zone.end,
        };
        self.stop_following();
        self.view = View::of(range, self.limits());
        self.pin_visibly(id);
    }

    /// Pins a zone and scrolls to its lane.
    fn pin_visibly(&mut self, id: ZoneId) {
        self.pinned = Some(id);
        let Some(top) = self
            .document
            .as_ref()
            .and_then(|doc| doc.top_of(id, self.settings.bar_height))
        else {
            return;
        };
        // The ruler covers a part of the timeline, so keep some distance from the edges.
        let hidden =
            top < self.scroll || top + 3.0 * self.settings.bar_height > self.scroll + self.height;
        if hidden {
            self.scroll = top - self.height / 2.0;
        }
    }

    /// Goes to the next or previous hit: from the pinned zone, or else from the left edge.
    fn jump(&mut self, direction: Direction) {
        let (Some(document), Some(hits)) = (&self.document, self.search.answer()) else {
            return;
        };
        let trace = &document.trace;
        let left = Timestamp(self.view.start_ns.max(0.0).ceil() as u64);
        let hit = match (direction, self.pinned) {
            (Direction::Next, Some(zone)) => hits.after(trace, zone),
            (Direction::Next, None) => hits.from(trace, left),
            (Direction::Previous, Some(zone)) => hits.before_zone(trace, zone),
            (Direction::Previous, None) => hits.before_time(trace, left),
        };
        let Some((id, (_, zone))) = hit.and_then(|id| Some((id, document.zone(id)?))) else {
            return;
        };
        let (start, length) = (zone.start.0 as f64, zone.duration() as f64);
        self.stop_following();
        // The zoom stays, unless the hit would be too small to see or would not fit.
        let narrow = length / (self.width * MAX_HIT).max(1.0);
        let ns_per_px = self.view.ns_per_px.min(length / MIN_HIT).max(narrow);
        if ns_per_px > 0.0 {
            self.view.ns_per_px = ns_per_px;
            // The zoom has an end.
            self.view = self.view.limited(self.limits());
        }
        self.view.start_ns = start + length / 2.0 - self.width / 2.0 * self.view.ns_per_px;
        self.pin_visibly(id);
    }

    /// Whether the hits for the current text are still being looked for.
    pub(crate) fn searching(&self) -> bool {
        let wanted = self.document.is_some() && !self.search.query().is_empty();
        wanted && self.search.answer().is_none()
    }

    /// The search that is due after an action. One at a time, so that fast typing does not start
    /// many.
    fn next_search(&mut self) -> Option<Effect> {
        if !self.search.outdated || self.search.calculating {
            return None;
        }
        let document = Arc::clone(self.document.as_ref()?);
        let search = &mut self.search;
        search.number += 1;
        search.calculating = true;
        search.outdated = false;
        let query = search.query().to_owned();
        Some(Effect::Search(search.number, document, query))
    }

    /// Replaces the recording to compare with.
    fn compare_with(&mut self, before: Option<Arc<Document>>) -> Option<Effect> {
        self.comparison.restart();
        let old = mem::replace(&mut self.comparison.before, before);
        old.map(Effect::Discard)
    }

    /// Whether the shown recording is also the one to compare with.
    pub(crate) fn shows_before(&self) -> bool {
        let (Some(before), Some(shown)) = (&self.comparison.before, &self.document) else {
            return false;
        };
        let recording = |document: &Document| document.recording.as_ref().map(Recording::id);
        let same_recording = recording(before).is_some_and(|id| recording(shown) == Some(id));
        Arc::ptr_eq(before, shown) || same_recording
    }

    /// The comparison that is due after an action, if its page is open.
    fn next_comparison(&mut self) -> Option<Effect> {
        let wanted = self.comparison.outdated && self.tab == Some(Tab::Changes);
        if !wanted || self.comparison.work != Work::Nothing || self.shows_before() {
            return None;
        }
        let before = Arc::clone(self.comparison.before.as_ref()?);
        let after = Arc::clone(self.document.as_ref()?);
        self.comparison.outdated = false;
        let number = self.comparison.begin(Work::Comparing);
        Some(Effect::Compare(number, before, after))
    }

    /// Work that is due after an action. Call it until there is none.
    pub(crate) fn next_effect(&mut self) -> Option<Effect> {
        let garbage = self.garbage.pop().map(Effect::Discard);
        garbage
            .or_else(|| self.next_search())
            .or_else(|| self.next_reason())
            .or_else(|| self.next_comparison())
            .or_else(|| self.next_settings())
            .or_else(|| self.next_reports())
    }

    /// Asks about the selected frame if that is a new one.
    fn next_reason(&mut self) -> Option<Effect> {
        let frame = self.question.frame;
        if frame == self.reason.frame {
            return None;
        }
        self.reason.forget();
        self.reason.frame = frame;
        let document = Arc::clone(self.document.as_ref()?);
        Some(Effect::Explain(self.reason.number, document, frame?))
    }

    /// One wish after the other.
    fn next_reports(&mut self) -> Option<Effect> {
        if self.reports_busy {
            return None;
        }
        let wish = self.reports_wish.take()?;
        self.reports_busy = true;
        Some(Effect::Reports(wish))
    }

    /// Writes the settings when the last time is done, so that dragging a number does not write a
    /// file for every step.
    fn next_settings(&mut self) -> Option<Effect> {
        if self.settings_storing.is_some() || !mem::take(&mut self.settings_changed) {
            return None;
        }
        let now = settings::Kept {
            settings: self.settings.clone(),
            limits: self.limits.all().clone(),
        };
        self.settings_storing = Some(now.clone());
        let before = self.settings_in_file.clone();
        Some(Effect::StoreSettings(Box::new([before, now])))
    }

    /// The frame series that the chart shows: the one that the user has chosen, or else the first
    /// one that has a complete frame.
    pub(crate) fn shown_series(&self) -> usize {
        let first = || {
            let mut frames = self.document.as_ref()?.frames.iter();
            frames.position(Option::is_some)
        };
        self.series.or_else(first).unwrap_or(0)
    }

    fn choose_series(&mut self, series: usize) {
        let document = self.document.as_ref();
        if let Some(name) = document.and_then(|document| document.series_name(series)) {
            self.series_name = Some(name.to_owned());
            self.series = Some(series);
        }
    }

    /// Looks for the chosen series by its name, if it is not known in this trace yet.
    fn find_series(&mut self) {
        let (None, Some(name), Some(document)) = (self.series, &self.series_name, &self.document)
        else {
            return;
        };
        self.series = (0..document.frames.len()).find(|&series| {
            document.frames[series].is_some() && document.series_name(series) == Some(name)
        });
    }

    /// Whether the open page shows the [`Analysis`].
    fn shows_analysis(&self) -> bool {
        matches!(self.tab, Some(Tab::Flame | Tab::Top | Tab::Compare))
    }

    /// The stretch of time that the user is marking, if it has a length within the trace.
    pub(crate) fn marked(&self) -> Option<TimeRange> {
        let (from, to) = self.marking?;
        let all = self.document.as_ref()?.trace.range();
        let start = from.min(to).max(all.start);
        let end = from.max(to).min(all.end);
        (start < end).then_some(TimeRange { start, end })
    }

    /// Whether an answer is still being calculated.
    pub(crate) fn analysing(&self) -> bool {
        self.document.is_some() && self.shows_analysis() && self.analysis.is_none()
    }

    /// Changes the question and asks for the answer, unless it is known, on its way or not needed.
    fn ask(&mut self, question: Question) -> Option<Effect> {
        if question != self.question {
            // The flame graph stays the same if only the other frame changes, unless a longer trace
            // is or will be analysed.
            let shown = self.shows_analysis() && !self.outdated && !self.calculating;
            let same = shown
                && question.frame == self.question.frame
                && question.range == self.question.range;
            let focus = self.flame_focus.filter(|_| same);
            self.forget_analysis();
            self.flame_focus = focus;
            self.question = question;
        }
        if self.analysing() && !self.calculating {
            self.analyse()
        } else {
            self.update_analysis()
        }
    }

    /// Asks again if the trace has grown. One answer at a time, and the old one stays visible
    /// until then. An enlarged bar of the flame graph is known by its position, so it must not
    /// change while it is shown.
    fn update_analysis(&mut self) -> Option<Effect> {
        let wanted = self.outdated && self.shows_analysis() && self.flame_focus.is_none();
        if wanted && !self.calculating {
            self.analyse()
        } else {
            None
        }
    }

    fn analyse(&mut self) -> Option<Effect> {
        let document = Arc::clone(self.document.as_ref()?);
        self.analysis_number += 1;
        self.calculating = true;
        self.outdated = false;
        Some(Effect::Analyse(
            self.analysis_number,
            document,
            self.question,
        ))
    }

    fn forget_analysis(&mut self) {
        self.analysis = None;
        self.flame_focus = None;
        // An answer that is still on its way is outdated.
        self.analysis_number += 1;
        self.calculating = false;
    }

    /// The shown document, if it can be saved now.
    fn recorded(&self) -> Option<Arc<Document>> {
        let document = self.document.as_ref().filter(|_| self.saving.is_none())?;
        document.recording.as_ref()?;
        Some(Arc::clone(document))
    }

    fn shown_recording(&self) -> Option<RecordingId> {
        let recording = self.document.as_ref()?.recording.as_ref()?;
        Some(recording.id())
    }

    /// Starts saving, unless that is happening already.
    fn save(&mut self, document: Arc<Document>, path: PathBuf) -> Option<Effect> {
        let recording = document.recording.as_ref().map(Recording::id);
        if self.saving.is_some() || recording.is_none() {
            // Possible with two open file dialogs.
            self.error = Some(
                tr!(
                    "Another recording is still being saved. Save again.",
                    "Eine andere Aufnahme wird noch gespeichert. Speichere noch einmal."
                )
                .to_owned(),
            );
            // Freed elsewhere: this may be the last use of it.
            return Some(Effect::Discard(document));
        }

        self.saved = None;
        self.error = None;
        let file = file_for(&path);
        let markers = recording.as_ref().and_then(|id| self.markers_of(id));
        let owned = markers
            .as_ref()
            .is_some_and(|one| one.file.as_ref() == Some(&file));
        let list = markers.map_or_else(Vec::new, |markers| markers.list().to_vec());
        if !owned {
            // This file is about to be replaced, so the list of another recording must not come
            // back, also not while saving.
            let others = self.other_markers.iter_mut().map(|(_, markers)| markers);
            for markers in others.chain([&mut self.markers]) {
                markers.file.take_if(|other| *other == file);
            }
        }
        self.saving = recording;
        self.saving_to = (path.clone(), list.clone());
        Some(Effect::Save(document, path, Kept { list, owned }))
    }

    /// Whether the shown trace is a recording that is not in a file of the user's yet.
    pub(crate) fn can_be_saved(&self) -> bool {
        self.shown_recording().is_some()
    }

    /// What a new marker covers.
    fn place_to_mark(&self, moment: Option<Timestamp>) -> Option<TimeRange> {
        let document = self.document.as_ref()?;
        let all = document.trace.range();
        let at = |time: Timestamp| TimeRange {
            start: time.clamp(all.start, all.end),
            end: time.clamp(all.start, all.end),
        };
        if self.live.as_ref().is_some_and(|live| live.follow.is_some()) {
            return Some(at(all.end));
        }
        let zone = self.pinned.and_then(|id| document.zone(id));
        let zone = zone.map(|(_, zone)| TimeRange {
            start: zone.start,
            end: zone.end,
        });
        let frame = self.question.frame.and_then(|frame| document.frame(frame));
        let selected = self
            .question
            .range
            .or(zone)
            .or(frame.map(|frame| frame.range));
        // Pressing the key again somewhere else is about that place.
        let mut markers = self.markers.list().iter();
        let selected = selected.filter(|range| markers.all(|marker| marker.range != *range));
        let middle = || Timestamp(self.view.time_at(self.width / 2.0).max(0.0) as u64);
        Some(selected.unwrap_or_else(|| at(moment.unwrap_or_else(middle))))
    }

    /// Writes the markers next to the trace, if that is in a file.
    fn store_markers(&mut self) -> Option<Effect> {
        let file = self.markers.file.clone()?;
        self.storing += 1;
        Some(Effect::StoreMarkers(file, self.markers.list().to_vec()))
    }

    /// The markers of this recording, also if it is not shown.
    fn markers_of(&mut self, id: &RecordingId) -> Option<&mut Markers> {
        if self.shown_recording().as_ref() == Some(id) {
            return Some(&mut self.markers);
        }
        let mut others = self.other_markers.iter_mut();
        Some(&mut others.find(|(other, _)| other == id)?.1)
    }

    /// The recording has been saved. From now on its markers are kept next to that file.
    fn keep_markers(&mut self, id: &RecordingId) -> Option<Effect> {
        let (path, saved) = mem::take(&mut self.saving_to);
        let file = file_for(&path);
        let markers = self.markers_of(id)?;
        markers.file = Some(file.clone());
        let list = markers.list().to_vec();
        if list == saved {
            return None;
        }
        self.storing += 1;
        Some(Effect::StoreMarkers(file, list))
    }

    /// Remembers the markers of the shown recording and takes those of another trace.
    fn change_markers(&mut self, document: &Document) {
        let mut old = mem::take(&mut self.markers);
        // Coming back must not begin to change a name.
        old.fresh = None;
        if let Some(id) = self.shown_recording() {
            self.other_markers.push((id, old));
        }
        let id = document.recording.as_ref().map(Recording::id);
        let mut others = self.other_markers.iter();
        self.markers = match others.position(|(other, _)| Some(other) == id.as_ref()) {
            Some(position) => self.other_markers.swap_remove(position).1,
            None => match &document.markers {
                Ok(markers) => markers.clone(),
                Err(error) => {
                    self.error = Some(error.clone());
                    Markers::default()
                }
            },
        };
    }

    fn recording_entry(&self, position: usize) -> Option<Box<Entry>> {
        let list = self.recordings.as_ref()?.list.as_ref()?;
        list.get(position).cloned().map(Box::new)
    }

    /// Opens the page anew and asks for its list.
    fn list_recordings(&mut self, delete: Option<Box<Entry>>) -> Effect {
        self.recordings_number += 1;
        self.uncover();
        self.recordings = Some(Recordings::default());
        Effect::ListRecordings {
            number: self.recordings_number,
            delete,
        }
    }

    /// Closes the pages that cover the timeline.
    fn uncover(&mut self) {
        self.book = None;
        self.recordings = None;
    }

    /// The trace, unless another page covers it.
    pub(crate) fn timeline(&self) -> Option<&Arc<Document>> {
        let covered = self.book.is_some() || self.recordings.is_some();
        self.document.as_ref().filter(|_| !covered)
    }

    /// Whether the list of recordings is on its way.
    pub(crate) fn listing(&self) -> bool {
        let page = self.recordings.as_ref();
        page.is_some_and(|page| page.list.is_none())
    }

    fn load(&mut self, source: Source) -> Effect {
        self.request += 1;
        self.uncover();
        self.error = None;
        self.live = None;
        self.loading = Some(source.clone());
        Effect::Load(self.request, source)
    }

    fn show(&mut self, document: Arc<Document>) {
        let range = document.first_view();
        self.change_markers(&document);
        self.limits.update(&document);
        let kept = self.shows_before();
        let mut old = self.document.replace(document);
        if kept {
            // It may have grown since it was kept. Its latest version is worth comparing with.
            old = mem::replace(&mut self.comparison.before, old);
        }
        self.view = View::of(range, self.limits());
        self.scroll = 0.0;
        self.pinned = None;
        // The text stays. An answer that is still on its way is about the old trace.
        self.search.forget_hits();
        self.forget_analysis();
        self.question = Question::default();
        self.reason.forget();
        self.series = None;
        self.find_series();
        let document = self.document.as_ref();
        if let Some(frame) = document.and_then(|document| document.frame_in_focus()) {
            self.series = Some(frame.series);
            self.question.frame = Some(frame);
        }
        self.marking = None;
        // Recording again and looking at the changes at once is what that page is for.
        // The same goes for the limit, which stays.
        self.tab = self.tab.filter(|tab| {
            matches!(
                tab,
                Tab::Changes | Tab::Limit | Tab::Markers | Tab::Programs
            )
        });
        self.comparison.restart();
        self.saved = None;
        self.garbage.extend(old);
    }

    fn update_live(&mut self, number: u64, update: Update) -> Option<Effect> {
        let live = self.live.as_mut().filter(|_| number == self.request);
        let Some(live) = live else {
            // The user has asked for something else since.
            self.garbage
                .extend(update.programs.into_iter().filter_map(|one| one.document));
            return None;
        };
        live.waiting = update.status == Status::Waiting;
        let old = mem::replace(&mut self.programs.list, update.programs);
        if matches!(update.status, Status::Stopped | Status::Failed(_)) {
            // Until now the live view itself has freed old pictures.
            self.garbage
                .extend(old.into_iter().filter_map(|program| program.document));
        }
        live.running = self.programs.is_running();
        // Without a program, or once it has ended, the next one that starts is shown by itself,
        // unless the user is looking at something.
        let undisturbed = self.programs.shown.is_none() || (live.follow.is_some() && !live.running);
        let latest = self.programs.latest().map_or(0, |program| program.id);
        let new = latest > self.programs.seen;
        self.programs.seen = self.programs.seen.max(latest);
        let shown = self.programs.shown.and_then(|id| self.programs.get(id));
        let effect = match shown.and_then(|program| program.document.clone()) {
            _ if new && undisturbed => self.show_program(latest),
            Some(document) if !self.shows(&document) && !self.keeps_old(&document) => {
                self.grow(document)
            }
            _ => None,
        };
        match update.status {
            Status::Waiting | Status::Running => {}
            Status::Stopped => self.live = None,
            Status::Failed(text) => {
                self.live = None;
                self.error = Some(text);
            }
        }
        effect
    }

    /// Shows another program and its newest moment.
    fn show_program(&mut self, id: u32) -> Option<Effect> {
        let program = self.programs.get(id)?;
        let document = Arc::clone(program.document.as_ref()?);
        self.programs.name = program.name.clone();
        self.programs.shown = Some(id);
        self.show(document);
        let live = self.live.as_mut()?;
        live.running = self.programs.is_running();
        live.follow = Some(self.settings.live_seconds * NS_PER_SECOND);
        self.follow();
        Some(Effect::Watch(id))
    }

    fn forget_programs(&mut self) {
        let programs = mem::take(&mut self.programs);
        let documents = programs.list.into_iter().filter_map(|one| one.document);
        self.garbage.extend(documents);
    }

    fn shows(&self, document: &Arc<Document>) -> bool {
        let shown = self.document.as_ref();
        shown.is_some_and(|shown| Arc::ptr_eq(shown, document))
    }

    /// The newest version of the shown recording, if an older one is on the screen.
    pub(crate) fn newest(&self) -> Option<&Arc<Document>> {
        let program = self.programs.get(self.programs.shown?)?;
        program
            .document
            .as_ref()
            .filter(|newest| !self.shows(newest))
    }

    fn show_newest(&mut self) -> Option<Effect> {
        let newest = self.newest().cloned();
        let effect = newest.and_then(|newest| self.grow(newest));
        self.show_end(self.settings.live_seconds * NS_PER_SECOND);
        effect
    }

    /// Whether the user is looking at something that may not be in this newer version any more,
    /// because its older half was forgotten.
    fn keeps_old(&self, newer: &Document) -> bool {
        let follows = self.live.as_ref().is_some_and(|live| live.follow.is_some());
        let shown = self.document.as_ref();
        !follows && shown.is_some_and(|shown| shown.cuts() != newer.cuts())
    }

    /// Replaces the trace by a longer version of itself. Everything the user has chosen stays.
    /// The old version is freed by the live view.
    fn grow(&mut self, document: Arc<Document>) -> Option<Effect> {
        let old = self.document.replace(Arc::clone(&document))?;
        self.limits.update(&document);
        if old.cuts() != document.cuts() {
            // Zones and frames have other positions now.
            self.pinned = None;
            self.question = Question::default();
            self.reason.forget();
            self.search.forget_hits();
            self.forget_analysis();
            // It may have been kept for so long that nobody else has it any more.
            self.garbage.push(old.clone());
        }
        // The list of series is sorted, so a new one can move the others.
        let moved = |frame: FrameRef| {
            let series = document.same_series(&old, frame.series)?;
            Some(FrameRef { series, ..frame })
        };
        let question = Question {
            range: self.question.range,
            frame: self.question.frame.and_then(moved),
            other: self.question.other.and_then(moved),
        };
        let series = self.series;
        self.series = series.and_then(|series| document.same_series(&old, series));
        self.find_series();
        if self.reason.answer == Some(None) {
            // By now there may be enough frames to compare with.
            self.reason.forget();
        }
        self.outdated = true;
        self.search.outdated = !self.search.query().is_empty();
        self.comparison.outdated = true;
        self.follow();
        if old.trace.frame_series.len() != document.trace.frame_series.len() {
            // The answer names frames by their series too.
            self.forget_analysis();
        }
        self.ask(question)
    }

    /// Moves the newest moment to the right edge, if the view follows it.
    fn follow(&mut self) {
        if let Some(span) = self.live.as_ref().and_then(|live| live.follow) {
            self.show_end(span);
        }
    }

    /// Shows the last `span` nanoseconds.
    fn show_end(&mut self, span: f64) {
        if let Some(document) = &self.document {
            let ns_per_px = span / self.width.max(1.0);
            let end = document.trace.end.0 as f64;
            let view = View {
                start_ns: end - self.width * (1.0 - LIVE_GAP) * ns_per_px,
                ns_per_px,
            };
            self.view = view.limited(self.limits());
        }
    }

    fn stop_following(&mut self) {
        if let Some(live) = &mut self.live {
            live.follow = None;
        }
    }

    fn limits(&self) -> Limits {
        let range = self.document.as_ref().map(|doc| doc.trace.range());
        Limits {
            start_ns: range.map_or(0.0, |range| range.start.0 as f64),
            length_ns: range.map_or(0.0, |range| range.duration() as f64),
            width_px: self.width,
        }
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::document::tests::demo;
    use crate::recording::Spool;
    use trace_format::ThreadId;

    fn with_demo() -> State {
        let mut state = State::default();
        assert!(matches!(
            state.apply(Action::LoadDemo),
            Some(Effect::Load(1, Source::Demo))
        ));
        assert_eq!(state.loading, Some(Source::Demo));
        assert!(state.apply(Action::Loaded(1, Ok(demo().into()))).is_none());
        state
    }

    fn act(state: &mut State, action: Action) {
        assert!(state.apply(action).is_none());
    }

    /// An action after which one trace is not needed any more.
    fn act_and_free(state: &mut State, action: Action) {
        act(state, action);
        assert!(matches!(state.next_effect(), Some(Effect::Discard(_))));
    }

    /// An action that shows the program with this id.
    fn act_and_watch(state: &mut State, action: Action, program: u32) {
        let effect = state.apply(action);
        assert!(matches!(effect, Some(Effect::Watch(id)) if id == program));
    }

    const ZONE: ZoneId = ZoneId {
        thread: ThreadId(0),
        index: 3,
    };

    #[test]
    fn a_new_trace_replaces_the_old_one_and_resets_the_window() {
        let mut state = with_demo();
        assert!(state.document.is_some() && state.loading.is_none());
        let first = state.view;
        act(&mut state, Action::Pin(ZONE));
        act(
            &mut state,
            Action::Zoom {
                factor: 3.0,
                x: 5.0,
            },
        );
        assert!(state.apply(Action::Open("a.trace".into())).is_some());
        assert_eq!(state.pinned, Some(ZONE));
        act_and_free(&mut state, Action::Loaded(2, Ok(demo().into())));
        assert_eq!((state.view, state.pinned), (first, None));
    }

    #[test]
    fn an_error_keeps_the_old_trace() {
        let mut state = with_demo();
        assert!(state.apply(Action::Open("a.trace".into())).is_some());
        act(&mut state, Action::Loaded(2, Err("broken".into())));
        assert_eq!(state.error.as_deref(), Some("broken"));
        assert!(state.document.is_some() && state.loading.is_none());
        act(&mut state, Action::CloseError);
        assert_eq!(state.error, None);
    }

    #[test]
    fn outdated_answers_are_ignored() {
        let mut state = State::default();
        assert!(state.apply(Action::Open("old.trace".into())).is_some());
        assert!(state.apply(Action::Open("new.trace".into())).is_some());
        act(&mut state, Action::Loaded(1, Err("too late".into())));
        assert_eq!(state.error, None);
        let effect = state.apply(Action::Loaded(1, Ok(demo().into())));
        assert!(matches!(effect, Some(Effect::Discard(_))));
        assert_eq!(state.loading, Some(Source::File("new.trace".into())));
    }

    #[test]
    fn a_revealed_zone_is_scrolled_into_view() {
        let mut state = with_demo();
        let size = |height| Action::Resize {
            width: 800.0,
            height,
        };
        act(&mut state, size(100.0));
        let audio = ZoneId {
            thread: ThreadId(2),
            index: 1,
        };
        act(&mut state, Action::Reveal(audio));
        assert_eq!(state.pinned, Some(audio));
        let top = state
            .document
            .as_ref()
            .unwrap()
            .top_of(audio, 20.0)
            .unwrap();
        // Two threads with title, frames, three and two lanes, then the title, frames and a lane.
        assert_eq!(top, 106.0 + 70.0 + 58.0);
        assert_eq!(state.scroll, top - 50.0);
        // What is visible already does not move.
        act(&mut state, size(200.0));
        let scroll = state.scroll;
        act(&mut state, Action::Reveal(audio));
        assert_eq!(state.scroll, scroll);
    }

    #[test]
    fn an_analysis_is_made_once_and_only_while_it_is_shown() {
        let mut state = with_demo();
        let frame = |index| Some(FrameRef { series: 0, index });
        act(&mut state, Action::SelectFrame(frame(3)));
        let shown = state.document.as_ref().unwrap().frame(frame(3).unwrap());
        assert!((state.view.x_of(shown.unwrap().range.start) - 45.45).abs() < 0.1);

        let answer = |effect: Option<Effect>| {
            let Some(Effect::Analyse(number, document, question)) = effect else {
                panic!("no analysis")
            };
            Action::Analysed(number, Analysis::new(&document, question).into())
        };
        let old = answer(state.apply(Action::OpenTab(Some(Tab::Top))));
        // Another page does not start the same work again.
        act(&mut state, Action::OpenTab(Some(Tab::Flame)));
        let new = answer(state.apply(Action::CompareWith(frame(4))));
        act(&mut state, old);
        assert!(state.analysing());
        act(&mut state, new);
        assert!(!state.analysis.as_ref().unwrap().differences.is_empty());

        act(&mut state, Action::FocusFlame(Some(1)));
        act(&mut state, Action::OpenTab(Some(Tab::Flame)));
        act(&mut state, Action::SelectFrame(frame(3)));
        assert_eq!(state.flame_focus, Some(1));
        let new = answer(state.apply(Action::SelectFrame(None)));
        assert_eq!(state.flame_focus, None);
        act(&mut state, new);
        act(&mut state, Action::FocusFlame(Some(1)));
        act(&mut state, Action::OpenTab(None));
        assert!(!state.analysing());
        // The trace may grow before the panel is open again, so the bar is not kept.
        act(&mut state, Action::CompareWith(frame(5)));
        assert_eq!(state.flame_focus, None);

        assert!(state.apply(Action::LoadDemo).is_some());
        act_and_free(&mut state, Action::Loaded(2, Ok(demo().into())));
        assert_eq!(state.question, Question::default());
    }

    /// Carries out the search that is due.
    fn found(state: &mut State) -> Action {
        let Some(Effect::Search(number, document, query)) = state.next_effect() else {
            panic!("no search")
        };
        Action::Found(number, Hits::new(&document.trace, &query).into())
    }

    #[test]
    fn a_search_waits_for_the_one_before_and_remembers_the_jump() {
        let mut state = with_demo();
        act(&mut state, Action::Search("Sha".into()));
        let first = found(&mut state);
        act(&mut state, Action::Search(" Shadows ".into()));
        act(&mut state, Action::Jump(Direction::Next));
        assert!(state.next_effect().is_none());
        act(&mut state, first);
        assert!(state.searching());
        assert_eq!(state.pinned, None);
        let second = found(&mut state);
        act(&mut state, second);
        assert!(!state.searching());
        let document = state.document.as_ref().unwrap();
        let (_, zone) = document.zone(state.pinned.unwrap()).unwrap();
        assert_eq!(document.label(zone.name).text, "Shadows");

        act(&mut state, Action::Search("Sha".into()));
        let late = found(&mut state);
        act(&mut state, Action::Search(String::new()));
        act(&mut state, late);
        assert!(state.search.hits.is_none() && state.next_effect().is_none());
    }

    #[test]
    fn another_trace_is_searched_for_the_same_text() {
        let mut state = with_demo();
        act(&mut state, Action::Search("Shadows".into()));
        let old = found(&mut state);
        assert!(state.apply(Action::LoadDemo).is_some());
        act_and_free(&mut state, Action::Loaded(2, Ok(demo().into())));
        let new = found(&mut state);
        act(&mut state, old);
        assert!(state.searching());
        act(&mut state, new);
        assert!(state.search.answer().is_some());
    }

    #[test]
    fn a_jump_makes_the_hit_large_enough_and_keeps_a_good_zoom() {
        let mut state = with_demo();
        act(&mut state, Action::Search("Shadows".into()));
        let hits = found(&mut state);
        act(&mut state, hits);
        let width = |state: &State| {
            let document = state.document.as_ref().unwrap();
            let (_, zone) = document.zone(state.pinned.unwrap()).unwrap();
            let (left, right) = (state.view.x_of(zone.start), state.view.x_of(zone.end));
            assert!(left >= -0.5 && right <= state.width + 0.5, "{left} {right}");
            right - left
        };
        act(&mut state, Action::ShowAll);
        act(&mut state, Action::Jump(Direction::Next));
        assert!((width(&state) - MIN_HIT).abs() < 0.5);
        let zoom = state.view.ns_per_px;
        act(
            &mut state,
            Action::Zoom {
                factor: 3.0,
                x: 0.0,
            },
        );
        act(&mut state, Action::Jump(Direction::Next));
        assert!((state.view.ns_per_px - zoom / 3.0).abs() < 1e-6 * zoom);
        act(
            &mut state,
            Action::Zoom {
                factor: 1e4,
                x: 0.0,
            },
        );
        act(&mut state, Action::Jump(Direction::Previous));
        assert!((width(&state) - state.width * MAX_HIT).abs() < 0.5);
    }

    fn program(id: u32, name: &str, document: Document, connected: bool) -> Program {
        Program {
            id,
            name: name.to_owned(),
            title: name.to_owned(),
            connected,
            frames: Vec::new(),
            dropped: 0,
            document: Some(Arc::new(document)),
        }
    }

    pub(crate) fn update(recording: u32, document: Document, status: Status) -> Update {
        Update {
            programs: vec![program(
                recording,
                "Game",
                document,
                status == Status::Running,
            )],
            status,
        }
    }

    /// A live view that shows the first recording.
    pub(crate) fn with_live() -> State {
        let mut state = State::default();
        assert!(matches!(
            state.apply(Action::StartLive),
            Some(Effect::StartLive(1))
        ));
        let news = update(1, growing(1_000, false), Status::Running);
        act_and_watch(&mut state, Action::LiveUpdate(1, news), 1);
        state
    }

    /// Frames of 10 ms, a zone in each, and maybe a second series that is sorted to the front.
    pub(crate) fn growing(frames: u64, more: bool) -> Document {
        named("Tick", frames, more)
    }

    /// The same with this name for the frames.
    pub(crate) fn named(name: &str, frames: u64, more: bool) -> Document {
        use trace_format::{Chunk, Event, EventBlock, EventKind, StringDef, StringId};
        let mut builder = trace_core::TraceBuilder::default();
        let names = [(1, name), (2, "Audio")].map(|(id, text)| StringDef {
            id: StringId(id),
            text: text.to_owned(),
            color: None,
        });
        builder.add(Chunk::Strings(names.into())).unwrap();
        let name = StringId(1);
        let mut events = Vec::new();
        for frame in 0..=frames {
            let start = frame * 10_000_000;
            events.push((start, EventKind::FrameMark { name }));
            events.push((start, EventKind::ZoneBegin { name }));
            events.push((start + 1_000, EventKind::ZoneEnd));
        }
        if more {
            let name = StringId(2);
            let end = frames * 10_000_000 + 2_000;
            events.push((end, EventKind::FrameMark { name }));
        }
        let events = events.into_iter().map(|(time, kind)| Event {
            time: Timestamp(time),
            kind,
        });
        let block = EventBlock {
            thread: ThreadId(0),
            dropped: 0,
            events: events.collect(),
        };
        builder.add(Chunk::Events(block)).unwrap();
        Document::new("Live".to_owned(), builder.snapshot())
    }

    #[test]
    fn a_growing_trace_is_searched_again_and_the_old_hits_stay_usable() {
        let mut state = with_live();
        act(&mut state, Action::Search("tick".into()));
        let hits = found(&mut state);
        act(&mut state, hits);
        let count = |state: &State| state.search.answer().unwrap().count();
        assert_eq!(count(&state), 1_001);
        let news = update(1, growing(2_000, false), Status::Running);
        act(&mut state, Action::LiveUpdate(1, news));

        let zone = |index| ZoneId {
            thread: ThreadId(0),
            index,
        };
        act(&mut state, Action::Pin(zone(999)));
        act(&mut state, Action::Jump(Direction::Next));
        assert_eq!(state.pinned, Some(zone(1_000)));
        // Begun after the search, so it is not a hit yet.
        act(&mut state, Action::Pin(zone(1_500)));
        act(&mut state, Action::Jump(Direction::Previous));
        assert_eq!(state.pinned, Some(zone(1_000)));

        let hits = found(&mut state);
        act(&mut state, hits);
        assert_eq!(count(&state), 2_001);
    }

    #[test]
    fn a_jump_to_a_very_short_zone_shows_it_in_the_middle() {
        use trace_format::{Chunk, Event, EventBlock, EventKind, StringId};
        let mut builder = trace_core::TraceBuilder::default();
        let name = StringId(1);
        let events = [
            (0, EventKind::ZoneBegin { name }),
            (1, EventKind::ZoneEnd),
            (5_000, EventKind::ZoneBegin { name }),
            (5_001, EventKind::ZoneEnd),
            (10_000, EventKind::FrameMark { name }),
        ];
        let events = events.map(|(time, kind)| Event {
            time: Timestamp(time),
            kind,
        });
        let block = EventBlock {
            thread: ThreadId(0),
            dropped: 0,
            events: events.into(),
        };
        builder.add(Chunk::Events(block)).unwrap();
        let document = Document::new("Test".to_owned(), builder.snapshot());
        let mut state = State::default();
        assert!(state.apply(Action::LoadDemo).is_some());
        act(&mut state, Action::Loaded(1, Ok(document.into())));
        act(&mut state, Action::Search("unknown".into()));
        let hits = found(&mut state);
        act(&mut state, hits);
        act(&mut state, Action::Jump(Direction::Previous));
        let middle = state.view.x_of(Timestamp(5_000));
        assert!((middle - state.width / 2.0).abs() < 10.0, "{middle}");
    }

    /// Carries out the comparison that is due.
    fn compared(state: &mut State) -> Action {
        let Some(Effect::Compare(number, before, after)) = state.next_effect() else {
            panic!("no comparison")
        };
        Action::Compared(number, Changes::new(&before.trace, &after.trace).into())
    }

    #[test]
    fn the_shown_recording_is_compared_with_the_kept_one() {
        let mut state = with_demo();
        act(&mut state, Action::OpenTab(Some(Tab::Changes)));
        assert!(state.next_effect().is_none());
        act(&mut state, Action::KeepAsBefore);
        // Comparing a recording with itself says nothing.
        assert!(state.shows_before() && state.next_effect().is_none());

        assert!(state.apply(Action::LoadDemo).is_some());
        act_and_free(&mut state, Action::Loaded(2, Ok(demo().into())));
        assert_eq!(state.tab, Some(Tab::Changes));
        let old = compared(&mut state);
        // Another recording arrives before the answer.
        assert!(state.apply(Action::LoadDemo).is_some());
        act_and_free(&mut state, Action::Loaded(3, Ok(demo().into())));
        let new = compared(&mut state);
        act(&mut state, old);
        assert!(state.comparison.changes.is_none());
        act(&mut state, new);
        assert!(state.comparison.changes.is_some());
        assert_eq!(state.comparison.work, Work::Nothing);

        assert!(state.apply(Action::ForgetBefore).is_some());
        assert!(state.comparison.changes.is_none() && state.next_effect().is_none());
    }

    #[test]
    fn markers_belong_to_their_program_and_begin_now_while_it_runs() {
        use crate::recording::tests::recorded;
        let names = |state: &State| -> Vec<String> {
            let list = state.markers.list().iter();
            list.map(|marker| marker.name.clone()).collect()
        };
        let mut state = with_live();
        act(&mut state, Action::OpenTab(Some(Tab::Programs)));
        let programs = vec![
            program(1, "Game", recorded(10), true),
            program(2, "Synth", recorded(20), true),
        ];
        let status = Status::Running;
        act(
            &mut state,
            Action::LiveUpdate(1, Update { status, programs }),
        );
        // The view follows: the marker is at the newest moment and does not open its page.
        act(&mut state, Action::AddMarker(Some(Timestamp(3))));
        let end = state.document.as_ref().unwrap().trace.end;
        assert_eq!(state.markers.list()[0].range.start, end);
        assert_eq!(state.tab, Some(Tab::Programs));
        act(&mut state, Action::RenameMarker(0, "Game\n!".to_owned()));

        act_and_watch(&mut state, Action::ShowProgram(2), 2);
        assert!(names(&state).is_empty());
        state.stop_following();
        act(&mut state, Action::AddMarker(Some(Timestamp(3))));
        assert_eq!(state.markers.list()[0].range.start, Timestamp(3));
        assert_eq!(state.tab, Some(Tab::Markers));

        // The one that is saved gets its own markers, whatever is shown by then.
        let synth = Arc::clone(state.document.as_ref().unwrap());
        act_and_watch(&mut state, Action::ShowProgram(1), 1);
        assert_eq!(names(&state), ["Game !"]);
        let effect = state.apply(Action::SaveTo(synth, "synth.trace".into()));
        let Some(Effect::Save(_, _, kept)) = effect else {
            panic!("not saving")
        };
        assert!(kept.list[0].name == "Marker 1" && !kept.owned);
        act(&mut state, Action::Saved(Ok("synth.trace".into())));
        assert_eq!(state.markers.file, None);
        act_and_watch(&mut state, Action::ShowProgram(2), 2);
        assert_eq!(state.markers.file, Some("synth.markers.csv".into()));
        let effect = state.apply(Action::DeleteMarker(0));
        let Some(Effect::StoreMarkers(file, list)) = effect else {
            panic!("not kept")
        };
        assert_eq!((file, list.len()), ("synth.markers.csv".into(), 0));

        // Another recording replaces that file. From then on it is not the file of this one.
        act_and_watch(&mut state, Action::ShowProgram(1), 1);
        let Some(Effect::Save(..)) = state.apply(Action::Save("synth.trace".into())) else {
            panic!("not saving")
        };
        // Not even while that is going on.
        act_and_watch(&mut state, Action::ShowProgram(2), 2);
        act(&mut state, Action::AddMarker(None));
        act_and_watch(&mut state, Action::ShowProgram(1), 1);
        act(&mut state, Action::Saved(Ok("synth.trace".into())));
        assert_eq!(state.markers.file, Some("synth.markers.csv".into()));
        let again = state.apply(Action::Save("synth.trace".into()));
        assert!(matches!(
            again,
            Some(Effect::Save(_, _, Kept { owned: true, .. }))
        ));
        act(&mut state, Action::Saved(Ok("synth.trace".into())));
        act_and_watch(&mut state, Action::ShowProgram(2), 2);
        assert_eq!(
            (state.markers.file.as_ref(), state.markers.fresh),
            (None, None)
        );
    }

    #[test]
    fn a_file_to_compare_with_does_not_replace_what_is_shown() {
        let mut state = with_demo();
        act(&mut state, Action::OpenTab(Some(Tab::Changes)));
        let open = |state: &mut State| match state.apply(Action::OpenBefore("a.trace".into())) {
            Some(Effect::LoadBefore(number, _)) => number,
            effect => panic!("{effect:?}"),
        };
        let first = open(&mut state);
        let second = open(&mut state);
        let effect = state.apply(Action::BeforeLoaded(first, Ok(demo().into())));
        assert!(matches!(effect, Some(Effect::Discard(_))));
        assert_eq!(state.comparison.work, Work::Loading);
        let shown = Arc::clone(state.document.as_ref().unwrap());
        act(&mut state, Action::BeforeLoaded(second, Ok(demo().into())));
        assert!(Arc::ptr_eq(&shown, state.document.as_ref().unwrap()));
        let answer = compared(&mut state);
        act(&mut state, answer);

        // An error keeps the old one.
        let third = open(&mut state);
        act(
            &mut state,
            Action::BeforeLoaded(third, Err("broken".into())),
        );
        assert_eq!(state.error.as_deref(), Some("broken"));
        assert!(state.comparison.changes.is_some());
    }

    #[test]
    fn marked_time_stays_within_the_trace_and_nothing_marks_nothing() {
        let mut state = with_live();
        let end = state.document.as_ref().unwrap().trace.end;
        act(
            &mut state,
            Action::Mark(Timestamp(5_000), Timestamp(u64::MAX)),
        );
        assert_eq!(state.live.as_ref().unwrap().follow, None);
        // Not analysed before the button is released.
        act(&mut state, Action::OpenTab(None));
        assert_eq!(state.question.range, None);
        act(&mut state, Action::SelectMarked);
        let range = TimeRange {
            start: Timestamp(5_000),
            end,
        };
        assert_eq!((state.question.range, state.marking), (Some(range), None));
        // It stays while the recording grows.
        let news = update(1, growing(2_000, true), Status::Running);
        act(&mut state, Action::LiveUpdate(1, news));
        assert_eq!(state.question.range, Some(range));

        act(&mut state, Action::Mark(Timestamp(7_000), Timestamp(7_000)));
        act(&mut state, Action::SelectMarked);
        assert_eq!((state.question.range, state.marking), (Some(range), None));
    }

    #[test]
    fn a_limit_grows_with_the_recording_and_stays_for_the_next_one() {
        let mut state = with_live();
        let count = |state: &State, series| state.limits.too_long(series).len();
        act(&mut state, Action::SetLimit(0, Some(9_999_999)));
        assert_eq!(count(&state, 0), 1_000);
        // Another series is now the first one.
        let news = update(1, growing(1_500, true), Status::Running);
        act(&mut state, Action::LiveUpdate(1, news));
        assert_eq!([0, 1].map(|series| count(&state, series)), [0, 1_500]);
        let news = update(2, growing(20, false), Status::Running);
        act_and_watch(&mut state, Action::LiveUpdate(1, news), 2);
        assert_eq!(count(&state, 0), 20);
        // Exactly the limit is not too long.
        act(&mut state, Action::SetLimit(0, Some(10_000_000)));
        assert_eq!(count(&state, 0), 0);
    }

    #[test]
    fn a_limit_is_for_one_program() {
        let mut state = with_live();
        let of_program = |state: &mut State, name: &str| {
            let mut document = growing(20, false);
            document.trace.program = Some(trace_format::Program {
                name: name.to_owned(),
                build: "7".to_owned(),
            });
            let news = update(1, document, Status::Running);
            act(state, Action::LiveUpdate(1, news));
            state.limits.of(state.document.as_ref().unwrap(), 0)
        };
        // An older version has kept one for all programs.
        act(&mut state, Action::SetLimit(0, Some(3)));
        assert_eq!(of_program(&mut state, "Game"), Some(3));
        act(&mut state, Action::SetLimit(0, Some(5)));
        assert_eq!(of_program(&mut state, "Sound"), Some(3));
        assert_eq!(of_program(&mut state, " Game "), Some(5));
        let shown = state.document.as_ref().unwrap();
        assert!(state.limits.is_everywhere(shown, 0));
        // Removing one must not bring back the other.
        act(&mut state, Action::SetLimit(0, None));
        assert_eq!(of_program(&mut state, "Game"), None);
        assert!(state.limits.all().is_empty());
    }

    #[test]
    fn what_the_user_looks_at_stays_when_the_live_view_forgets_its_beginning() {
        let mut state = with_live();
        let cut = |frames, cuts| {
            let mut document = growing(frames, false);
            let mut spool = Spool::new();
            (0..cuts).for_each(|_| drop(spool.forget_before(0)));
            document.recording = spool.snapshot();
            update(1, document, Status::Running)
        };
        let end = |state: &State| state.document.as_ref().unwrap().trace.end.0 / 10_000_000;
        act(&mut state, Action::LiveUpdate(1, cut(1_100, 0)));
        act(&mut state, Action::Pin(ZONE));
        act(&mut state, Action::Move { dx: 50.0, dy: 0.0 });
        act(&mut state, Action::LiveUpdate(1, cut(1_200, 0)));
        assert_eq!((end(&state), state.pinned), (1_200, Some(ZONE)));
        for frames in [1_300, 1_400] {
            act(&mut state, Action::LiveUpdate(1, cut(frames, 1)));
            assert_eq!((end(&state), state.pinned), (1_200, Some(ZONE)));
        }
        act(&mut state, Action::Follow);
        assert_eq!((end(&state), state.pinned), (1_400, None));
        // It goes on by itself while the user only watches.
        act(&mut state, Action::LiveUpdate(1, cut(1_500, 2)));
        assert_eq!(end(&state), 1_500);
    }

    #[test]
    fn the_end_of_a_program_can_be_reached_after_the_beginning_was_forgotten() {
        for status in [Status::Running, Status::Stopped] {
            let mut state = with_live();
            let stopped = matches!(status, Status::Stopped);
            act(&mut state, Action::Move { dx: 50.0, dy: 0.0 });
            let mut document = growing(1_500, false);
            let mut spool = Spool::new();
            drop(spool.forget_before(0));
            document.recording = spool.snapshot();
            let mut last = update(1, document, status);
            last.programs[0].connected = false;
            // Another one with the same name goes on.
            let mut other = update(2, growing(10, false), Status::Running);
            other.programs[0].name = last.programs[0].name.clone();
            last.programs.append(&mut other.programs);
            act(&mut state, Action::LiveUpdate(1, last));
            assert_eq!(state.live.is_none(), stopped);
            let old = state.document.clone().unwrap();
            assert!(state.newest().is_some());
            act(&mut state, Action::ShowNewest);
            let end = state.document.as_ref().unwrap().trace.end;
            assert!(end > old.trace.end && state.newest().is_none());
            assert!(state.view.time_at(state.width) >= end.0 as f64);
            assert!(state.live.as_ref().is_none_or(|live| live.follow.is_none()));
        }
    }

    #[test]
    fn the_live_view_shows_the_chosen_time() {
        let mut state = with_live();
        let seconds = |state: &State| state.view.ns_per_px * state.width / 1e9;
        act(
            &mut state,
            Action::LiveUpdate(1, update(1, growing(1_000, false), Status::Running)),
        );
        assert!((seconds(&state) - 1.0).abs() < 1e-9);
        let two = Settings {
            live_seconds: 2.0,
            ..Settings::default()
        };
        act(&mut state, Action::Set(two.clone()));
        assert!((seconds(&state) - 2.0).abs() < 1e-9);
        // What the user looks at stays, and "Follow" uses the new time.
        act(&mut state, Action::Move { dx: 50.0, dy: 0.0 });
        let view = state.view;
        act(&mut state, Action::Set(Settings::default()));
        assert_eq!(state.view, view);
        act(&mut state, Action::Follow);
        assert!((seconds(&state) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn higher_bars_leave_the_same_place_at_the_top() {
        let mut state = with_demo();
        act(
            &mut state,
            Action::Resize {
                width: 1000.0,
                height: 60.0,
            },
        );
        let document = Arc::clone(state.document.as_ref().unwrap());
        // A title, a bar in the middle of a thread, and a curve below all threads.
        let audio = |lane| document.rows_between(0.0, 1e9, lane)[2].top(lane);
        let curve = |lane| document.rows_between(0.0, 1e9, lane)[3].top(lane);
        for place in [
            &(|lane| audio(lane) + 5.0) as &dyn Fn(f64) -> f64,
            &(|lane| document.top_of(ZONE, lane).unwrap() + lane / 2.0),
            &(|lane| curve(lane) + 30.0),
        ] {
            state.scroll = place(20.0);
            for bar_height in [40.0, 10.0, 20.0] {
                let new = Settings {
                    bar_height,
                    ..Settings::default()
                };
                act(&mut state, Action::Set(new));
                assert!((state.scroll - place(bar_height)).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn many_changes_are_written_one_file_at_a_time() {
        let mut state = State::default();
        let height = |page_height| {
            Action::Set(Settings {
                page_height,
                ..Settings::default()
            })
        };
        act(&mut state, height(200.0));
        assert!(matches!(
            state.next_effect(),
            Some(Effect::StoreSettings(_))
        ));
        act(&mut state, height(210.0));
        act(&mut state, height(220.0));
        assert!(state.next_effect().is_none());
        act(&mut state, Action::SettingsStored(Ok(())));
        let Some(Effect::StoreSettings(kept)) = state.next_effect() else {
            panic!("the last change is lost")
        };
        assert_eq!(kept.map(|one| one.settings.page_height), [200.0, 220.0]);
        act(&mut state, Action::SettingsStored(Err("full".into())));
        assert!(state.error.is_some() && state.next_effect().is_none());
        act(&mut state, height(230.0));
        let Some(Effect::StoreSettings(kept)) = state.next_effect() else {
            panic!("it is not tried again")
        };
        assert_eq!(kept.map(|one| one.settings.page_height), [200.0, 230.0]);
        act(&mut state, Action::SettingsStored(Ok(())));
        // Nothing changes, so nothing is written.
        act(&mut state, height(230.0));
        assert!(state.next_effect().is_none());
    }

    #[test]
    fn the_limit_page_stays_with_its_series() {
        let mut state = with_live();
        act(&mut state, Action::OpenTab(Some(Tab::Limit)));
        let name = |state: &State| {
            let document = state.document.as_ref().unwrap();
            let name = document.series_name(state.shown_series());
            name.unwrap().to_owned()
        };
        assert_eq!(name(&state), "Tick");
        // One that is sorted before it appears.
        let news = update(1, growing(1_500, true), Status::Running);
        act(&mut state, Action::LiveUpdate(1, news));
        assert_eq!((state.series, name(&state).as_str()), (Some(1), "Tick"));

        // Chosen, but not yet complete in the next recording.
        act(&mut state, Action::SetLimit(0, Some(5)));
        assert_eq!(name(&state), "Audio");
        let news = update(2, growing(20, true), Status::Running);
        act_and_watch(&mut state, Action::LiveUpdate(1, news), 2);
        assert_eq!((state.tab, state.series), (Some(Tab::Limit), None));
        assert_eq!(name(&state), "Tick");
    }

    #[test]
    fn a_failed_file_does_not_lose_the_comparison_that_was_running() {
        let mut state = with_demo();
        act(&mut state, Action::OpenTab(Some(Tab::Changes)));
        let open = |state: &mut State| match state.apply(Action::OpenBefore("a.trace".into())) {
            Some(Effect::LoadBefore(number, _)) => number,
            effect => panic!("{effect:?}"),
        };
        let number = open(&mut state);
        act(&mut state, Action::BeforeLoaded(number, Ok(demo().into())));
        let late = compared(&mut state);
        let number = open(&mut state);
        act(&mut state, late);
        act(
            &mut state,
            Action::BeforeLoaded(number, Err("broken".into())),
        );
        let answer = compared(&mut state);
        act(&mut state, answer);
        assert!(state.comparison.changes.is_some() && state.next_effect().is_none());
    }

    #[test]
    fn a_live_recording_is_kept_until_its_end() {
        let mut state = State::default();
        assert!(state.apply(Action::StartLive).is_some());
        let spool = [Spool::new(), Spool::new()];
        let news = |recording: usize, frames| {
            let mut document = growing(frames, false);
            document.recording = spool[recording].snapshot();
            let news = update(recording as u32 + 1, document, Status::Running);
            Action::LiveUpdate(1, news)
        };
        act_and_watch(&mut state, news(0, 10), 1);
        act(&mut state, Action::KeepAsBefore);
        act(&mut state, news(0, 500));
        assert!(state.shows_before());
        act(&mut state, Action::Follow);
        let mut last = news(0, 500);
        if let Action::LiveUpdate(_, update) = &mut last {
            update.programs[0].connected = false;
        }
        act(&mut state, last);
        act_and_watch(&mut state, news(1, 5), 2);
        assert!(!state.shows_before());
        let zones = |document: &Option<Arc<Document>>| document.as_ref().unwrap().zones;
        assert_eq!(zones(&state.comparison.before), 501);
        assert_eq!(zones(&state.document), 6);
    }

    #[test]
    fn a_growing_recording_is_compared_again_while_the_page_is_open() {
        let mut state = with_live();
        act(&mut state, Action::OpenTab(Some(Tab::Changes)));
        let number = match state.apply(Action::OpenBefore("a.trace".into())) {
            Some(Effect::LoadBefore(number, _)) => number,
            effect => panic!("{effect:?}"),
        };
        act(&mut state, Action::BeforeLoaded(number, Ok(demo().into())));
        let first = compared(&mut state);
        let grow = |state: &mut State, frames| {
            let news = update(1, growing(frames, false), Status::Running);
            act(state, Action::LiveUpdate(1, news));
        };
        grow(&mut state, 2_000);
        // One at a time.
        assert!(state.next_effect().is_none());
        act(&mut state, first);
        let second = compared(&mut state);
        act(&mut state, second);
        act(&mut state, Action::OpenTab(None));
        grow(&mut state, 3_000);
        assert!(state.next_effect().is_none());
        act(&mut state, Action::OpenTab(Some(Tab::Changes)));
        assert!(state.next_effect().is_some());
    }

    fn end_x(state: &State) -> f64 {
        state.view.x_of(state.document.as_ref().unwrap().trace.end)
    }

    #[test]
    fn the_live_view_follows_until_the_user_looks_elsewhere() {
        let mut state = with_live();
        let grow = |state: &mut State, frames| {
            let news = update(1, growing(frames, false), Status::Running);
            act(state, Action::LiveUpdate(1, news));
        };
        assert!(state.live.as_ref().unwrap().running);
        assert!((end_x(&state) - 980.0).abs() < 0.1);
        assert!((state.view.ns_per_px - 1e6).abs() < 1.0);

        // Zooming keeps following, with the new zoom.
        act(
            &mut state,
            Action::Zoom {
                factor: 2.0,
                x: 0.0,
            },
        );
        grow(&mut state, 2_000);
        assert!((end_x(&state) - 980.0).abs() < 0.1);
        assert!((state.view.ns_per_px - 5e5).abs() < 1.0);

        // A wider window shows the same stretch of time.
        for (width, right) in [(2_000.0, 1_960.0), (1_000.0, 980.0)] {
            let height = 600.0;
            act(&mut state, Action::Resize { width, height });
            assert!((end_x(&state) - right).abs() < 0.1);
        }

        act(&mut state, Action::Move { dx: 100.0, dy: 0.0 });
        let view = state.view;
        grow(&mut state, 3_000);
        assert_eq!(state.view, view);
        act(&mut state, Action::Follow);
        assert!((end_x(&state) - 980.0).abs() < 0.1);

        act(&mut state, Action::Pin(ZONE));
        let view = state.view;
        grow(&mut state, 4_000);
        assert_eq!((state.view, state.pinned), (view, Some(ZONE)));
    }

    #[test]
    fn a_selected_frame_and_its_analysis_survive_growing() {
        let mut state = with_live();
        let frame = |series| Some(FrameRef { series, index: 7 });
        act(&mut state, Action::SelectFrame(frame(0)));
        let answer = |effect: Option<Effect>| {
            let Some(Effect::Analyse(number, document, question)) = effect else {
                panic!("no analysis")
            };
            Action::Analysed(number, Analysis::new(&document, question).into())
        };
        let first = answer(state.apply(Action::OpenTab(Some(Tab::Flame))));
        // While one answer is on its way, no second one is asked for.
        let news =
            |frames, more| Action::LiveUpdate(1, update(1, growing(frames, more), Status::Running));
        act(&mut state, news(1_100, false));
        let second = answer(state.apply(first));
        assert!(!state.analysing());
        act(&mut state, second);

        // An enlarged bar stays; afterwards the answer is brought up to date.
        // Also if an answer was on its way when the user clicked it.
        let late = answer(state.apply(news(1_150, false)));
        let shown = |state: &State| state.analysis.as_ref().unwrap().self_time;
        let before = shown(&state);
        act(&mut state, Action::FocusFlame(Some(0)));
        act(&mut state, late);
        act(&mut state, news(1_200, false));
        assert_eq!((state.flame_focus, shown(&state)), (Some(0), before));
        let third = answer(state.apply(Action::FocusFlame(None)));
        act(&mut state, third);

        // "Audio" is sorted before "Tick" and moves it.
        assert!(state.apply(news(1_300, true)).is_some());
        assert_eq!(state.question.frame, frame(1));
        assert!(state.analysing());
    }

    #[test]
    fn a_new_recording_replaces_the_old_one_and_a_failure_ends_the_live_view() {
        let mut state = with_live();
        let news = |number| {
            let news = update(number, growing(1_000, false), Status::Waiting);
            Action::LiveUpdate(1, news)
        };
        act_and_watch(&mut state, news(2), 2);
        assert!(matches!(state.next_effect(), Some(Effect::Discard(_))));
        // Something the user looks at stays until they want to see the new recording.
        act(&mut state, Action::Pin(ZONE));
        act(&mut state, news(3));
        assert_eq!(state.pinned, Some(ZONE));
        assert!(state.programs.newer().is_some());
        act_and_watch(&mut state, Action::Follow, 3);
        assert_eq!(state.pinned, None);
        assert!((end_x(&state) - 980.0).abs() < 0.1);
        let live = state.live.as_ref().unwrap();
        assert!(!live.running && live.follow.is_some());

        let failed = Update {
            status: Status::Failed("full".to_owned()),
            programs: Vec::new(),
        };
        act(&mut state, Action::LiveUpdate(1, failed));
        assert!(state.live.is_none() && state.document.is_some());
        assert_eq!(state.error.as_deref(), Some("full"));
    }

    /// Three programs with 10, 20 and 30 frames. The first one says whether it is connected.
    fn three(first: bool) -> Action {
        let programs = vec![
            program(1, "Game", growing(10, false), first),
            program(2, "Synth", growing(20, false), true),
            program(3, "Game", growing(30, false), true),
        ];
        let status = Status::Running;
        Action::LiveUpdate(1, Update { status, programs })
    }

    #[test]
    fn programs_that_run_at_the_same_time_are_shown_one_by_one() {
        let zones = |state: &State| state.document.as_ref().unwrap().zones;
        let mut state = with_live();
        act(&mut state, Action::OpenTab(Some(Tab::Programs)));
        // Others that connect do not take over, also not once this one has ended.
        act(&mut state, three(true));
        assert_eq!((state.programs.shown, zones(&state)), (Some(1), 11));
        act(&mut state, three(false));
        assert_eq!(state.programs.shown, Some(1));
        assert!(!state.live.as_ref().unwrap().running);

        act(&mut state, Action::Pin(ZONE));
        act_and_watch(&mut state, Action::ShowProgram(2), 2);
        assert_eq!((state.programs.shown, zones(&state)), (Some(2), 21));
        let live = state.live.as_ref().unwrap();
        assert!(live.running && live.follow.is_some() && state.pinned.is_none());
        assert_eq!(state.tab, Some(Tab::Programs));
        act(&mut state, Action::ShowProgram(9));
        assert_eq!(state.programs.shown, Some(2));

        // All stay after the end, until something else is opened.
        let Action::LiveUpdate(_, mut last) = three(false) else {
            panic!("no update")
        };
        last.status = Status::Stopped;
        while state.next_effect().is_some() {}
        act(&mut state, Action::LiveUpdate(1, last));
        // The pictures from before are not freed by the window.
        let freed = std::iter::from_fn(|| state.next_effect()).count();
        assert_eq!(freed, 3);
        act(&mut state, Action::ShowProgram(3));
        assert!(state.live.is_none() && zones(&state) == 31);
        while state.next_effect().is_some() {}
        assert!(state.apply(Action::LoadDemo).is_some());
        act(&mut state, Action::Loaded(2, Ok(demo().into())));
        assert!(state.programs.list.is_empty() && state.programs.shown.is_none());
        let freed = std::iter::from_fn(|| state.next_effect()).count();
        assert_eq!(freed, 4);
    }

    #[test]
    fn loading_and_stopping_end_the_live_view() {
        let mut state = with_live();
        assert!(matches!(
            state.apply(Action::StopLive),
            Some(Effect::StopLive)
        ));
        // The last data still arrive.
        assert!(state.live.as_ref().unwrap().stopping);
        let last = update(1, growing(1_500, false), Status::Stopped);
        act(&mut state, Action::LiveUpdate(1, last));
        assert!(state.live.is_none());
        let end = state.document.as_ref().unwrap().trace.end;
        assert_eq!(end, Timestamp(15_000_001_000));
        let mut state = with_live();
        assert!(state.apply(Action::LoadDemo).is_some());
        assert!(state.live.is_none());
        // News that were on their way are ignored.
        let news = update(1, growing(5, false), Status::Running);
        act_and_free(&mut state, Action::LiveUpdate(1, news));
        assert_eq!(state.loading, Some(Source::Demo));
    }

    #[test]
    fn saving_takes_the_shown_recording_one_at_a_time() {
        let mut state = State::default();
        assert!(state.apply(Action::StartLive).is_some());
        let news = |number| {
            let mut document = growing(10, false);
            document.recording = Spool::new().snapshot();
            Action::LiveUpdate(1, update(number, document, Status::Running))
        };
        act_and_watch(&mut state, news(1), 1);
        // A newer recording waits, because the user looks at something.
        act(&mut state, Action::Pin(ZONE));
        act(&mut state, news(2));
        let shown = Arc::clone(state.document.as_ref().unwrap());
        let Some(Effect::PickSave(picked)) = state.apply(Action::PickSave) else {
            panic!("no dialog")
        };
        assert!(Arc::ptr_eq(&picked, &shown));

        // It arrives while the dialog is open, and the old one is still saved.
        act_and_watch(&mut state, Action::Follow, 2);
        let effect = state.apply(Action::SaveTo(picked, "a.trace".into()));
        let Some(Effect::Save(saving, path, _)) = effect else {
            panic!("not saving")
        };
        assert!(Arc::ptr_eq(&saving, &shown) && state.saving.is_some());
        assert_eq!(path, PathBuf::from("a.trace"));

        assert!(state.apply(Action::PickSave).is_none());
        let again = state.apply(Action::SaveTo(saving, "b.trace".into()));
        assert!(matches!(again, Some(Effect::Discard(_))));
        assert!(state.error.take().unwrap().contains("still being saved"));
        act(&mut state, Action::Save("c.trace".into()));
        assert_eq!(state.error, None);

        // The name would be next to the newer recording, which is not in that file.
        act(&mut state, Action::Saved(Ok("a.trace".into())));
        assert!(state.saving.is_none());
        assert_eq!(state.saved, None);
        assert!(state.apply(Action::Save("d.trace".into())).is_some());
        act(&mut state, Action::Saved(Ok("d.trace".into())));
        assert_eq!(state.saved.as_deref(), Some("d.trace"));
        let next = state.apply(Action::Save("d.trace".into()));
        assert!(matches!(next, Some(Effect::Save(..))));
        assert_eq!(state.saved, None);
        act(&mut state, Action::Saved(Err("no space".into())));
        assert_eq!(state.error.as_deref(), Some("no space"));
        assert!(state.apply(Action::Save("e.trace".into())).is_some());
        assert_eq!(state.error, None);

        // The name belongs to what was on the screen.
        act(&mut state, Action::Saved(Ok("e.trace".into())));
        assert_eq!(state.saved.as_deref(), Some("e.trace"));
        assert!(state.apply(Action::Save("f.trace".into())).is_some());
        assert!(state.apply(Action::LoadDemo).is_some());
        act_and_free(&mut state, Action::Loaded(2, Ok(demo().into())));
        act(&mut state, Action::Saved(Ok("f.trace".into())));
        assert_eq!(state.saved, None);
    }

    #[test]
    fn there_is_nothing_to_save_in_a_demo() {
        let mut state = with_demo();
        act(&mut state, Action::PickSave);
        assert_eq!(state.error, None);
        act(&mut state, Action::Save("a.trace".into()));
        assert!(state.error.as_ref().unwrap().contains("nothing to save"));
        assert!(state.saving.is_none());
    }

    #[test]
    fn scrolling_stops_at_both_ends() {
        let mut state = with_demo();
        let height = state.document.as_ref().unwrap().height(20.0);
        act(
            &mut state,
            Action::Resize {
                width: 800.0,
                height: 100.0,
            },
        );
        act(&mut state, Action::Move { dx: 0.0, dy: -1e6 });
        assert_eq!(state.scroll, height - 100.0);
        act(&mut state, Action::Move { dx: 0.0, dy: 1e6 });
        assert_eq!(state.scroll, 0.0);
        // Everything fits.
        act(
            &mut state,
            Action::Resize {
                width: 800.0,
                height: 1e4,
            },
        );
        act(&mut state, Action::Move { dx: 0.0, dy: -50.0 });
        assert_eq!(state.scroll, 0.0);
    }

    #[test]
    fn show_and_show_all_set_the_view() {
        let mut state = with_demo();
        act(&mut state, Action::ShowAll);
        let end = state.document.as_ref().unwrap().trace.end;
        assert!(state.view.x_of(Timestamp(0)) > 0.0);
        assert!(state.view.x_of(end) < state.width);
        let range = TimeRange {
            start: Timestamp(1_000_000),
            end: Timestamp(2_000_000),
        };
        act(&mut state, Action::Show(range));
        assert!((state.view.x_of(range.start) - 45.45).abs() < 0.1);
        let before = state.view;
        act(&mut state, Action::Move { dx: -10.0, dy: 0.0 });
        assert!(state.view.start_ns > before.start_ns);
        act(&mut state, Action::Pin(ZONE));
        act(&mut state, Action::Unpin);
        assert_eq!(state.pinned, None);
    }
}
