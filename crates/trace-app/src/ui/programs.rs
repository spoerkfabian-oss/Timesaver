//! The page with all programs of the live view, to watch them at the same time and to choose the
//! one that is shown.

use egui::{Align, Rect, Role, ScrollArea, Sense, Ui, WidgetInfo};
use trace_core::live::FrameLine;

use super::look;
use super::tables::{ROW_HEIGHT, TIME_WIDTH, add_row, cell, header, split_right};
use crate::format::{duration, one_line};
use crate::language::{tr, trf};
use crate::state::{Action, State};
use crate::stream::Program;

pub(super) fn show(state: &State, ui: &mut Ui, actions: &mut Vec<Action>) {
    ui.horizontal(|ui| {
        ui.strong(tr!("Programs", "Programme"));
        ui.weak(tr!(
            "Each is recorded by itself. The times are those of the last second.",
            "Jedes wird für sich aufgenommen. Die Zeiten sind die der letzten Sekunde."
        ));
    });
    if state.programs.list.is_empty() {
        ui.weak(tr!(
            "No program has connected yet.",
            "Es hat sich noch kein Programm verbunden."
        ));
        return;
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let (row, _) = add_row(ui, Sense::hover());
    let columns = Columns::new(row);
    let (left, right) = (Align::Min, Align::Max);
    for (rect, align, title, help) in [
        (
            columns.name,
            left,
            tr!("Program", "Programm"),
            tr!(
                "Click a row to see it",
                "Klicke auf eine Zeile, um es zu sehen"
            ),
        ),
        (
            columns.state,
            left,
            tr!("State", "Zustand"),
            tr!(
                "Live while the program is connected",
                "Live, solange das Programm verbunden ist"
            ),
        ),
        (
            columns.series,
            left,
            tr!("Frames", "Bilder"),
            tr!("What is measured", "Was gemessen wird"),
        ),
        (
            columns.typical,
            right,
            tr!("Typical", "Typisch"),
            tr!(
                "Half of them were faster (median)",
                "Die Hälfte davon war schneller (Median)"
            ),
        ),
        (
            columns.longest,
            right,
            tr!("Longest", "Längstes"),
            tr!("The slowest one", "Das langsamste"),
        ),
        (
            columns.spikes,
            right,
            tr!("Spikes", "Ruckler"),
            tr!(
                "How many took much longer than typical",
                "Wie viele viel länger als typisch dauerten"
            ),
        ),
        (
            columns.lost,
            right,
            tr!("Lost", "Verloren"),
            tr!(
                "Events lost since the program connected",
                "Ereignisse, die seit dem Verbinden verloren gingen"
            ),
        ),
    ] {
        header(ui, rect, align, title, help);
    }
    let list = &state.programs.list;
    let rows: Vec<_> = list
        .iter()
        .enumerate()
        .flat_map(|(position, program)| {
            let title = title(list, position);
            // A program without frames has a row too.
            let count = program.frames.len().max(1);
            (0..count).map(move |line| (program, title.clone(), line))
        })
        .collect();
    ScrollArea::vertical()
        .id_salt("programs")
        .auto_shrink(false)
        .show_rows(ui, ROW_HEIGHT, rows.len(), |ui, range| {
            for (program, title, line) in rows.get(range).unwrap_or(&[]) {
                row_of(state, program, title, *line, ui, actions);
            }
        });
}

/// Tells programs with the same name and build apart by a number.
fn title(list: &[Program], position: usize) -> String {
    let title = &list[position].title;
    match list[..position]
        .iter()
        .filter(|p| p.title == *title)
        .count()
    {
        0 => title.clone(),
        earlier => format!("{title} #{}", earlier + 1),
    }
}

fn row_of(
    state: &State,
    program: &Program,
    title: &str,
    line: usize,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    let frames = program.frames.get(line);
    let id = ("program", program.id, line);
    let (row, response) = ui.push_id(id, |ui| add_row(ui, Sense::click())).inner;
    let shown = state.programs.shown == Some(program.id);
    if shown {
        ui.painter()
            .rect_filled(row, 0.0, look::colors(ui).selected);
    } else if response.hovered() || response.has_focus() {
        let color = ui.visuals().widgets.hovered.weak_bg_fill;
        ui.painter().rect_filled(row, 0.0, color);
    }
    let (status, color) = match (&program.document, program.connected) {
        (None, _) => (
            tr!("Nothing yet", "Noch nichts"),
            look::colors(ui).highlight,
        ),
        (_, true) if state.live.is_some() => ("• Live", look::colors(ui).good),
        _ => (tr!("Ended", "Beendet"), ui.visuals().weak_text_color()),
    };
    let time = |of: fn(&FrameLine) -> u64| frames.map_or_else(dash, |line| duration(of(line)));
    let series = frames.map_or_else(dash, |line| one_line(&line.series));
    let (typical, longest) = (time(|line| line.median), time(|line| line.max));
    let spikes = frames.map_or(0, |line| line.spikes);
    response.widget_info(|| {
        let text = trf!(
            "{title}: {status}, {series}, typical {typical}, longest {longest}, {spikes} spikes",
            "{title}: {status}, {series}, typisch {typical}, längstes {longest}, {spikes} \
                 Ruckler"
        );
        WidgetInfo::labeled(Role::Button, true, text)
    });
    // Further lines of the same program say only what is different.
    let first = |text: &str| {
        if line == 0 {
            text.to_owned()
        } else {
            String::new()
        }
    };
    let normal = ui.visuals().text_color();
    let alarm = |count: u64| {
        if count > 0 {
            look::colors(ui).bad
        } else {
            normal
        }
    };
    let (left, right) = (Align::Min, Align::Max);
    let columns = Columns::new(row);
    for (rect, align, text, color) in [
        (columns.name, left, first(title), normal),
        (columns.state, left, first(status), color),
        (columns.series, left, series, normal),
        (columns.typical, right, typical, normal),
        (columns.longest, right, longest, normal),
        (
            columns.spikes,
            right,
            spikes.to_string(),
            alarm(spikes as u64),
        ),
        (
            columns.lost,
            right,
            program.dropped.to_string(),
            alarm(program.dropped),
        ),
    ] {
        cell(ui, rect, align, text, color);
    }
    if response.clicked() && !shown {
        actions.push(Action::ShowProgram(program.id));
    }
}

fn dash() -> String {
    "–".to_owned()
}

/// Where the columns are.
struct Columns {
    name: Rect,
    state: Rect,
    series: Rect,
    typical: Rect,
    longest: Rect,
    spikes: Rect,
    lost: Rect,
}

impl Columns {
    fn new(row: Rect) -> Self {
        let widths = [
            TIME_WIDTH,
            TIME_WIDTH * 1.5,
            TIME_WIDTH,
            TIME_WIDTH,
            TIME_WIDTH * 0.7,
            TIME_WIDTH * 0.7,
        ];
        let [name, state, series, typical, longest, spikes, lost] = split_right(row, widths);
        Self {
            name,
            state,
            series,
            typical,
            longest,
            spikes,
            lost,
        }
    }
}
