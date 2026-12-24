//! The page that compares the shown recording with an earlier one.

use std::cmp::Ordering;

use egui::{Align, Color32, Label, Rect, RichText, Role, ScrollArea, Sense, Ui, WidgetInfo};
use trace_core::changes::{Change, Changes, FrameChange, Unit};

use super::tables::{TIME_WIDTH, add_row, cell, difference, header, split_right};
use crate::document::Document;
use crate::format::{duration, one_line};
use crate::state::{Action, State, Work};

/// How many names the table shows.
const ROWS: usize = 50;
/// Changes below this part of the time before are normal from run to run, so they have no colour.
const NOISE: f64 = 0.02;

pub(super) fn show(state: &State, document: &Document, ui: &mut Ui, actions: &mut Vec<Action>) {
    let comparison = &state.comparison;
    ui.horizontal(|ui| {
        if ui
            .button("Open earlier recording…")
            .on_hover_text("Compare what is shown with a file")
            .clicked()
        {
            actions.push(Action::PickBefore);
        }
        if !state.shows_before()
            && ui
                .button("Keep to compare")
                .on_hover_text("Remember what is shown now, and compare the next recording with it")
                .clicked()
        {
            actions.push(Action::KeepAsBefore);
        }
        if comparison.before.is_some() && ui.button("Forget").clicked() {
            actions.push(Action::ForgetBefore);
        }
        let title = match &comparison.before {
            _ if comparison.work == Work::Loading => "Loading…".to_owned(),
            Some(before) => format!("Before: {}", title(before)),
            None => return,
        };
        // Last, because file names can be longer than the window.
        ui.add(Label::new(RichText::new(title).strong()).truncate());
    });
    if state.shows_before() {
        ui.label("This recording is kept. Now open or record the newer one to see what changed.");
    } else if let Some(changes) = &comparison.changes {
        table(changes, document, ui, actions);
    } else if comparison.before.is_some() {
        ui.weak("Calculating…");
    } else if comparison.work == Work::Nothing {
        ui.label(
            "See what became faster or slower between two recordings of your program. Open the \
             earlier recording, or keep this one and record again.",
        );
    }
}

/// The length tells recordings with the same title apart.
fn title(document: &Document) -> String {
    let length = duration(document.trace.range().duration());
    format!("{} ({length})", document.title)
}

fn table(changes: &Changes, document: &Document, ui: &mut Ui, actions: &mut Vec<Action>) {
    if let Some(frames) = &changes.frames {
        frame_times(frames, ui);
    }
    if changes.names.is_empty() {
        ui.weak("Nothing was measured in these recordings.");
        return;
    }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let (row, _) = add_row(ui, Sense::hover());
        let columns = Columns::new(row);
        let after = format!("Average own time in {}", title(document));
        for (rect, align, title, help) in [
            (
                columns.name,
                Align::Min,
                "Name",
                "Click a row to highlight this name",
            ),
            (
                columns.unit,
                Align::Min,
                "Average per",
                "Recordings are not equally long, so the times are averages",
            ),
            (
                columns.before,
                Align::Max,
                "Before",
                "Own time: without the zones inside",
            ),
            (columns.after, Align::Max, "After", &after),
            (
                columns.difference,
                Align::Max,
                "Difference",
                "How much more (+) or less (−) time it needs now",
            ),
            (
                columns.percent,
                Align::Max,
                "Change",
                "Compared with before",
            ),
        ] {
            header(ui, rect, align, title, help);
        }
        for change in changes.names.iter().take(ROWS) {
            row_of(change, ui, actions);
        }
        match changes.names.len().saturating_sub(ROWS) {
            0 => {}
            1 => _ = ui.weak("… and 1 more name"),
            more => _ = ui.weak(format!("… and {more} more names")),
        }
    });
}

/// How the frame times have changed, in one line.
fn frame_times(frames: &FrameChange, ui: &mut Ui) {
    let (before, after) = (&frames.before, &frames.after);
    ui.horizontal(|ui| {
        ui.strong("Frame times");
        for (name, before, after) in [
            ("typical", before.p50, after.p50),
            ("longest", before.max, after.max),
        ] {
            let (text, color) = change_of(ui, before, after);
            let times = format!("{name} {} → {}", duration(before), duration(after));
            ui.label(times);
            ui.colored_label(color, text);
        }
        let name = RichText::new(one_line(&frames.name)).weak();
        ui.add(Label::new(name).truncate());
    });
}

fn row_of(change: &Change, ui: &mut Ui, actions: &mut Vec<Action>) {
    let (row, response) = add_row(ui, Sense::click());
    if response.hovered() || response.has_focus() {
        let color = ui.visuals().widgets.hovered.weak_bg_fill;
        ui.painter().rect_filled(row, 0.0, color);
    }
    let columns = Columns::new(row);
    let name = one_line(&change.name);
    let unit = match &change.unit {
        Unit::Frame(name) => one_line(name),
        Unit::Second => "second".to_owned(),
    };
    let [before, after] = [change.before, change.after].map(duration);
    let (text, color) = change_of(ui, change.before, change.after);
    let percent = percent(change);
    response.widget_info(|| {
        let text = format!("{name}: {before} before, {after} after, {text}, {percent}, per {unit}");
        WidgetInfo::labeled(Role::Button, true, text)
    });
    let normal = ui.visuals().text_color();
    for (rect, align, text, color) in [
        (columns.name, Align::Min, name.clone(), normal),
        (
            columns.unit,
            Align::Min,
            unit,
            ui.visuals().weak_text_color(),
        ),
        (columns.before, Align::Max, before, normal),
        (columns.after, Align::Max, after, normal),
        (columns.difference, Align::Max, text, color),
        (columns.percent, Align::Max, percent, color),
    ] {
        cell(ui, rect, align, text, color);
    }
    if response.clicked() {
        actions.push(Action::Search(change.name.clone()));
    }
    response.on_hover_text_at_pointer(format!("{name}\nClick to highlight it in the timeline"));
}

/// The difference with a sign, and in which colour to show it.
fn change_of(ui: &Ui, before: u64, after: u64) -> (String, Color32) {
    let (text, color) = difference(ui, after, before);
    let noise = (before.abs_diff(after) as f64) < before as f64 * NOISE;
    let weak = ui.visuals().weak_text_color();
    (text, if noise { weak } else { color })
}

/// The change relative to the time before.
fn percent(change: &Change) -> String {
    let (before, after) = (change.before as f64, change.after as f64);
    match change.after.cmp(&change.before) {
        Ordering::Equal => String::new(),
        _ if change.before == 0 => "new".to_owned(),
        _ if change.after == 0 => "gone".to_owned(),
        // From here on a factor is easier to understand.
        Ordering::Greater if after >= 10.0 * before => format!("×{:.0}", after / before),
        Ordering::Greater => format!("+{:.1} %", (after / before - 1.0) * 100.0),
        Ordering::Less => format!("−{:.1} %", (1.0 - after / before) * 100.0),
    }
}

/// Where the columns are.
struct Columns {
    name: Rect,
    unit: Rect,
    before: Rect,
    after: Rect,
    difference: Rect,
    percent: Rect,
}

impl Columns {
    fn new(row: Rect) -> Self {
        let widths = [90.0, TIME_WIDTH, TIME_WIDTH, TIME_WIDTH, 64.0];
        let [name, unit, before, after, difference, percent] = split_right(row, widths);
        Self {
            name,
            unit,
            before,
            after,
            difference,
            percent,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn changes_are_shown_as_percent_factor_or_words() {
        let text = |before, after| {
            percent(&Change {
                name: String::new(),
                unit: Unit::Second,
                before,
                after,
            })
        };
        assert_eq!(text(200, 250), "+25.0 %");
        assert_eq!(text(200, 150), "−25.0 %");
        assert_eq!(text(200, 2_400), "×12");
        assert_eq!(text(0, 5), "new");
        assert_eq!(text(5, 0), "gone");
        assert_eq!(text(0, 0), "");
    }

    #[test]
    fn small_changes_have_no_colour() {
        egui::__run_test_ui(|ui| {
            let weak = ui.visuals().weak_text_color();
            assert_eq!(change_of(ui, 1_000, 1_019).1, weak);
            assert_eq!(change_of(ui, 1_000, 981).1, weak);
            assert_ne!(change_of(ui, 1_000, 1_020).1, weak);
            assert_ne!(change_of(ui, 1_000, 980).1, change_of(ui, 1_000, 1_020).1);
            assert_ne!(change_of(ui, 0, 1).1, weak);
        });
    }
}
