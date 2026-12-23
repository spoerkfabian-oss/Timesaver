//! Everything the window shows, and the only place that changes it.

use std::path::PathBuf;
use std::sync::Arc;

use trace_core::TimeRange;
use trace_format::ZoneId;

use crate::analysis::{Analysis, FrameRef, Question, Tab};
use crate::document::{Document, LANE_HEIGHT};
use crate::loading::Source;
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
    /// Select a frame and show it, or select the whole trace.
    SelectFrame(Option<FrameRef>),
    /// Choose the frame to compare the selected one with.
    CompareWith(Option<FrameRef>),
    /// Open a page of the analysis panel, or close the panel.
    OpenTab(Option<Tab>),
    /// The analysis with this number is ready.
    Analysed(u64, Box<Analysis>),
    /// Show only this bar of the flame graph (its position) and what is inside it, or everything.
    FocusFlame(Option<usize>),
}

/// Work that [`State::apply`] asks for but does not do itself.
#[derive(Debug)]
pub(crate) enum Effect {
    Load(u64, Source),
    /// Answer a question about a trace.
    Analyse(u64, Arc<Document>, Question),
    PickFile,
    /// Free the memory of a trace, which can take a while.
    Discard(Arc<Document>),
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
    pub(crate) error: Option<String>,
    /// What is being loaded.
    pub(crate) loading: Option<Source>,
    /// Which frames are selected.
    pub(crate) question: Question,
    /// The open page of the analysis panel.
    pub(crate) tab: Option<Tab>,
    /// The answer to `question`. Only calculated while a page is open.
    pub(crate) analysis: Option<Box<Analysis>>,
    /// The enlarged bar of the flame graph.
    pub(crate) flame_focus: Option<usize>,
    /// Number of the latest request to load something.
    request: u64,
    /// Number of the latest analysis.
    analysis_number: u64,
}

impl Default for State {
    fn default() -> Self {
        Self {
            document: None,
            view: View {
                start_ns: 0.0,
                ns_per_px: 1.0,
            },
            width: 1_000.0,
            height: 600.0,
            scroll: 0.0,
            pinned: None,
            error: None,
            loading: None,
            question: Question::default(),
            tab: None,
            analysis: None,
            flame_focus: None,
            request: 0,
            analysis_number: 0,
        }
    }
}

impl State {
    /// Carries out an action.
    #[must_use = "effects have to be carried out"]
    pub(crate) fn apply(&mut self, action: Action) -> Option<Effect> {
        match action {
            Action::LoadDemo => return Some(self.load(Source::Demo)),
            Action::Open(path) => return Some(self.load(Source::File(path))),
            Action::PickFile => return Some(Effect::PickFile),
            Action::Loaded(request, result) if request == self.request => {
                self.loading = None;
                match result {
                    Ok(document) => return self.show(document),
                    Err(error) => self.error = Some(error),
                }
            }
            // The user has asked for something else since.
            Action::Loaded(_, result) => return result.ok().map(Effect::Discard),
            Action::CloseError => self.error = None,
            Action::Resize { width, height } => {
                self.width = width;
                self.height = height;
            }
            Action::Zoom { factor, x } => self.view = self.view.zoomed(factor, x, self.limits()),
            Action::Move { dx, dy } => {
                self.view = self.view.moved(dx, self.limits());
                self.scroll -= dy;
            }
            Action::Show(range) => self.view = View::of(range, self.limits()),
            Action::ShowAll => {
                if let Some(document) = &self.document {
                    self.view = View::of(document.trace.range(), self.limits());
                }
            }
            Action::Pin(zone) => self.pinned = Some(zone),
            Action::Unpin => self.pinned = None,
            Action::Reveal(zone) => self.reveal(zone),
            Action::SelectFrame(frame) => {
                let range =
                    frame.and_then(|frame| Some(self.document.as_ref()?.frame(frame)?.range));
                if let Some(range) = range {
                    self.view = View::of(range, self.limits());
                }
                return self.ask(Question {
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
            Action::OpenTab(tab) => {
                self.tab = tab;
                return self.ask(self.question);
            }
            Action::Analysed(number, analysis) if number == self.analysis_number => {
                self.analysis = Some(analysis);
            }
            // The user has asked something else since.
            Action::Analysed(..) => {}
            Action::FocusFlame(bar) => self.flame_focus = bar,
        }
        self.view = self.view.limited(self.limits());
        let content = self.document.as_ref().map_or(0.0, |doc| doc.height);
        self.scroll = self.scroll.clamp(0.0, (content - self.height).max(0.0));
        None
    }

    fn reveal(&mut self, id: ZoneId) {
        let Some(document) = &self.document else {
            return;
        };
        let (Some((_, zone)), Some(top)) = (document.zone(id), document.top_of(id)) else {
            return;
        };
        let range = TimeRange {
            start: zone.start,
            end: zone.end,
        };
        self.view = View::of(range, self.limits());
        // The ruler covers a part of the timeline, so keep some distance from the edges.
        let hidden = top < self.scroll || top + 3.0 * LANE_HEIGHT > self.scroll + self.height;
        if hidden {
            self.scroll = top - self.height / 2.0;
        }
        self.pinned = Some(id);
    }

    /// Whether an answer is still being calculated.
    pub(crate) fn analysing(&self) -> bool {
        self.document.is_some() && self.tab.is_some() && self.analysis.is_none()
    }

    /// Changes the question and asks for the answer, unless it is known or not needed.
    fn ask(&mut self, question: Question) -> Option<Effect> {
        if question != self.question {
            self.forget_analysis();
            self.question = question;
        }
        if !self.analysing() {
            return None;
        }
        self.analysis_number += 1;
        let document = Arc::clone(self.document.as_ref()?);
        Some(Effect::Analyse(self.analysis_number, document, question))
    }

    fn forget_analysis(&mut self) {
        self.analysis = None;
        self.flame_focus = None;
        // An answer that is still on its way is outdated.
        self.analysis_number += 1;
    }

    fn load(&mut self, source: Source) -> Effect {
        self.request += 1;
        self.error = None;
        self.loading = Some(source.clone());
        Effect::Load(self.request, source)
    }

    fn show(&mut self, document: Arc<Document>) -> Option<Effect> {
        let range = document.first_view();
        let old = self.document.replace(document);
        self.view = View::of(range, self.limits());
        self.scroll = 0.0;
        self.pinned = None;
        self.forget_analysis();
        self.question = Question::default();
        self.tab = None;
        old.map(Effect::Discard)
    }

    fn limits(&self) -> Limits {
        let length = self.document.as_ref().map_or(0, |doc| doc.trace.end.0);
        Limits {
            length_ns: length as f64,
            width_px: self.width,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::document::tests::demo;
    use trace_format::{ThreadId, Timestamp};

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
        let effect = state.apply(Action::Loaded(2, Ok(demo().into())));
        assert!(matches!(effect, Some(Effect::Discard(_))));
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
        let top = state.document.as_ref().unwrap().top_of(audio).unwrap();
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
        let new = answer(state.apply(Action::CompareWith(frame(4))));
        act(&mut state, old);
        assert!(state.analysing());
        act(&mut state, new);
        assert!(!state.analysis.as_ref().unwrap().differences.is_empty());

        act(&mut state, Action::FocusFlame(Some(1)));
        act(&mut state, Action::OpenTab(Some(Tab::Flame)));
        act(&mut state, Action::SelectFrame(frame(3)));
        assert_eq!(state.flame_focus, Some(1));
        assert!(state.apply(Action::SelectFrame(None)).is_some());
        assert_eq!(state.flame_focus, None);
        act(&mut state, Action::OpenTab(None));
        assert!(!state.analysing());

        assert!(state.apply(Action::LoadDemo).is_some());
        assert!(state.apply(Action::Loaded(2, Ok(demo().into()))).is_some());
        assert_eq!(state.question, Question::default());
    }

    #[test]
    fn scrolling_stops_at_both_ends() {
        let mut state = with_demo();
        let height = state.document.as_ref().unwrap().height;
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
