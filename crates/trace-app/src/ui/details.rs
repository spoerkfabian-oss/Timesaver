//! What is known about a zone: in the tooltip and in the panel of the pinned zone.

use egui::Ui;
use trace_core::TimeRange;
use trace_core::timeline::frame_share;
use trace_format::ZoneId;

use crate::document::Document;
use crate::format::duration;
use crate::state::Action;

/// The most important lines about a zone, for the tooltip.
pub(super) fn summary(document: &Document, id: ZoneId) -> Vec<String> {
    let Some((_, zone)) = document.zone(id) else {
        return Vec::new();
    };
    let mut lines = vec![duration(zone.duration())];
    if let Some(series) = document.series_for_zone(id)
        && let Some(share) = frame_share(series, zone)
    {
        lines.push(format!(
            "{:.1} % of {} {}",
            share.share * 100.0,
            document.trace.name(series.name).text,
            share.frame.id.0
        ));
    }
    if zone.unfinished {
        lines.push("Did not end before the recording stopped".to_owned());
    }
    lines
}

/// The panel about the pinned zone.
pub(super) fn panel(document: &Document, id: ZoneId, ui: &mut Ui, actions: &mut Vec<Action>) {
    let Some((thread, zone)) = document.zone(id) else {
        return;
    };
    let name = |id| &*document.trace.name(id).text;
    ui.add_space(4.0);
    ui.horizontal_wrapped(|ui| {
        ui.heading(name(zone.name));
        if ui.button("Zoom to zone").clicked() {
            actions.push(Action::Show(TimeRange {
                start: zone.start,
                end: zone.end,
            }));
        }
        if ui.button("Unpin").on_hover_text("Esc key").clicked() {
            actions.push(Action::Unpin);
        }
    });
    ui.horizontal_wrapped(|ui| {
        for line in summary(document, id) {
            ui.strong(line);
            ui.separator();
        }
        ui.label(format!("Thread: {}", thread.name));
        ui.separator();
        ui.label(format!("Starts at {}", duration(zone.start.0)));
        if let Some(parent) = zone.parent.and_then(|parent| document.trace.zone(parent)) {
            ui.separator();
            ui.label(format!("Inside: {}", name(parent.name)));
        }
    });
    ui.add_space(4.0);
}
