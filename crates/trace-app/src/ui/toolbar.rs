//! The line at the top: buttons, what is open, warnings.

use egui::{Button, Label, RichText, Ui};
use trace_format::Ending;

use super::{analysis, look, search, update};
use crate::document::Document;
use crate::format::duration;
use crate::language::{decimal, tr, trf};
use crate::state::{Action, Live, State};

pub(super) fn show(
    state: &State,
    ui: &mut Ui,
    cpu_seconds: Option<f32>,
    actions: &mut Vec<Action>,
) {
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        if ui.button(tr!("Load demo", "Demo laden")).clicked() {
            actions.push(Action::LoadDemo);
        }
        if ui.button(tr!("Open…", "Öffnen…")).clicked() {
            actions.push(Action::PickFile);
        }
        let button = ui.button(tr!("Recordings", "Aufnahmen"));
        let button = button.on_hover_text(tr!(
            "What programs kept of their last seconds, for example after a crash",
            "Was Programme von ihren letzten Sekunden behalten haben, zum Beispiel nach \
                 einem Absturz"
        ));
        if button.clicked() {
            actions.push(Action::OpenRecordings);
        }
        live(state, ui, actions);
        save(state, ui, actions);
        if ui.button(tr!("Settings", "Einstellungen")).clicked() {
            actions.push(Action::OpenSettings(!state.settings_open));
        }
        update::menu(ui, actions);
        // They are about the timeline, which the book and the list of recordings cover.
        if let Some(document) = state.timeline() {
            let show_all = ui
                .button(tr!("Show all", "Alles zeigen"))
                .on_hover_text(tr!("Home key", "Taste Pos1"));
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
            let size = trf!("{length}, {} zones", "{length}, {} Zonen", document.zones);
            whole(ui, RichText::new(size));
            warnings(document, ui);
        }
        if let Some(source) = &state.loading {
            ui.label(trf!("Loading {source}…", "{source} wird geladen …"));
        }
        if let Some(seconds) = cpu_seconds.filter(|_| state.settings.drawing_time) {
            ui.weak(trf!(
                "{} ms per picture",
                "{} ms pro Bild",
                decimal(format!("{:.1}", seconds * 1e3))
            ))
            .on_hover_text(tr!(
                "How long the program needs to draw. Below 16 ms is smooth.",
                "So lange braucht das Programm zum Zeichnen. Unter 16 ms ist es flüssig."
            ));
        }
    });
    if let Some(error) = &state.error {
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(ui.visuals().error_fg_color, error);
            if ui
                .button(tr!("Close message", "Meldung schließen"))
                .clicked()
            {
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
        let button = button.on_hover_text(tr!(
            "Watch a program while it runs on this computer",
            "Einem Programm zusehen, während es auf diesem Computer läuft"
        ));
        if button.clicked() {
            actions.push(Action::StartLive);
        }
        newest(state, ui, actions);
        return;
    };
    if live.stopping {
        ui.label(tr!("Stopping…", "Wird beendet …"));
        return;
    }
    if ui.button(tr!("Stop live", "Live beenden")).clicked() {
        actions.push(Action::StopLive);
    }
    let newer = state.programs.newer().is_some();
    if newer {
        let button = ui.button(tr!("Show new recording", "Neue Aufnahme zeigen"));
        let button = button.on_hover_text(tr!(
            "The program was started again. This replaces what you see now",
            "Das Programm wurde neu gestartet. Das ersetzt, was du jetzt siehst"
        ));
        if button.clicked() {
            actions.push(Action::Follow);
        }
    }
    if live.running {
        if live.follow.is_none() {
            let button = ui.button(tr!("Follow", "Folgen"));
            let button = button.on_hover_text(tr!(
                "Keep the newest moment in view again",
                "Wieder das Neueste im Blick behalten"
            ));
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
        tr!("Waiting for a program…", "Warte auf ein Programm …")
    } else if state.programs.shown.is_none() {
        tr!(
            "Connected, waiting for data…",
            "Verbunden, warte auf Daten …"
        )
    } else if !newer {
        tr!("This program has ended", "Dieses Programm ist beendet")
    } else {
        return;
    };
    ui.colored_label(look::colors(ui).highlight, text);
}

/// The button for the end of a program, if an older version of its recording was kept because the
/// user looked at it.
fn newest(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    if state.newest().is_some() {
        let button = ui.button(tr!("Show the end", "Ende zeigen"));
        let button = button.on_hover_text(
            tr!("The recording went on, but its beginning was forgotten. This replaces what you see now", "Die Aufnahme lief weiter, aber ihr Anfang wurde vergessen. Das ersetzt, was \
                 du jetzt siehst"),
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
        let button = ui.add_enabled(
            state.saving.is_none(),
            Button::new(tr!("Save…", "Speichern…")),
        );
        let button = button.on_hover_text(tr!(
            "Save the recording that is shown to a file",
            "Die gezeigte Aufnahme in eine Datei speichern"
        ));
        if button.clicked() {
            actions.push(Action::PickSave);
        }
    }
    if state.saving.is_some() {
        ui.label(tr!("Saving…", "Wird gespeichert …"));
    } else if let Some(name) = &state.saved {
        ui.label(trf!("Saved {name}", "{name} gespeichert"));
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
            tr!("⚠ Cut off", "⚠ Abgeschnitten").to_owned(),
            tr!(
                "The end of the recording is missing or damaged. The measured program may have \
                 crashed. Everything before that is shown.",
                "Das Ende der Aufnahme fehlt oder ist beschädigt. Vielleicht ist das gemessene \
                 Programm abgestürzt. Alles davor ist zu sehen."
            ),
        ),
        Ending::Damaged => warn(
            tr!("⚠ Damaged", "⚠ Beschädigt").to_owned(),
            tr!(
                "Part of the file is damaged. Everything before that is shown.",
                "Ein Teil der Datei ist beschädigt. Alles davor ist zu sehen."
            ),
        ),
    }
    let dropped = document.dropped;
    if dropped > 0 {
        warn(
            trf!("⚠ {dropped} events lost", "⚠ {dropped} Ereignisse verloren"),
            tr!(
                "The program recorded faster than the events could be saved, so times may be wrong. \
                 Record with a larger buffer (events_per_thread).",
                "Das Programm hat schneller gemessen, als gespeichert werden konnte. Zeiten \
                 können daher falsch sein. Nimm mit einem größeren Puffer auf \
                 (events_per_thread)."
            ),
        );
    }
}
