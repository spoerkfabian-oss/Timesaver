//! The search field, how much was found, and the way from hit to hit.

use egui::text::{CCursor, CCursorRange};
use egui::text_edit::TextEditState;
use egui::{Id, Key, Modifiers, TextEdit, Ui};

use crate::document::Document;
use crate::state::{Action, Direction, State};

const WIDTH: f32 = 110.0;

pub(super) fn show(state: &State, document: &Document, ui: &mut Ui, actions: &mut Vec<Action>) {
    let mut text = state.search.text.clone();
    let id = Id::unique("search");
    let field = TextEdit::singleline(&mut text)
        .id(id)
        .hint_text("Search")
        .desired_width(WIDTH);
    let field = ui.add(field).on_hover_text(
        "Highlights every bar whose name contains this text. Ctrl+F; Enter and Shift+Enter jump",
    );
    let changed = field.changed();
    let pressed = |modifiers, key| ui.input_mut(|input| input.consume_key(modifiers, key));
    if pressed(Modifiers::COMMAND, Key::F) {
        field.request_focus();
        // What is typed next replaces the old text.
        let end = CCursor::new(text.chars().count());
        let all = CCursorRange::two(CCursor::new(0), end);
        let mut typing = TextEditState::load(ui.ctx(), id).unwrap_or_default();
        typing.cursor.set_char_range(Some(all));
        typing.store(ui.ctx(), id);
    }
    let mut clear = false;
    let mut jump = None;
    if field.has_focus() || field.lost_focus() {
        // Shift first: without it, more modifiers are allowed.
        if pressed(Modifiers::SHIFT, Key::Enter) {
            jump = Some(Direction::Previous);
        } else if pressed(Modifiers::NONE, Key::Enter) {
            jump = Some(Direction::Next);
        }
        clear = pressed(Modifiers::NONE, Key::Escape);
    }
    if !state.search.text.is_empty() {
        for (label, direction) in [("Previous", Direction::Previous), ("Next", Direction::Next)] {
            if ui.button(label).clicked() {
                jump = Some(direction);
            }
        }
        clear |= ui
            .button("Clear")
            .on_hover_text("Esc key in the search field")
            .clicked();
        ui.label(result(state, document));
    }
    if jump.is_some() {
        // Also after a click on a button, so that Enter and Esc go on with the search.
        field.request_focus();
    }
    if clear {
        actions.push(Action::Search(String::new()));
    } else if changed {
        actions.push(Action::Search(text));
    }
    actions.extend(jump.map(Action::Jump));
}

/// How much was found, and which hit is pinned.
fn result(state: &State, document: &Document) -> String {
    if state.search.text.trim().is_empty() {
        return String::new();
    }
    let Some(hits) = state.search.answer() else {
        return "Searching…".to_owned();
    };
    let pinned = state.pinned;
    let position = pinned.and_then(|zone| hits.position(&document.trace, zone));
    match (hits.count(), position) {
        (0, _) => "Nothing found".to_owned(),
        (count, Some(position)) => format!("{} of {count}", position + 1),
        (1, None) => "1 hit".to_owned(),
        (count, None) => format!("{count} hits"),
    }
}
