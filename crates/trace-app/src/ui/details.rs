//! What is known about a zone: in the tooltip and in the panel of the pinned zone.

use egui::{Label, RichText, Ui};
use trace_core::TimeRange;
use trace_core::timeline::frame_share;
use trace_format::ZoneId;

use crate::document::Document;
use crate::format::duration;
use crate::state::Action;

/// Height of the panel about the pinned zone.
pub(super) const HEIGHT: f32 = 60.0;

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
            document.label(series.name).text,
            share.frame.id.0
        ));
    }
    if zone.unfinished {
        lines.push("Did not end before the recording stopped".to_owned());
    }
    lines
}

/// The panel about the pinned zone.
pub(super) fn panel(
    document: &Document,
    pinned: Option<ZoneId>,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    let found = pinned.and_then(|id| Some((id, document.zone(id)?)));
    let Some((id, (_, zone))) = found else {
        ui.centered_and_justified(|ui| ui.weak("Click a bar to see its details"));
        return;
    };
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button("Zoom to zone").clicked() {
            actions.push(Action::Show(TimeRange {
                start: zone.start,
                end: zone.end,
            }));
        }
        if ui.button("Unpin").on_hover_text("Esc key").clicked() {
            actions.push(Action::Unpin);
        }
        let name = RichText::new(&document.label(zone.name).text).heading();
        ui.add(Label::new(name).truncate());
    });
    let mut facts = summary(document, id);
    facts.push(format!("Starts at {}", duration(zone.start.0)));
    if let Some(name) = document.thread_name(id.thread) {
        facts.push(format!("Thread: {name}"));
    }
    if let Some(parent) = zone.parent.and_then(|parent| document.trace.zone(parent)) {
        facts.push(format!("Inside: {}", document.label(parent.name).text));
    }
    ui.add(Label::new(facts.join("   |   ")).truncate());
}
