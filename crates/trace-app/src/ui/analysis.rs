//! The analysis panel: its pages and what they are about.

use egui::{ScrollArea, Ui};

use super::{changes, flame, limit, markers, programs, tables};
use crate::analysis::Tab;
use crate::document::Document;
use crate::format::duration;
use crate::language::{tr, trf};
use crate::state::{Action, State};

/// Height of the panel in a small window. The pages scroll.
pub(super) const MIN_HEIGHT: f32 = 100.0;

/// The buttons that open and close the pages.
pub(super) fn buttons(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    for (tab, text) in [
        (Tab::Flame, tr!("Flame graph", "Flammenbild")),
        (Tab::Top, "Top 10"),
        (Tab::Compare, tr!("Compare", "Vergleichen")),
        (Tab::Changes, tr!("Before/After", "Vorher/Nachher")),
        (Tab::Limit, tr!("Limit", "Grenze")),
        (Tab::Markers, tr!("Markers", "Marken")),
    ] {
        let open = state.tab == Some(tab);
        if ui.selectable_label(open, text).clicked() {
            actions.push(Action::OpenTab((!open).then_some(tab)));
        }
    }
    let count = state.programs.list.len();
    let open = state.tab == Some(Tab::Programs);
    if count > 1 || open {
        let button = ui.selectable_label(open, trf!("Programs ({count})", "Programme ({count})"));
        let button = button.on_hover_text(tr!(
            "All programs that are or were connected",
            "Alle Programme, die verbunden sind oder waren"
        ));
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
            (Some(_), _) => tr!("Marked time", "Gemessene Zeit").to_owned(),
            (None, Some(frame)) => document.frame_title(frame),
            (None, None) => tr!("Whole trace", "Ganze Aufnahme").to_owned(),
        };
        ui.strong(title);
        ui.weak(duration(document.range_of(state.question).duration()));
        let whole = question.range.is_none() && question.frame.is_none();
        if !whole
            && ui
                .button(tr!("Use whole trace", "Ganze Aufnahme nehmen"))
                .clicked()
        {
            actions.push(Action::SelectFrame(None));
        }
    });
    let Some(analysis) = &state.analysis else {
        ui.weak(tr!("Calculating…", "Wird berechnet …"));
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
