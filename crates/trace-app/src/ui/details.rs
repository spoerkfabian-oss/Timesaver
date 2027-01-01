//! What is known about a zone: in the tooltip and in the panel of the pinned zone. Without one, the
//! panel tells why the selected frame took so long.

use egui::{Label, RichText, Ui};
use trace_core::TimeRange;
use trace_core::explain::{Cause, Explanation, Work};
use trace_core::timeline::frame_share;
use trace_format::ZoneId;

use crate::analysis::FrameRef;
use crate::document::Document;
use crate::format::duration;
use crate::language::{decimal, tr, trf};
use crate::state::{Action, State};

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
        lines.push(trf!(
            "{} % of {} {}",
            "{} % von {} {}",
            decimal(format!("{:.1}", share.share * 100.0)),
            document.label(series.name).text,
            share.frame.id.0
        ));
    }
    if zone.unfinished {
        lines.push(
            tr!(
                "Did not end before the recording stopped",
                "War am Ende der Aufnahme noch nicht fertig"
            )
            .to_owned(),
        );
    }
    lines
}

/// The panel about the pinned zone, or else about the selected frame.
pub(super) fn panel(state: &State, document: &Document, ui: &mut Ui, actions: &mut Vec<Action>) {
    let found = state.pinned.and_then(|id| Some((id, document.zone(id)?)));
    let Some((id, (_, zone))) = found else {
        if let Some(frame) = state.question.frame
            && let Some(answer) = &state.reason.answer
        {
            return reason(document, frame, answer.as_ref(), ui, actions);
        }
        ui.centered_and_justified(|ui| {
            ui.weak(tr!(
                "Click a bar to see its details",
                "Klicke auf einen Balken, um mehr über ihn zu sehen"
            ))
        });
        return;
    };
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if ui.button(tr!("Zoom to zone", "Heranzoomen")).clicked() {
            actions.push(Action::Show(TimeRange {
                start: zone.start,
                end: zone.end,
            }));
        }
        if ui
            .button(tr!("Unpin", "Loslassen"))
            .on_hover_text(tr!("Esc key", "Taste Esc"))
            .clicked()
        {
            actions.push(Action::Unpin);
        }
        let name = RichText::new(&document.label(zone.name).text).heading();
        ui.add(Label::new(name).truncate());
    });
    let mut facts = summary(document, id);
    facts.push(trf!(
        "Starts at {}",
        "Beginnt bei {}",
        duration(zone.start.0)
    ));
    if let Some(name) = document.thread_name(id.thread) {
        facts.push(trf!("Thread: {name}", "Thread: {name}"));
    }
    if let Some(parent) = zone.parent.and_then(|parent| document.trace.zone(parent)) {
        facts.push(trf!(
            "Inside: {}",
            "In: {}",
            document.label(parent.name).text
        ));
    }
    ui.add(Label::new(facts.join("   |   ")).truncate());
}

/// Why a frame took so long.
fn reason(
    document: &Document,
    frame: FrameRef,
    answer: Option<&Explanation>,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    let time = document
        .frame(frame)
        .map_or(0, |frame| frame.range.duration());
    let mut title = format!("{}: {}", document.frame_title(frame), duration(time));
    if let Some(answer) = answer.filter(|answer| answer.is_longer()) {
        title += &trf!(" instead of {}", " statt {}", duration(answer.usual));
    }
    let causes = answer.into_iter().flat_map(|answer| &answer.causes);
    let zone = causes.clone().find_map(|cause| match cause.work {
        Work::Zones { longest, .. } => Some(longest),
        Work::Outside => None,
    });
    ui.add_space(4.0);
    ui.horizontal(|ui| {
        if let Some(zone) = zone
            && ui.button(tr!("Show the cause", "Ursache zeigen")).clicked()
        {
            actions.push(Action::Reveal(zone));
        }
        ui.add(Label::new(RichText::new(title).heading()).truncate());
    });
    let text = match answer {
        None => tr!(
            "There are too few normal frames around it to say what is different.",
            "Es gibt zu wenige normale Bilder davor und danach, um zu sagen, was anders \
             ist."
        )
        .to_owned(),
        Some(answer) if !answer.is_longer() => {
            trf!(
                "Not longer than usual here ({}).",
                "Nicht länger als hier üblich ({}).",
                duration(answer.usual)
            )
        }
        Some(answer) => {
            let mut parts: Vec<_> = causes.map(|cause| sentence(document, cause)).collect();
            if parts.is_empty() {
                parts.push(
                    tr!(
                        "No single thing stands out.",
                        "Nichts sticht einzeln heraus."
                    )
                    .to_owned(),
                );
            }
            if let Some(cause) = &answer.elsewhere {
                let thread = document
                    .thread_name(cause.thread)
                    .unwrap_or(tr!("another thread", "einem anderen Thread"));
                parts.push(trf!(
                    "Meanwhile on {thread}: {}",
                    "Gleichzeitig auf {thread}: {}",
                    sentence(document, cause)
                ));
            }
            parts.join("   |   ")
        }
    };
    ui.add(Label::new(text).truncate());
}

/// Such as "Render took 34.00 ms instead of 6.00 ms".
fn sentence(document: &Document, cause: &Cause) -> String {
    let (time, usual) = (duration(cause.time), duration(cause.usual));
    match cause.work {
        Work::Outside => trf!(
            "{time} instead of {usual} outside of all bars: it waited, or did something that is not measured",
            "{time} statt {usual} außerhalb aller Balken: Es hat gewartet oder etwas \
                 getan, das nicht gemessen wird"
        ),
        Work::Zones {
            name,
            count,
            usual_count,
            ..
        } => {
            let name = &document.label(name).text;
            if cause.usual == 0 {
                trf!(
                    "{name} took {time} and is usually not there",
                    "{name} dauerte {time} und kommt sonst nicht vor"
                )
            } else if usual_count > 0 && count > usual_count.saturating_mul(3) / 2 {
                trf!(
                    "{name} ran {count} times instead of {usual_count} and took {time} instead of {usual}",
                    "{name} lief {count}-mal statt {usual_count}-mal und dauerte {time} statt \
                         {usual}"
                )
            } else {
                trf!(
                    "{name} took {time} instead of {usual}",
                    "{name} dauerte {time} statt {usual}"
                )
            }
        }
    }
}
