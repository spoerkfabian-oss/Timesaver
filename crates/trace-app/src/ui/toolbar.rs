//! The line at the top: buttons, what is open, warnings.

use egui::{Color32, RichText, Ui};
use trace_format::Ending;

use crate::document::Document;
use crate::format::duration;
use crate::state::{Action, State};

const WARNING: Color32 = Color32::from_rgb(240, 180, 60);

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
        if let Some(document) = &state.document {
            let show_all = ui.button("Show all").on_hover_text("Home key");
            if show_all.clicked() {
                actions.push(Action::ShowAll);
            }
            ui.separator();
            ui.strong(&document.title);
            let zones = document
                .trace
                .threads
                .iter()
                .map(|thread| thread.zones.len());
            ui.label(format!(
                "{}, {} zones",
                duration(document.trace.end.0),
                zones.sum::<usize>()
            ));
            warnings(document, ui);
        }
        if let Some(source) = &state.loading {
            ui.label(format!("Loading {source}…"));
        }
        if let Some(seconds) = cpu_seconds {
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
    ui.add_space(4.0);
}

fn warnings(document: &Document, ui: &mut Ui) {
    let mut warn = |text: String, explanation: &str| {
        ui.label(RichText::new(text).color(WARNING))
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
    let dropped = document.trace.dropped();
    if dropped > 0 {
        warn(
            format!("⚠ {dropped} events lost"),
            "The program recorded faster than the events could be saved, so times may be wrong. \
             Record with a larger buffer (events_per_thread).",
        );
    }
}
