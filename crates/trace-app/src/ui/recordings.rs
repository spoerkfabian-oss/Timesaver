//! The page with what programs have kept of their last seconds, for example after a crash.

use egui::{Align, Button, Rect, Role, ScrollArea, Sense, Ui, WidgetInfo};

use super::look;
use super::tables::{ROW_HEIGHT, TIME_WIDTH, add_row, cell, header, split_right};
use crate::format::size;
use crate::language::{tr, trf};
use crate::recordings::{Entry, Reason};
use crate::state::{Action, Recordings};

pub(super) fn show(page: &Recordings, ui: &mut Ui, actions: &mut Vec<Action>) {
    let area = look::top_area(ui).outer_margin(0.0);
    area.show(ui, |ui| {
        ui.set_min_size(ui.available_size());
        ui.horizontal(|ui| {
            ui.strong(tr!("Recordings", "Aufnahmen"));
            ui.weak(tr!(
                "The last seconds before a program crashed, and the worst stutters.",
                "Die letzten Sekunden vor einem Absturz und die schlimmsten Ruckler."
            ));
            if ui
                .button(tr!("Close", "Schließen"))
                .on_hover_text(tr!("Esc key", "Taste Esc"))
                .clicked()
            {
                actions.push(Action::CloseRecordings);
            }
        });
        match &page.list {
            None => {
                ui.weak(tr!("Looking…", "Wird gesucht …"));
            }
            Some(list) if list.is_empty() => {
                ui.weak(tr!(
                    "There are none: no program with crash memory has crashed, and none has \
                         stuttered while it was measured in the background.",
                    "Es gibt keine: Kein Programm mit Absturz-Gedächtnis ist abgestürzt, und \
                         keines hat geruckelt, während es im Hintergrund gemessen wurde."
                ));
            }
            Some(list) => table(list, page.asking, ui, actions),
        }
    });
}

fn table(list: &[Entry], asking: Option<usize>, ui: &mut Ui, actions: &mut Vec<Action>) {
    if let Some(entry) = asking.and_then(|position| list.get(position)) {
        ui.horizontal(|ui| {
            ui.label(trf!(
                "Delete the recording of {} ({})?",
                "Die Aufnahme von {} löschen ({})?",
                entry.program,
                entry.age
            ));
            if ui.button(tr!("Delete it", "Löschen")).clicked() {
                actions.push(Action::DeleteRecording);
            }
            if ui.button(tr!("Keep it", "Behalten")).clicked() {
                actions.push(Action::AskDelete(None));
            }
        });
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let (row, _) = add_row(ui, Sense::hover());
    let columns = Columns::new(row);
    let (left, right) = (Align::Min, Align::Max);
    for (rect, align, title, help) in [
        (
            columns.program,
            left,
            tr!("Program", "Programm"),
            tr!(
                "Click a row to see it",
                "Klicke auf eine Zeile, um sie zu sehen"
            ),
        ),
        (
            columns.reason,
            left,
            tr!("Why", "Warum"),
            tr!("Why there is a recording", "Warum es eine Aufnahme gibt"),
        ),
        (
            columns.age,
            left,
            tr!("When", "Wann"),
            tr!(
                "When the program wrote it",
                "Wann das Programm sie geschrieben hat"
            ),
        ),
        (
            columns.size,
            right,
            tr!("Size", "Größe"),
            tr!("How much space it takes", "Wie viel Platz sie braucht"),
        ),
    ] {
        header(ui, rect, align, title, help);
    }
    ScrollArea::vertical()
        .id_salt("recordings")
        .auto_shrink(false)
        .show_rows(ui, HEIGHT, list.len(), |ui, range| {
            for (position, entry) in list.iter().enumerate().take(range.end).skip(range.start) {
                row_of(position, entry, ui, actions);
            }
        });
}

/// Higher than in other tables, because there is a button in each row.
const HEIGHT: f32 = ROW_HEIGHT + 6.0;

fn row_of(position: usize, entry: &Entry, ui: &mut Ui, actions: &mut Vec<Action>) {
    let (row, response) = ui
        .push_id(("recording", entry.path()), |ui| {
            let width = ui.available_width() - 10.0;
            ui.allocate_exact_size(egui::vec2(width.max(0.0), HEIGHT), Sense::click())
        })
        .inner;
    if response.hovered() || response.has_focus() {
        let color = ui.visuals().widgets.hovered.weak_bg_fill;
        ui.painter().rect_filled(row, 0.0, color);
    }
    let normal = ui.visuals().text_color();
    let stutter;
    let (reason, color) = match entry.reason {
        Reason::Stutter(milliseconds) => {
            stutter = trf!("Stuttered, {milliseconds} ms", "Ruckler, {milliseconds} ms");
            (&*stutter, look::colors(ui).bad)
        }
        Reason::Running => (tr!("Still running", "Läuft noch"), look::colors(ui).good),
        Reason::Saved => (tr!("Kept by the program", "Vom Programm behalten"), normal),
        Reason::Crash => (
            tr!("Crashed or was killed", "Abgestürzt oder abgebrochen"),
            look::colors(ui).bad,
        ),
    };
    let size = size(entry.bytes());
    response.widget_info(|| {
        let text = format!("{}: {reason}, {}, {size}", entry.program, entry.age);
        WidgetInfo::labeled(Role::Button, true, text)
    });
    let columns = Columns::new(row);
    let (left, right) = (Align::Min, Align::Max);
    for (rect, align, text, color) in [
        (columns.program, left, &*entry.program, normal),
        (columns.reason, left, reason, color),
        (columns.age, left, &entry.age, normal),
        (columns.size, right, &size, normal),
    ] {
        cell(ui, rect, align, text, color);
    }
    let deletable = entry.reason != Reason::Running;
    let button = Button::new(tr!("Delete", "Löschen…")).small();
    let button = ui.add_enabled_ui(deletable, |ui| ui.put(columns.delete, button));
    if button.inner.clicked() {
        actions.push(Action::AskDelete(Some(position)));
    } else if response.clicked() {
        actions.push(Action::OpenRecording(position));
    }
}

/// Where the columns are.
struct Columns {
    program: Rect,
    reason: Rect,
    age: Rect,
    size: Rect,
    delete: Rect,
}

impl Columns {
    fn new(row: Rect) -> Self {
        let widths = [
            TIME_WIDTH * 2.0,
            TIME_WIDTH * 1.5,
            TIME_WIDTH,
            TIME_WIDTH * 0.8,
        ];
        let [program, reason, age, size, delete] = split_right(row, widths);
        Self {
            program,
            reason,
            age,
            size,
            delete,
        }
    }
}
