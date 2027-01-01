//! The page that compares the shown recording with an earlier one.

use std::cmp::Ordering;

use egui::{Align, Color32, Label, Rect, RichText, Role, ScrollArea, Sense, Ui, WidgetInfo};
use trace_core::changes::{Change, Changes, FrameChange, Unit};

use super::tables::{TIME_WIDTH, add_row, cell, difference, header, split_right};
use crate::document::Document;
use crate::format::{duration, one_line};
use crate::language::{decimal, tr, trf};
use crate::state::{Action, State, Work};

/// How many names the table shows.
const ROWS: usize = 50;
/// Changes below this part of the time before are normal from run to run, so they have no colour.
const NOISE: f64 = 0.02;

pub(super) fn show(state: &State, document: &Document, ui: &mut Ui, actions: &mut Vec<Action>) {
    let comparison = &state.comparison;
    ui.horizontal(|ui| {
        if ui
            .button(tr!("Open earlier recording…", "Frühere Aufnahme öffnen…"))
            .on_hover_text(tr!(
                "Compare what is shown with a file",
                "Das Gezeigte mit einer Datei vergleichen"
            ))
            .clicked()
        {
            actions.push(Action::PickBefore);
        }
        if !state.shows_before()
            && ui
                .button(tr!("Keep to compare", "Zum Vergleichen merken"))
                .on_hover_text(tr!(
                    "Remember what is shown now, and compare the next recording with it",
                    "Merkt sich das Gezeigte und vergleicht die nächste Aufnahme damit"
                ))
                .clicked()
        {
            actions.push(Action::KeepAsBefore);
        }
        if comparison.before.is_some() && ui.button(tr!("Forget", "Vergessen")).clicked() {
            actions.push(Action::ForgetBefore);
        }
        let title = match &comparison.before {
            _ if comparison.work == Work::Loading => tr!("Loading…", "Wird geladen …").to_owned(),
            Some(before) => trf!("Before: {}", "Vorher: {}", title(before)),
            None => return,
        };
        // Last, because file names can be longer than the window.
        ui.add(Label::new(RichText::new(title).strong()).truncate());
    });
    if state.shows_before() {
        ui.label(tr!(
            "This recording is kept. Now open or record the newer one to see what changed.",
            "Diese Aufnahme ist gemerkt. Öffne jetzt die neuere oder nimm sie auf, um zu \
             sehen, was sich geändert hat."
        ));
    } else if let Some(changes) = &comparison.changes {
        table(changes, document, ui, actions);
    } else if comparison.before.is_some() {
        ui.weak(tr!("Calculating…", "Wird berechnet …"));
    } else if comparison.work == Work::Nothing {
        ui.label(tr!(
            "See what became faster or slower between two recordings of your program. Open the \
                 earlier recording, or keep this one and record again.",
            "Sieh, was zwischen zwei Aufnahmen deines Programms schneller oder langsamer \
                 wurde. Öffne die frühere Aufnahme, oder merke dir diese und nimm noch einmal \
                 auf."
        ));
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
        ui.weak(tr!(
            "Nothing was measured in these recordings.",
            "In diesen Aufnahmen wurde nichts gemessen."
        ));
        return;
    }
    ScrollArea::vertical().auto_shrink(false).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 0.0;
        let (row, _) = add_row(ui, Sense::hover());
        let columns = Columns::new(row);
        let after = trf!(
            "Average own time in {}",
            "Eigene Zeit im Durchschnitt in {}",
            title(document)
        );
        for (rect, align, title, help) in [
            (
                columns.name,
                Align::Min,
                tr!("Name", "Name"),
                tr!(
                    "Click a row to highlight this name",
                    "Klicke auf eine Zeile, um diesen Namen hervorzuheben"
                ),
            ),
            (
                columns.unit,
                Align::Min,
                tr!("Average per", "Durchschnitt pro"),
                tr!(
                    "Recordings are not equally long, so the times are averages",
                    "Aufnahmen sind nicht gleich lang, darum sind die Zeiten Durchschnitte"
                ),
            ),
            (
                columns.before,
                Align::Max,
                tr!("Before", "Vorher"),
                tr!(
                    "Own time: without the zones inside",
                    "Eigene Zeit: ohne die Zonen darin"
                ),
            ),
            (columns.after, Align::Max, tr!("After", "Nachher"), &after),
            (
                columns.difference,
                Align::Max,
                tr!("Difference", "Unterschied"),
                tr!(
                    "How much more (+) or less (−) time it needs now",
                    "Wie viel mehr (+) oder weniger (−) Zeit es jetzt braucht"
                ),
            ),
            (
                columns.percent,
                Align::Max,
                tr!("Change", "Änderung"),
                tr!("Compared with before", "Verglichen mit vorher"),
            ),
        ] {
            header(ui, rect, align, title, help);
        }
        for change in changes.names.iter().take(ROWS) {
            row_of(change, ui, actions);
        }
        match changes.names.len().saturating_sub(ROWS) {
            0 => {}
            1 => _ = ui.weak(tr!("… and 1 more name", "… und 1 weiterer Name")),
            more => {
                _ = ui.weak(trf!(
                    "… and {more} more names",
                    "… und {more} weitere Namen"
                ))
            }
        }
    });
}

/// How the frame times have changed, in one line.
fn frame_times(frames: &FrameChange, ui: &mut Ui) {
    let (before, after) = (&frames.before, &frames.after);
    ui.horizontal(|ui| {
        ui.strong(tr!("Frame times", "Dauer der Bilder"));
        for (name, before, after) in [
            (tr!("typical", "typisch"), before.p50, after.p50),
            (tr!("longest", "längstes"), before.max, after.max),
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
        Unit::Second => tr!("second", "Sekunde").to_owned(),
    };
    let [before, after] = [change.before, change.after].map(duration);
    let (text, color) = change_of(ui, change.before, change.after);
    let percent = percent(change);
    response.widget_info(|| {
        let text = trf!(
            "{name}: {before} before, {after} after, {text}, {percent}, per {unit}",
            "{name}: {before} vorher, {after} nachher, {text}, {percent}, pro {unit}"
        );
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
    response.on_hover_text_at_pointer(trf!(
        "{name}\nClick to highlight it in the timeline",
        "{name}\nKlicke, um es im Zeitverlauf hervorzuheben"
    ));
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
        _ if change.before == 0 => tr!("new", "neu").to_owned(),
        _ if change.after == 0 => tr!("gone", "weg").to_owned(),
        // From here on a factor is easier to understand.
        Ordering::Greater if after >= 10.0 * before => format!("×{:.0}", after / before),
        Ordering::Greater => decimal(format!("+{:.1} %", (after / before - 1.0) * 100.0)),
        Ordering::Less => decimal(format!("−{:.1} %", (1.0 - after / before) * 100.0)),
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
