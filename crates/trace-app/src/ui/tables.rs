//! The tables in the analysis panel: the top 10 and the comparison of two frames.

use egui::{
    Align, Color32, Label, Pos2, Rect, Response, RichText, Role, Sense, TextStyle, TextWrapMode,
    Ui, WidgetInfo, WidgetText, pos2, vec2,
};
use trace_core::stats::{Consumer, Difference};

use super::look;
use crate::analysis::{Analysis, FrameRef, ROWS};
use crate::document::{Document, Label as Name};
use crate::format::duration;
use crate::language::{decimal, tr, trf};
use crate::state::{Action, State};

/// Low enough that ten rows fit into the panel.
pub(super) const ROW_HEIGHT: f32 = 16.0;
/// Space on the right for the scroll bar.
const SCROLL_BAR_WIDTH: f32 = 10.0;
/// Space between two columns.
const GAP: f32 = 12.0;
/// Width of a column with a duration.
pub(super) const TIME_WIDTH: f32 = 78.0;

/// The names that took the most time.
pub(super) fn top(
    _state: &State,
    document: &Document,
    analysis: &Analysis,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    if analysis.top.is_empty() {
        ui.weak(tr!(
            "Nothing was measured in this time.",
            "In dieser Zeit wurde nichts gemessen."
        ));
        return;
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let (row, _) = add_row(ui, Sense::hover());
    let columns = TopColumns::new(row);
    let (left, right) = (Align::Min, Align::Max);
    let name = columns.name.union(columns.bar);
    for (rect, align, title, help) in [
        (
            name,
            left,
            tr!("Name", "Name"),
            tr!(
                "Click a row to see the longest one in the timeline",
                "Klicke auf eine Zeile, um den längsten Balken im Zeitverlauf zu sehen"
            ),
        ),
        (
            columns.own,
            right,
            tr!("Own time", "Eigene Zeit"),
            tr!(
                "Own time: without the zones inside. All threads are added up",
                "Eigene Zeit: ohne die Zonen darin. Alle Threads zusammengezählt"
            ),
        ),
        (
            columns.share,
            right,
            tr!("Share", "Anteil"),
            tr!(
                "How much of the own time of all names together this is",
                "Wie viel das von der eigenen Zeit aller Namen zusammen ist"
            ),
        ),
        (
            columns.total,
            right,
            tr!("Total time", "Ganze Zeit"),
            tr!(
                "Total time: with the zones inside",
                "Ganze Zeit: mit den Zonen darin"
            ),
        ),
        (
            columns.count,
            right,
            tr!("Count", "Anzahl"),
            tr!("How often it ran", "Wie oft es lief"),
        ),
    ] {
        header(ui, rect, align, title, help);
    }

    // The first one took the longest.
    let scale = analysis.top.first().map_or(0, |first| first.self_time);
    for (consumer, longest) in analysis.top.iter().zip(&analysis.longest) {
        let share = percent(consumer.self_time, analysis.self_time);
        let response = top_row(ui, document, consumer, scale, share);
        if response.clicked()
            && let Some(id) = *longest
        {
            actions.push(Action::Reveal(id));
        }
    }
    match analysis.top.len().saturating_sub(ROWS) {
        0 => {}
        1 => _ = ui.weak(tr!("… and 1 more name", "… und 1 weiterer Name")),
        more => {
            _ = ui.weak(trf!(
                "… and {more} more names",
                "… und {more} weitere Namen"
            ))
        }
    }
}

fn top_row(
    ui: &mut Ui,
    document: &Document,
    consumer: &Consumer,
    scale: u64,
    share: f64,
) -> Response {
    let (row, response) = add_row(ui, Sense::click());
    if response.hovered() || response.has_focus() {
        let color = ui.visuals().widgets.hovered.weak_bg_fill;
        ui.painter().rect_filled(row, 0.0, color);
    }
    let columns = TopColumns::new(row);
    let label = document.label(consumer.name);
    let own = duration(consumer.self_time);
    let share = decimal(format!("{share:.1} %"));
    let total = duration(consumer.total);
    let count = consumer.count.to_string();
    response.widget_info(|| {
        let text = trf!(
            "{}: own time {own}, share {share}, total time {total}, count {count}",
            "{}: eigene Zeit {own}, Anteil {share}, ganze Zeit {total}, Anzahl {count}",
            label.text
        );
        WidgetInfo::labeled(Role::Button, true, text)
    });

    name_cell(ui, columns.name, label);
    bar(ui, columns.bar, consumer.self_time, scale, label.color);
    for (rect, text) in [
        (columns.own, own),
        (columns.share, share),
        (columns.total, total),
        (columns.count, count),
    ] {
        cell(ui, rect, Align::Max, text, ui.visuals().text_color());
    }
    response.on_hover_text_at_pointer(trf!(
        "{}\nClick to show the longest one",
        "{}\nKlicke, um den längsten zu sehen",
        label.text
    ))
}

/// The selected frame next to another one.
pub(super) fn compare(
    state: &State,
    document: &Document,
    analysis: &Analysis,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    let chosen = |frame: Option<FrameRef>| {
        let frame = frame?;
        Some((frame, document.frame(frame)?.range.duration()))
    };
    let first = chosen(state.question.frame);
    let (Some(first), Some(second)) = (first, chosen(state.question.other)) else {
        help(first.is_some(), analysis, ui, actions);
        return;
    };
    let titles = [first, second]
        .map(|(frame, time)| format!("{} ({})", document.frame_title(frame), duration(time)));

    ui.horizontal(|ui| {
        if ui.button(tr!("Swap", "Tauschen")).clicked() {
            actions.push(Action::SelectFrame(Some(second.0)));
            actions.push(Action::CompareWith(Some(first.0)));
        }
        if ui
            .button(tr!("Stop comparing", "Vergleich beenden"))
            .clicked()
        {
            actions.push(Action::CompareWith(None));
        }
        let (text, color) = difference(ui, first.1, second.1);
        let word = match first.1.cmp(&second.1) {
            std::cmp::Ordering::Less => tr!(" faster", " schneller"),
            std::cmp::Ordering::Equal => "",
            std::cmp::Ordering::Greater => tr!(" slower", " langsamer"),
        };
        ui.label(RichText::new(text + word).color(color).strong());
        let text = trf!(
            "{} compared with {}",
            "{} verglichen mit {}",
            titles[0],
            titles[1]
        );
        ui.add(Label::new(text).truncate());
    });

    if analysis.differences.is_empty() {
        ui.weak(tr!(
            "Nothing was measured in these two frames.",
            "In diesen beiden Bildern wurde nichts gemessen."
        ));
        return;
    }
    ui.spacing_mut().item_spacing.y = 0.0;
    let (row, _) = add_row(ui, Sense::hover());
    let columns = CompareColumns::new(row);
    let own_time = tr!(
        "Own time in this frame: without the zones inside. All threads are added up",
        "Eigene Zeit in diesem Bild: ohne die Zonen darin. Alle Threads zusammengezählt"
    );
    let help = tr!(
        "How much more (+) or less (−) time the selected frame needed",
        "Wie viel mehr (+) oder weniger (−) Zeit das gewählte Bild brauchte"
    );
    header(
        ui,
        columns.name,
        Align::Min,
        tr!("Name", "Name"),
        tr!("What was measured", "Was gemessen wurde"),
    );
    header(ui, columns.first, Align::Min, &titles[0], own_time);
    header(ui, columns.second, Align::Min, &titles[1], own_time);
    header(
        ui,
        columns.difference,
        Align::Max,
        tr!("Difference", "Unterschied"),
        help,
    );

    let shown = analysis.differences.iter().take(ROWS);
    let longest = shown.clone().map(|row| row.first.max(row.second)).max();
    for difference in shown {
        compare_row(ui, document, difference, longest.unwrap_or(0));
    }
}

fn compare_row(ui: &mut Ui, document: &Document, row: &Difference, scale: u64) {
    let (rect, response) = add_row(ui, Sense::hover());
    let columns = CompareColumns::new(rect);
    let label = document.label(row.name);
    let times = [row.first, row.second].map(duration);
    let (text, color) = difference(ui, row.first, row.second);
    response.widget_info(|| {
        let text = trf!(
            "{}: {} and {}, {text}",
            "{}: {} und {}, {text}",
            label.text,
            times[0],
            times[1]
        );
        WidgetInfo::labeled(Role::Label, true, text)
    });

    name_cell(ui, columns.name, label);
    let sides = [(columns.first, row.first), (columns.second, row.second)];
    for ((rect, time), text) in sides.into_iter().zip(times) {
        let [space, number] = split_right(rect, [TIME_WIDTH]);
        bar(ui, space, time, scale, label.color);
        cell(ui, number, Align::Max, text, ui.visuals().text_color());
    }
    cell(ui, columns.difference, Align::Max, text, color);
    response.on_hover_text_at_pointer(&label.text);
}

/// Explains how to choose two frames, and offers to do it.
fn help(selected: bool, analysis: &Analysis, ui: &mut Ui, actions: &mut Vec<Action>) {
    let Some((first, typical)) = analysis.suggestion else {
        ui.label(tr!(
            "Comparing needs at least two frames, and this trace does not have them.",
            "Zum Vergleichen braucht es mindestens zwei Bilder. Diese Aufnahme hat sie \
             nicht."
        ));
        return;
    };
    ui.label(if selected {
        tr!(
            "Shift+click another bar in the frame chart at the top to compare it with this frame.",
            "Klicke mit gedrückter Umschalttaste auf eine andere Säule ganz oben, um sie \
             mit diesem Bild zu vergleichen."
        )
    } else {
        tr!(
            "Click a bar in the frame chart at the top to select a frame, then Shift+click another \
             one to compare them.",
            "Klicke auf eine Säule ganz oben, um ein Bild zu wählen. Klicke dann mit \
             gedrückter Umschalttaste auf eine andere, um beide zu vergleichen."
        )
    });
    ui.add_space(4.0);
    let button = if selected {
        tr!(
            "Compare with a typical frame",
            "Mit einem typischen Bild vergleichen"
        )
    } else {
        tr!(
            "Compare the longest with a typical frame",
            "Das längste mit einem typischen Bild vergleichen"
        )
    };
    let button = ui.button(button);
    if button
        .on_hover_text(tr!(
            "Typical: about half of all frames are faster, half are slower",
            "Typisch: Etwa die Hälfte aller Bilder ist schneller, die Hälfte langsamer"
        ))
        .clicked()
    {
        if !selected {
            actions.push(Action::SelectFrame(Some(first)));
        }
        actions.push(Action::CompareWith(Some(typical)));
    }
}

/// How much longer `first` is than `second`, with a sign, and in which colour to show it.
pub(super) fn difference(ui: &Ui, first: u64, second: u64) -> (String, Color32) {
    let size = duration(first.abs_diff(second));
    match first.cmp(&second) {
        std::cmp::Ordering::Less => (format!("−{size}"), look::colors(ui).good),
        std::cmp::Ordering::Equal => (
            tr!("Same", "Gleich").to_owned(),
            ui.visuals().weak_text_color(),
        ),
        std::cmp::Ordering::Greater => (format!("+{size}"), look::colors(ui).bad),
    }
}

fn percent(part: u64, whole: f64) -> f64 {
    if whole > 0.0 {
        part as f64 / whole * 100.0
    } else {
        0.0
    }
}

/// Where the columns of the top 10 are.
struct TopColumns {
    name: Rect,
    bar: Rect,
    own: Rect,
    share: Rect,
    total: Rect,
    count: Rect,
}

impl TopColumns {
    fn new(row: Rect) -> Self {
        let widths = [TIME_WIDTH, 56.0, TIME_WIDTH, 76.0];
        let [rest, own, share, total, count] = split_right(row, widths);
        let [name, bar] = split_right(rest, [rest.width() * 0.6]);
        Self {
            name,
            bar,
            own,
            share,
            total,
            count,
        }
    }
}

/// Where the columns of the comparison are.
struct CompareColumns {
    name: Rect,
    first: Rect,
    second: Rect,
    difference: Rect,
}

impl CompareColumns {
    fn new(row: Rect) -> Self {
        let [rest, difference] = split_right(row, [TIME_WIDTH + 10.0]);
        let side = rest.width() * 0.36;
        let [name, first, second] = split_right(rest, [side, side]);
        Self {
            name,
            first,
            second,
            difference,
        }
    }
}

/// Cuts columns of these widths off the right side. The first result is what remains.
pub(super) fn split_right<const N: usize, const M: usize>(
    row: Rect,
    widths: [f32; N],
) -> [Rect; M] {
    const { assert!(M == N + 1) };
    let mut columns = [row; M];
    let mut right = row.right();
    for (index, width) in widths.into_iter().enumerate().rev() {
        columns[index + 1].max.x = right;
        columns[index + 1].min.x = (right - width).max(row.left());
        right = (right - width - GAP).max(row.left());
    }
    columns[0].max.x = right;
    columns
}

pub(super) fn add_row(ui: &mut Ui, sense: Sense) -> (Rect, Response) {
    let width = (ui.available_width() - SCROLL_BAR_WIDTH).max(0.0);
    ui.allocate_exact_size(vec2(width, ROW_HEIGHT), sense)
}

/// The title of a column, which explains itself under the pointer.
pub(super) fn header(ui: &mut Ui, rect: Rect, align: Align, title: &str, help: &str) {
    let id = ui.next_auto_id();
    ui.skip_ahead_auto_ids(1);
    let response = ui.interact(rect, id, Sense::hover());
    response.widget_info(|| WidgetInfo::labeled(Role::Label, true, title));
    cell(ui, rect, align, title, ui.visuals().weak_text_color());
    response.on_hover_text(help);
}

/// One line of text, shortened to fit.
pub(super) fn cell(ui: &Ui, rect: Rect, align: Align, text: impl Into<WidgetText>, color: Color32) {
    let wrap = Some(TextWrapMode::Truncate);
    let galley = text
        .into()
        .into_galley(ui, wrap, rect.width(), TextStyle::Body);
    let x = match align {
        Align::Max => rect.right() - galley.size().x,
        Align::Min | Align::Center => rect.left(),
    };
    let pos = pos2(x, rect.center().y - galley.size().y / 2.0);
    ui.painter().galley(pos, galley, color);
}

/// A name with a square in its colour.
fn name_cell(ui: &Ui, rect: Rect, name: &Name) {
    const SIZE: f32 = 10.0;
    let center = pos2(rect.left() + SIZE / 2.0, rect.center().y);
    let square = Rect::from_center_size(center, vec2(SIZE, SIZE));
    ui.painter().rect_filled(square, 0.0, name.color);
    let left = (square.right() + 6.0).min(rect.right());
    let text = Rect::from_min_max(Pos2::new(left, rect.top()), rect.max);
    cell(ui, text, Align::Min, &name.text, ui.visuals().text_color());
}

/// A bar that fills the whole width when `time` is `scale`.
fn bar(ui: &Ui, rect: Rect, time: u64, scale: u64, color: Color32) {
    if time == 0 {
        return;
    }
    let part = time as f64 / scale.max(1) as f64;
    // At least one pixel, so that short times do not look like zero.
    let width = (rect.width() * part.min(1.0) as f32).max(1.0);
    let size = vec2(width, ROW_HEIGHT - 4.0);
    let bar = Rect::from_min_size(rect.min + vec2(0.0, 2.0), size);
    ui.painter().rect_filled(bar, 0.0, color);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analysis::Question;
    use crate::headless::Headless;
    use trace_core::TraceBuilder;
    use trace_format::{
        Chunk, Ending, Event, EventBlock, EventKind, StringDef, StringId, ThreadId, Timestamp,
    };

    fn state(program: &Headless) -> &State {
        &program.app.state
    }

    fn document(program: &Headless) -> &Document {
        state(program).document.as_ref().unwrap()
    }

    fn analysis(program: &Headless) -> &Analysis {
        state(program).analysis.as_ref().unwrap()
    }

    fn press(program: &mut Headless, label: &str) {
        let button = program.button(label);
        program.click(button.unwrap_or_else(|| panic!("no button {label}")), 1);
        program.wait();
    }

    fn shows(program: &Headless, text: &str) -> bool {
        program.texts().iter().any(|shown| shown.contains(text))
    }

    /// Clicks the row of a name in the top 10.
    fn click_name(program: &mut Headless, name: &str) {
        let start = format!("{name}: own time");
        let mut texts = program.texts().into_iter();
        let row = texts.find(|text| text.starts_with(&start));
        let row = row.unwrap().to_owned();
        press(program, &row);
    }

    fn with_demo() -> Headless {
        let mut program = Headless::new(vec2(1000.0, 700.0), 1.0);
        press(&mut program, "Load demo");
        program
    }

    /// Opens a trace with events of one thread. Zones begin with a name and end without.
    fn with_events(events: &[(u64, EventKind)]) -> Headless {
        let mut builder = TraceBuilder::default();
        let names = ["Frame", "Work", "Rest"].iter().zip(0..);
        let strings = names.map(|(text, id)| StringDef {
            id: StringId(id),
            text: (*text).to_owned(),
            color: None,
        });
        let events = events.iter().map(|&(time, kind)| Event {
            time: Timestamp(time),
            kind,
        });
        let block = EventBlock {
            thread: ThreadId(0),
            dropped: 0,
            events: events.collect(),
        };
        builder.add(Chunk::Strings(strings.collect())).unwrap();
        builder.add(Chunk::Events(block)).unwrap();
        let document = Document::new("Test".to_owned(), builder.finish(Ending::Clean));
        let mut program = Headless::new(vec2(1000.0, 700.0), 1.0);
        let loaded = Action::Loaded(0, Ok(document.into()));
        assert!(program.app.state.apply(loaded).is_none());
        program.wait();
        program
    }

    const MARK: EventKind = EventKind::FrameMark { name: StringId(0) };
    const WORK: EventKind = EventKind::ZoneBegin { name: StringId(1) };
    const REST: EventKind = EventKind::ZoneBegin { name: StringId(2) };
    const END: EventKind = EventKind::ZoneEnd;

    #[test]
    fn the_top_10_lists_own_time_and_share() {
        let events = [(0, WORK), (100, REST), (400, END), (1_000, END)];
        let mut program = with_events(&events);
        press(&mut program, "Top 10");
        for text in [
            "Work: own time 700 ns, share 70.0 %, total time 1.0 µs, count 1",
            "Rest: own time 300 ns, share 30.0 %, total time 300 ns, count 1",
            "Own time",
        ] {
            assert!(shows(&program, text), "{text}: {:?}", program.texts());
        }
        assert!(!shows(&program, "more name"));
    }

    #[test]
    fn the_top_10_of_the_demo_shows_ten_names_and_counts_the_rest() {
        let mut program = with_demo();
        press(&mut program, "Top 10");
        let texts = program.texts();
        let rows = texts.iter().filter(|text| text.contains(": own time"));
        assert_eq!(rows.count(), ROWS);
        let more = analysis(&program).top.len() - ROWS;
        assert!(shows(&program, &format!("… and {more} more name")));
    }

    #[test]
    fn a_click_on_a_name_shows_its_longest_zone() {
        let mut program = with_demo();
        press(&mut program, "Top 10");
        click_name(&mut program, "Shadows");
        let zones = |program: &Headless| -> Vec<_> {
            let trace = &document(program).trace;
            let zones = trace.threads.iter().flat_map(|thread| &thread.zones);
            zones
                .filter(|zone| trace.name(zone.name).text == "Shadows")
                .cloned()
                .collect()
        };
        let longest = zones(&program).iter().map(|zone| zone.duration()).max();
        let pinned = state(&program).pinned.unwrap();
        let zone = document(&program).zone(pinned).unwrap().1.clone();
        assert!(zones(&program).contains(&zone));
        assert_eq!(Some(zone.duration()), longest);
        // It fills most of the timeline.
        let view = state(&program).view;
        let width = view.x_of(zone.end) - view.x_of(zone.start);
        assert!(width > state(&program).width * 0.8, "{width}");
    }

    #[test]
    fn two_frames_are_compared_with_a_few_clicks() {
        let mut program = with_demo();
        press(&mut program, "Compare");
        assert!(shows(&program, "Click a bar in the frame chart"));
        press(&mut program, "Compare the longest with a typical frame");
        let question = state(&program).question;
        let (Some(first), Some(second)) = (question.frame, question.other) else {
            panic!("no frames")
        };
        let time = |frame| document(&program).frame(frame).unwrap().range.duration();
        let more = duration(time(first) - time(second));
        assert!(shows(&program, &format!("+{more} slower")));
        assert!(shows(&program, &document(&program).frame_title(second)));
        let largest = analysis(&program).differences[0];
        let name = &document(&program).label(largest.name).text;
        let row = format!(
            "{name}: {} and {}, +{}",
            duration(largest.first),
            duration(largest.second),
            duration(largest.first - largest.second)
        );
        assert!(shows(&program, &row), "{row}: {:?}", program.texts());

        press(&mut program, "Swap");
        let swapped = Question {
            range: None,
            frame: Some(second),
            other: Some(first),
        };
        assert_eq!(state(&program).question, swapped);
        assert!(shows(&program, &format!("−{more} faster")));

        press(&mut program, "Stop comparing");
        assert_eq!(state(&program).question.other, None);
        assert!(shows(&program, "Shift+click another bar"));
        press(&mut program, "Compare with a typical frame");
        let question = state(&program).question;
        assert_eq!(question.frame, Some(second));
        assert!(question.other.is_some_and(|other| other != second));
        assert!(shows(&program, "Stop comparing"));
    }

    #[test]
    fn frames_without_a_duration_and_endless_ones_can_be_compared() {
        let end = u64::MAX;
        let events = [(0, MARK), (0, WORK), (0, END), (0, MARK), (0, REST)];
        let events = [&events[..], &[(end, END), (end, MARK)]].concat();
        let mut program = with_events(&events);
        press(&mut program, "Compare");
        press(&mut program, "Compare the longest with a typical frame");
        assert!(shows(&program, " slower"), "{:?}", program.texts());
        press(&mut program, "Swap");
        assert!(shows(&program, " faster"));
        press(&mut program, "Top 10");
        assert!(shows(&program, "Nothing was measured in this time"));
        press(&mut program, "Use whole trace");
        assert!(shows(&program, "Work: own time 0 ns, share 0.0 %"));
        assert!(shows(&program, "share 100.0 %"));
        click_name(&mut program, "Rest");
        click_name(&mut program, "Work");
        assert!(state(&program).pinned.is_some());
    }

    #[test]
    fn a_trace_without_zones_or_frames_is_explained() {
        let mut program = with_events(&[(0, MARK), (10, MARK)]);
        press(&mut program, "Top 10");
        assert!(shows(&program, "Nothing was measured"));
        press(&mut program, "Compare");
        assert!(shows(&program, "needs at least two frames"));
    }

    #[test]
    fn a_narrow_window_is_no_problem() {
        let mut program = with_demo();
        press(&mut program, "Top 10");
        program.resize(vec2(150.0, 700.0), 1.0);
        program.resize(vec2(1000.0, 700.0), 1.0);
        press(&mut program, "Compare");
        press(&mut program, "Compare the longest with a typical frame");
        program.resize(vec2(150.0, 700.0), 1.0);
        assert!(shows(&program, "Difference"));
    }
}
