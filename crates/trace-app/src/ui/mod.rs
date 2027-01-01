//! Draws the window. Reads the state and returns what the user wants; never changes anything.

mod analysis;
mod book;
mod changes;
mod chart;
mod details;
mod flame;
mod limit;
pub(crate) mod look;
mod markers;
mod programs;
mod recordings;
mod search;
mod settings;
mod tables;
#[cfg(test)]
mod tests;
mod timeline;
mod toolbar;
mod update;
mod window_bar;

use egui::{CentralPanel, Key, Modifiers, Panel, Response, RichText, Ui};
use trace_client::zone;

use crate::language::tr;
use crate::state::{Action, State};

/// The timeline keeps at least this height next to an open analysis panel.
const MIN_TIMELINE: f32 = 80.0;

/// Draws one frame and returns the actions of the user.
pub(crate) fn show(state: &State, ui: &mut Ui, cpu_seconds: Option<f32>) -> Vec<Action> {
    let mut actions = Vec::new();
    ui.painter()
        .rect_filled(ui.max_rect(), 0.0, look::colors(ui).back);
    if ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::F1)) {
        actions.push(Action::Read(state.book.is_none().then_some(0)));
    }
    let own_frame = !state.settings.system_frame;
    if own_frame {
        window_bar::show(crate::window::TITLE, ui);
    }
    let toolbar = Panel::top("toolbar")
        .frame(look::top_area(ui))
        .show_separator_line(false);
    toolbar.show(ui, |ui| {
        zone!("Toolbar");
        toolbar::show(state, ui, cpu_seconds, &mut actions);
    });
    if let Some(document) = state.timeline() {
        let mut free = ui.available_height() - MIN_TIMELINE;
        // Always there and of the same height. If it came with the first click, it could cover
        // the bar that the user is double-clicking.
        Panel::bottom("details")
            .exact_size(details::HEIGHT)
            .frame(look::bottom_area(ui))
            .show_separator_line(false)
            .show(ui, |ui| {
                zone!("Details");
                details::panel(state, document, ui, &mut actions)
            });
        free -= details::HEIGHT;
        if !document.trace.frame_series.is_empty() {
            Panel::top("chart")
                .exact_size(chart::HEIGHT)
                .frame(look::top_area(ui))
                .show_separator_line(false)
                .show(ui, |ui| {
                    zone!("Frame chart");
                    chart::show(state, document, ui, &mut actions);
                });
            free -= chart::HEIGHT;
        }
        if let Some(tab) = state.tab {
            let wanted = state.settings.page_height;
            Panel::bottom("analysis")
                .exact_size(free.clamp(analysis::MIN_HEIGHT, wanted))
                .frame(look::bottom_area(ui))
                .show_separator_line(false)
                .show(ui, |ui| {
                    zone!("Page at the bottom");
                    analysis::panel(state, document, tab, ui, &mut actions)
                });
        }
    }
    CentralPanel::no_frame().show(ui, |ui| {
        if let Some(chapter) = state.book {
            zone!("Book");
            return book::show(chapter, state, ui, &mut actions);
        }
        match (&state.recordings, &state.document) {
            (Some(page), _) => {
                zone!("List of recordings");
                recordings::show(page, ui, &mut actions);
            }
            (None, Some(document)) => {
                zone!("Timeline");
                timeline::show(state, document, ui, &mut actions);
            }
            (None, None) => welcome(state, ui),
        }
    });
    settings::show(state, ui.ctx(), &mut actions);
    keys(state, ui, &mut actions);
    if own_frame {
        window_bar::frame(ui);
    }
    actions
}

fn welcome(state: &State, ui: &mut Ui) {
    let text = if state.loading.is_some() {
        tr!("Loading…", "Wird geladen …")
    } else if state.live.is_some() {
        tr!(
            "Waiting for a program on this computer.\nStart yours with live profiling switched on.",
            "Warte auf ein Programm auf diesem Computer.\nStarte deines mit eingeschaltetem Messen.",
        )
    } else {
        tr!(
            "New here? Press F1 for a short book that explains everything.\n\n\
             Click \"Load demo\" to see an example,\nor open a .trace file. You can also drop one \
             here.\n\"Live\" shows a program while it runs, \"Recordings\" what happened before a \
             crash.",
            "Neu hier? Drücke F1 für ein kurzes Buch, das alles erklärt.\n\n\
             Klicke auf \"Demo laden\", um ein Beispiel zu sehen,\noder öffne eine .trace-Datei. \
             Du kannst sie auch hierher ziehen.\n\"Live\" zeigt ein Programm, während es läuft, \
             \"Aufnahmen\", was vor einem Absturz geschah.",
        )
    };
    ui.centered_and_justified(|ui| ui.label(RichText::new(text).heading()));
}

/// Esc ends the typing in this field, and does nothing else then.
fn keep_escape(ui: &Ui, field: &Response) {
    if field.lost_focus() {
        ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape));
    }
}

fn keys(state: &State, ui: &Ui, actions: &mut Vec<Action>) {
    // A focused button may use the keys itself.
    if ui.ctx().egui_wants_keyboard_input() {
        return;
    }
    // The window with the settings is on top, so it closes first. All other keys go on as usual.
    if state.settings_open && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
    {
        actions.push(Action::OpenSettings(false));
        return;
    }
    if let Some(chapter) = state.book {
        return book::keys(chapter, ui, actions);
    }
    if state.recordings.is_some() {
        if ui.input(|input| input.key_pressed(Key::Escape)) {
            actions.push(Action::CloseRecordings);
        }
        return;
    }
    if state.document.is_none() {
        return;
    }
    let step = state.width / 8.0;
    let zoom = |factor| Action::Zoom {
        factor,
        x: state.width / 2.0,
    };
    // One thing after the other, the latest first.
    let escape = if state.pinned.is_none() && state.question.range.is_some() {
        Action::SelectFrame(None)
    } else {
        Action::Unpin
    };
    ui.input(|input| {
        // Together with Ctrl these keys change the size of the user interface.
        if input.modifiers.any() && !input.modifiers.shift_only() {
            return;
        }
        for (key, action) in [
            (Key::Home, Action::ShowAll),
            (Key::Escape, escape),
            (Key::ArrowLeft, Action::Move { dx: step, dy: 0.0 }),
            (Key::ArrowRight, Action::Move { dx: -step, dy: 0.0 }),
            (Key::ArrowUp, Action::Move { dx: 0.0, dy: 60.0 }),
            (Key::ArrowDown, Action::Move { dx: 0.0, dy: -60.0 }),
            (Key::Plus, zoom(1.5)),
            (Key::Equals, zoom(1.5)),
            (Key::Minus, zoom(1.0 / 1.5)),
        ] {
            if input.key_pressed(key) {
                actions.push(action);
            }
        }
    });
}
