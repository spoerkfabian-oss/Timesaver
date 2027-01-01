//! The page with the limit for frames and the list of those that took longer.

use egui::{Align, DragValue, Rect, Role, ScrollArea, Sense, Ui, WidgetInfo};
use trace_core::frames::spike_limit;
use trace_format::FrameId;

use super::look;
use super::tables::{ROW_HEIGHT, TIME_WIDTH, add_row, cell, header, split_right};
use crate::analysis::FrameRef;
use crate::document::Document;
use crate::format::duration;
use crate::language::{tr, trf};
use crate::state::{Action, State};

const NS_PER_MS: f64 = 1e6;
/// The limits that can be set, in milliseconds.
const LOWEST: f64 = 0.001;
const HIGHEST: f64 = 3_600_000.0;

pub(super) fn show(state: &State, document: &Document, ui: &mut Ui, actions: &mut Vec<Action>) {
    let series = state.shown_series();
    let frames = document.trace.frame_series.get(series);
    let (Some(frames), Some(Some(index))) = (frames, document.frames.get(series)) else {
        ui.weak(tr!(
            "There are no complete frames, so there is nothing to limit.",
            "Es gibt keine vollständigen Bilder, also nichts zu begrenzen."
        ));
        return;
    };
    let name = &document.label(frames.name).text;
    let limit = state.limits.of(document, series);
    let too_long = state.limits.too_long(series);
    ui.horizontal(|ui| {
        let width = ui.available_width() * look::NAME_SHARE;
        look::short_title(ui, &trf!("Limit for {name}", "Grenze für {name}"), width);
        let Some(limit) = limit else {
            let help = tr!(
                "Lists every frame that takes longer, also while a program runs",
                "Listet jedes Bild auf, das länger dauert, auch während ein Programm läuft"
            );
            if ui
                .button(tr!("Set limit", "Grenze setzen"))
                .on_hover_text(help)
                .clicked()
            {
                let limit = suggestion(index.typical);
                actions.push(Action::SetLimit(series, Some(limit)));
            }
            ui.weak(trf!("typical {}", "typisch {}", duration(index.typical)));
            return;
        };
        let mut milliseconds = limit as f64 / NS_PER_MS;
        let field = DragValue::new(&mut milliseconds)
            .range(LOWEST..=HIGHEST)
            .speed(0.05)
            .max_decimals(3)
            .suffix(" ms")
            .custom_parser(parse)
            .update_while_editing(false);
        let field = ui.push_id(("limit", name), |ui| ui.add(field)).inner;
        super::keep_escape(ui, &field);
        if field
            .on_hover_text(tr!(
                "Click to type a number, or drag to the side",
                "Klicke, um eine Zahl zu tippen, oder ziehe zur Seite"
            ))
            .changed()
        {
            let limit = (milliseconds * NS_PER_MS).round() as u64;
            actions.push(Action::SetLimit(series, Some(limit)));
        }
        let mut remove = ui.button(tr!("Remove limit", "Grenze entfernen"));
        if state.limits.is_everywhere(document, series) {
            remove = remove.on_hover_text(tr!(
                "Also removes the one for all programs",
                "Entfernt auch die für alle Programme"
            ));
        }
        if remove.clicked() {
            actions.push(Action::SetLimit(series, None));
        }
        let all = frames.frames().len();
        ui.label(match too_long.len() {
            0 => trf!(
                "None of {all} took longer",
                "Keines von {all} dauerte länger"
            ),
            count => trf!(
                "{count} of {all} took longer",
                "{count} von {all} dauerten länger"
            ),
        });
    });
    let Some(limit) = limit else {
        ui.label(tr!(
            "Set how long a frame or an audio block may take. Everything that takes longer is \
                 listed here. The time counts until the next one begins.",
            "Bestimme, wie lange ein Bild oder ein Audioblock dauern darf. Alles, was \
                 länger dauert, steht dann hier. Die Zeit zählt, bis das nächste beginnt."
        ));
        return;
    };
    if !too_long.is_empty() {
        list(state, document, series, limit, too_long, ui, actions);
    }
}

/// Reads milliseconds as people type them: also with a comma or with the unit.
fn parse(text: &str) -> Option<f64> {
    let text = text.trim().trim_end_matches("ms").trim_end();
    let number: f64 = text.replace(',', ".").parse().ok()?;
    number.is_finite().then_some(number)
}

/// What counts as a spike, rounded up to a tenth of a millisecond, or to a microsecond if it is
/// very short.
fn suggestion(typical: u64) -> u64 {
    let limit = spike_limit(typical).max((LOWEST * NS_PER_MS) as u64);
    let step = if limit < 100_000 { 1_000 } else { 100_000 };
    limit.div_ceil(step).saturating_mul(step)
}

fn list(
    state: &State,
    document: &Document,
    series: usize,
    limit: u64,
    too_long: &[FrameId],
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    ui.spacing_mut().item_spacing.y = 0.0;
    let (row, _) = add_row(ui, Sense::hover());
    let columns = Columns::new(row);
    for (rect, align, title, help) in [
        (
            columns.name,
            Align::Min,
            tr!("Too long", "Zu lang"),
            tr!(
                "Click a row to see it",
                "Klicke auf eine Zeile, um es zu sehen"
            ),
        ),
        (
            columns.start,
            Align::Max,
            tr!("Start", "Beginn"),
            tr!("The time on the ruler", "Die Zeit auf dem Lineal"),
        ),
        (
            columns.time,
            Align::Max,
            tr!("Duration", "Dauer"),
            tr!("Until the next one began", "Bis das nächste begann"),
        ),
        (
            columns.over,
            Align::Max,
            tr!("Over", "Darüber"),
            tr!(
                "How much longer than the limit",
                "Wie viel länger als die Grenze"
            ),
        ),
    ] {
        header(ui, rect, align, title, help);
    }
    let running = state.live.as_ref().is_some_and(|live| live.running);
    ScrollArea::vertical()
        .id_salt(("too long", document.series_name(series)))
        .auto_shrink(false)
        // New ones come at the end.
        .stick_to_bottom(running)
        .show_rows(ui, ROW_HEIGHT, too_long.len(), |ui, rows| {
            for id in too_long.get(rows).unwrap_or(&[]) {
                row_of(state, document, series, limit, *id, ui, actions);
            }
        });
}

fn row_of(
    state: &State,
    document: &Document,
    series: usize,
    limit: u64,
    id: FrameId,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    let target = FrameRef {
        series,
        index: id.0 as usize,
    };
    let Some(frame) = document.frame(target) else {
        return;
    };
    let (row, response) = ui.push_id(id.0, |ui| add_row(ui, Sense::click())).inner;
    if state.question.frame == Some(target) {
        ui.painter()
            .rect_filled(row, 0.0, look::colors(ui).selected);
    } else if response.hovered() || response.has_focus() {
        let color = ui.visuals().widgets.hovered.weak_bg_fill;
        ui.painter().rect_filled(row, 0.0, color);
    }
    let name = document.frame_title(target);
    let time = frame.range.duration();
    let start = duration(frame.range.start.0);
    let over = format!("+{}", duration(time.saturating_sub(limit)));
    let time = duration(time);
    response.widget_info(|| {
        let text = trf!(
            "{name}: {time}, {over}, at {start}",
            "{name}: {time}, {over}, bei {start}"
        );
        WidgetInfo::labeled(Role::Button, true, text)
    });
    let columns = Columns::new(row);
    let normal = ui.visuals().text_color();
    for (rect, align, text, color) in [
        (columns.name, Align::Min, name, normal),
        (columns.start, Align::Max, start, normal),
        (columns.time, Align::Max, time, normal),
        (columns.over, Align::Max, over, look::colors(ui).bad),
    ] {
        cell(ui, rect, align, text, color);
    }
    if response.clicked() {
        actions.push(Action::SelectFrame(Some(target)));
    }
}

/// Where the columns are.
struct Columns {
    name: Rect,
    start: Rect,
    time: Rect,
    over: Rect,
}

impl Columns {
    fn new(row: Rect) -> Self {
        let [name, start, time, over] = split_right(row, [TIME_WIDTH; 3]);
        Self {
            name,
            start,
            time,
            over,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::Headless;
    use egui::{Key, Modifiers, pos2, vec2};

    fn state(program: &Headless) -> &State {
        &program.app.state
    }

    fn press(program: &mut Headless, label: &str) {
        let button = program.button(label);
        program.click(button.unwrap_or_else(|| panic!("no button {label}")), 1);
        program.wait();
    }

    fn shows(program: &Headless, text: &str) -> bool {
        program.texts().iter().any(|shown| shown.contains(text))
    }

    fn with_demo(size: egui::Vec2) -> Headless {
        let mut program = Headless::new(size, 1.0);
        press(&mut program, "Load demo");
        press(&mut program, "Limit");
        program
    }

    #[test]
    fn frames_over_the_limit_are_listed_and_a_click_shows_one() {
        let mut program = with_demo(vec2(1000.0, 700.0));
        assert!(shows(&program, "Limit for Frame"));
        press(&mut program, "Set limit");
        // The ten spikes of the demo, over one and a half typical frames of 16.64 ms.
        let document = state(&program).document.clone().unwrap();
        assert_eq!(state(&program).limits.of(&document, 0), Some(25_000_000));
        let ids = state(&program).limits.too_long(0).to_vec();
        assert_eq!(ids.len(), 10);
        assert!(shows(&program, "10 of "));

        let frame = FrameRef {
            series: 0,
            index: ids[1].0 as usize,
        };
        let start = format!("{}: ", document.frame_title(frame));
        let texts = program.texts();
        let row = texts.into_iter().find(|text| text.starts_with(&start));
        let row = row.unwrap().to_owned();
        press(&mut program, &row);
        assert_eq!(state(&program).question.frame, Some(frame));

        // The warning is also there without the page, and opens it.
        press(&mut program, "Limit");
        assert_eq!(state(&program).tab, None);
        press(&mut program, "10 over 25.00 ms");
        assert_eq!(state(&program).tab, Some(crate::analysis::Tab::Limit));
        press(&mut program, "Remove limit");
        assert!(program.button("10 over 25.00 ms").is_none());
        assert_eq!(state(&program).limits.too_long(0), []);
    }

    #[test]
    fn a_limit_can_be_typed() {
        let mut program = with_demo(vec2(1000.0, 700.0));
        press(&mut program, "Set limit");
        let field = program.button("Remove limit").unwrap() - vec2(85.0, 0.0);
        program.click(field, 1);
        program.key(Modifiers::COMMAND, Key::A);
        program.write("30,5");
        program.key(Modifiers::NONE, Key::Enter);
        let document = state(&program).document.clone().unwrap();
        assert_eq!(state(&program).limits.of(&document, 0), Some(30_500_000));
    }

    #[test]
    fn every_series_has_its_own_limit_and_warning() {
        let mut program = with_demo(vec2(1280.0, 700.0));
        press(&mut program, "Audio Block");
        assert!(shows(&program, "Limit for Audio Block"));
        // Every block takes longer.
        program.app.act(Action::SetLimit(1, Some(1_000_000)));
        program.input([]);
        let count = state(&program).limits.too_long(1).len();
        assert!(count > 1_000);
        assert_eq!(state(&program).limits.too_long(0), []);
        press(&mut program, "Frame");
        assert!(shows(&program, "Limit for Frame"));
        press(&mut program, &format!("Audio Block: {count} over 1.00 ms"));
        assert!(shows(&program, "Limit for Audio Block"));
    }

    #[test]
    fn a_long_name_leaves_room_for_the_controls() {
        use crate::state::tests::named;
        let mut program = Headless::new(vec2(640.0, 400.0), 1.0);
        let name = "my::engine::audio::process_block_callback::".repeat(3);
        let document = named(&name, 50, false);
        _ = program.app.state.apply(Action::LoadDemo);
        program.app.act(Action::Loaded(1, Ok(document.into())));
        program.input([]);
        press(&mut program, "Limit");
        program.app.act(Action::SetLimit(0, Some(5_000_000)));
        program.input([]);
        for label in ["Remove limit", "50 over 5.00 ms"] {
            let position = program.button(label).unwrap();
            assert!(position.x < 600.0, "{label}: {position}");
        }
    }

    #[test]
    fn odd_numbers_are_ignored() {
        assert_eq!(parse(" 5 ms"), Some(5.0));
        for text in ["", "abc", "NaN", "inf", "1.000,5"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn a_growing_list_follows_its_end() {
        use crate::state::tests::{growing, update};
        use crate::stream::Status;
        let mut program = Headless::new(vec2(1000.0, 700.0), 1.0);
        // Without listening for programs.
        _ = program.app.state.apply(Action::StartLive);
        let grow = |program: &mut Headless, frames| {
            let news = update(1, growing(frames, false), Status::Running);
            program.app.act(Action::LiveUpdate(1, news));
            program.input([]);
        };
        grow(&mut program, 100);
        press(&mut program, "Limit");
        program.app.act(Action::SetLimit(0, Some(5_000_000)));
        program.input([]);
        assert!(shows(&program, "Tick 99: ") && !shows(&program, "Tick 0: "));
        grow(&mut program, 200);
        assert!(shows(&program, "Tick 199: ") && !shows(&program, "Tick 99: "));
        // Not after scrolling up.
        program.scroll(pos2(300.0, 550.0), vec2(0.0, 5.0));
        grow(&mut program, 300);
        assert!(!shows(&program, "Tick 299: "));
    }

    #[test]
    fn the_chart_shows_the_limit_instead_of_spikes() {
        let mut program = with_demo(vec2(1000.0, 700.0));
        let red = |program: &mut Headless, limit| {
            program.app.act(Action::SetLimit(0, limit));
            program.input([]);
            let image = program.screenshot();
            // The bars lie right above the ruler, which is 22 pixels high.
            let below = super::super::details::HEIGHT + state(program).settings.page_height;
            let bottom = (700.0 - below) as usize - state(program).height as usize;
            let pixels = image
                .pixels()
                .iter()
                .skip((bottom - 72) * 1000)
                .take(48_000);
            let red = pixels.filter(|pixel| pixel.r() > pixel.g().saturating_add(60));
            red.count()
        };
        let spikes = red(&mut program, None);
        assert!((1..900).contains(&spikes), "{spikes}");
        // The line goes from side to side.
        let with_line = red(&mut program, Some(25_000_000));
        assert!(with_line > spikes + 900, "{with_line}");
        assert_eq!(red(&mut program, Some(3_600_000_000_000)), 0);
    }

    #[test]
    fn a_suggested_limit_can_be_set_for_any_frames() {
        assert_eq!(suggestion(16_640_000), 25_000_000);
        assert_eq!(suggestion(20_000), 30_000);
        assert_eq!(suggestion(1_234), 2_000);
        assert_eq!(suggestion(0), 1_000);
        assert!(suggestion(u64::MAX) > u64::MAX / 2);
    }

    #[test]
    fn a_small_window_is_no_problem() {
        let mut program = with_demo(vec2(640.0, 400.0));
        press(&mut program, "Set limit");
        assert!(shows(&program, "took longer"));
        assert!(program.button("Remove limit").is_some());
    }
}
