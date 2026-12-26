//! The analysis panel: its pages and what they are about.

use egui::{ScrollArea, Ui};

use super::{changes, flame, limit, markers, programs, tables};
use crate::analysis::Tab;
use crate::document::Document;
use crate::format::duration;
use crate::state::{Action, State};

/// Height of the panel in a window that is large enough.
pub(super) const HEIGHT: f32 = 240.0;
/// Its height in a small window. The pages scroll.
pub(super) const MIN_HEIGHT: f32 = 100.0;

/// The buttons that open and close the pages.
pub(super) fn buttons(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    for (tab, text) in [
        (Tab::Flame, "Flame graph"),
        (Tab::Top, "Top 10"),
        (Tab::Compare, "Compare"),
        (Tab::Changes, "Before/After"),
        (Tab::Limit, "Limit"),
        (Tab::Markers, "Markers"),
    ] {
        let open = state.tab == Some(tab);
        if ui.selectable_label(open, text).clicked() {
            actions.push(Action::OpenTab((!open).then_some(tab)));
        }
    }
    let count = state.programs.list.len();
    let open = state.tab == Some(Tab::Programs);
    if count > 1 || open {
        let button = ui.selectable_label(open, format!("Programs ({count})"));
        let button = button.on_hover_text("All programs that are or were connected");
        if button.clicked() {
            actions.push(Action::OpenTab((!open).then_some(Tab::Programs)));
        }
    }
}

pub(super) fn panel(
    state: &State,
    document: &Document,
    tab: Tab,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    ui.add_space(4.0);
    match tab {
        Tab::Changes => return changes::show(state, document, ui, actions),
        Tab::Limit => return limit::show(state, document, ui, actions),
        Tab::Markers => return markers::show(state, ui, actions),
        Tab::Programs => return programs::show(state, ui, actions),
        Tab::Flame | Tab::Top | Tab::Compare => {}
    }
    ui.horizontal(|ui| {
        let question = state.question;
        let title = match (question.range, question.frame) {
            (Some(_), _) => "Marked time".to_owned(),
            (None, Some(frame)) => document.frame_title(frame),
            (None, None) => "Whole trace".to_owned(),
        };
        ui.strong(title);
        ui.weak(duration(document.range_of(state.question).duration()));
        let whole = question.range.is_none() && question.frame.is_none();
        if !whole && ui.button("Use whole trace").clicked() {
            actions.push(Action::SelectFrame(None));
        }
    });
    let Some(analysis) = &state.analysis else {
        ui.weak("Calculating…");
        return;
    };
    ScrollArea::vertical()
        .auto_shrink(false)
        .show(ui, |ui| match tab {
            Tab::Flame => flame::show(state, document, analysis, ui, actions),
            Tab::Top => tables::top(state, document, analysis, ui, actions),
            Tab::Compare => tables::compare(state, document, analysis, ui, actions),
            Tab::Changes | Tab::Limit | Tab::Markers | Tab::Programs => {}
        });
}
