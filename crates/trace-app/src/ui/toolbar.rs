//! The line at the top: buttons, what is open, warnings.

use egui::{Button, Label, RichText, Ui};
use trace_format::Ending;

use super::{analysis, look, search, update};
use crate::document::Document;
use crate::format::duration;
use crate::state::{Action, Live, State};

pub(super) fn show(
    state: &State,
    ui: &mut Ui,
    cpu_seconds: Option<f32>,
    actions: &mut Vec<Action>,
) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if ui.button("Load demo").clicked() {
            actions.push(Action::LoadDemo);
        }
        if ui.button("Open…").clicked() {
            actions.push(Action::PickFile);
        }
        let button = ui.button("Recordings");
        let button = button
            .on_hover_text("What programs kept of their last seconds, for example after a crash");
        if button.clicked() {
            actions.push(Action::OpenRecordings);
        }
        live(state, ui, actions);
        save(state, ui, actions);
        if ui.button("Settings").clicked() {
            actions.push(Action::OpenSettings(!state.settings_open));
        }
        update::menu(ui, actions);
        // They are about the timeline, which the book and the list of recordings cover.
        if let Some(document) = state.timeline() {
            let show_all = ui.button("Show all").on_hover_text("Home key");
            if show_all.clicked() {
                actions.push(Action::ShowAll);
            }
            ui.separator();
            analysis::buttons(state, ui, actions);
            ui.separator();
            search::show(state, document, ui, actions);
            ui.separator();
            // Moves to the next line as a whole.
            let whole = |ui: &mut Ui, text: RichText| ui.add(Label::new(text).extend());
            whole(ui, RichText::new(&document.title).strong());
            if let Some(program) = &document.program
                && *program != document.title
            {
                whole(ui, RichText::new(program));
            }

            let length = duration(document.trace.range().duration());
            let size = format!("{length}, {} zones", document.zones);
            whole(ui, RichText::new(size));
            warnings(document, ui);
        }
        if let Some(source) = &state.loading {
            ui.label(format!("Loading {source}…"));
        }
        if let Some(seconds) = cpu_seconds.filter(|_| state.settings.drawing_time) {
            ui.weak(format!("{:.1} ms per picture", seconds * 1e3))
                .on_hover_text("How long the program needs to draw. Below 16 ms is smooth.");
        }
    });
    if let Some(error) = &state.error {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(ui.visuals().error_fg_color, error);
            if ui.button("Close message").clicked() {
                actions.push(Action::CloseError);
            }
        });
    }
    update::show(&state.updates, ui, actions);
    ui.add_space(4.0);
}

/// The buttons of the live view and what it is doing.
fn live(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    let Some(live) = &state.live else {
        let button = ui.button("Live");
        let button = button.on_hover_text("Watch a program while it runs on this computer");
        if button.clicked() {
            actions.push(Action::StartLive);
        }
        newest(state, ui, actions);
        return;
    };
    if live.stopping {
        ui.label("Stopping…");
        return;
    }
    if ui.button("Stop live").clicked() {
        actions.push(Action::StopLive);
    }
    let newer = state.programs.newer().is_some();
    if newer {
        let button = ui.button("Show new recording");
        let button =
            button.on_hover_text("The program was started again. This replaces what you see now");
        if button.clicked() {
            actions.push(Action::Follow);
        }
    }
    if live.running {
        if live.follow.is_none() {
            let button = ui.button("Follow");
            let button = button.on_hover_text("Keep the newest moment in view again");
            if button.clicked() {
                actions.push(Action::Follow);
            }
        }
        ui.colored_label(look::colors(ui).bad, "• Live");
    } else {
        newest(state, ui, actions);
        ended(state, live, newer, ui);
    }
}

/// What is said while no program is measured.
fn ended(state: &State, live: &Live, newer: bool, ui: &mut Ui) {
    let text = if live.waiting {
        "Waiting for a program…"
    } else if state.programs.shown.is_none() {
        "Connected, waiting for data…"
    } else if !newer {
        "This program has ended"
    } else {
        return;
    };
    ui.colored_label(look::colors(ui).highlight, text);
}

/// The button for the end of a program, if an older version of its recording was kept because the
/// user looked at it.
fn newest(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    if state.newest().is_some() {
        let button = ui.button("Show the end");
        let button = button.on_hover_text(
            "The recording went on, but its beginning was forgotten. This replaces what you see now",
        );
        if button.clicked() {
            actions.push(Action::ShowNewest);
        }
    }
}

/// The button that saves a recording and how that went.
fn save(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    let document = state.timeline();
    if document.is_some_and(|document| document.recording.is_some()) {
        let button = ui.add_enabled(state.saving.is_none(), Button::new("Save…"));
        let button = button.on_hover_text("Save the recording that is shown to a file");
        if button.clicked() {
            actions.push(Action::PickSave);
        }
    }
    if state.saving.is_some() {
        ui.label("Saving…");
    } else if let Some(name) = &state.saved {
        ui.label(format!("Saved {name}"));
    }
}

fn warnings(document: &Document, ui: &mut Ui) {
    let mut warn = |text: String, explanation: &str| {
        ui.label(RichText::new(text).color(look::colors(ui).highlight))
            .on_hover_text(explanation);
    };
    match document.trace.ending {
        Ending::Clean => {}
        Ending::CutOff => warn(
            "⚠ Cut off".to_owned(),
            "The end of the recording is missing or damaged. The measured program may have \
             crashed. Everything before that is shown.",
        ),
        Ending::Damaged => warn(
            "⚠ Damaged".to_owned(),
            "Part of the file is damaged. Everything before that is shown.",
        ),
    }
    let dropped = document.dropped;
    if dropped > 0 {
        warn(
            format!("⚠ {dropped} events lost"),
            "The program recorded faster than the events could be saved, so times may be wrong. \
             Record with a larger buffer (events_per_thread).",
        );
    }
}
