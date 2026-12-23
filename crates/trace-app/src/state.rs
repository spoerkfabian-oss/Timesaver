//! Everything the window shows, and the only place that changes it.

use std::path::PathBuf;

use trace_core::TimeRange;
use trace_format::ZoneId;

use crate::document::Document;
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
    Loaded(u64, Result<Box<Document>, String>),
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
}

/// Work that [`State::apply`] asks for but does not do itself.
#[derive(Debug)]
pub(crate) enum Effect {
    Load(u64, Source),
    PickFile,
    /// Free the memory of a trace, which can take a while.
    Discard(Box<Document>),
}

/// Everything the window shows.
#[derive(Debug)]
pub(crate) struct State {
    pub(crate) document: Option<Box<Document>>,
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
    /// Number of the latest request to load something.
    request: u64,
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
            request: 0,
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
        }
        self.view = self.view.limited(self.limits());
        let content = self.document.as_ref().map_or(0.0, |doc| doc.height);
        self.scroll = self.scroll.clamp(0.0, (content - self.height).max(0.0));
        None
    }

    fn load(&mut self, source: Source) -> Effect {
        self.request += 1;
        self.error = None;
        self.loading = Some(source.clone());
        Effect::Load(self.request, source)
    }

    fn show(&mut self, document: Box<Document>) -> Option<Effect> {
        let range = document.first_view();
        let old = self.document.replace(document);
        self.view = View::of(range, self.limits());
        self.scroll = 0.0;
        self.pinned = None;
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
