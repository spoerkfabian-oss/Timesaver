//! The bar chart at the top: how long each frame took.
//!
//! The bars stand side by side by number, not by time. With more frames than fit, a bar stands
//! for several frames and shows the longest of them, so that no spike disappears.

use std::ops::Range;

use egui::scroll_area::{ScrollArea, ScrollBarVisibility};
use egui::{CursorIcon, Id, Mesh, Rect, Response, RichText, Sense, Shape, Stroke, Ui, pos2};
use trace_core::frames::FrameIndex;
use trace_core::{Frame, FrameSeries};
use trace_format::FrameId;

use super::look;
use crate::analysis::{FrameRef, Tab};
use crate::document::Document;
use crate::format::duration;
use crate::language::{decimal, tr, trf};
use crate::state::{Action, State};

/// Height of the chart.
pub(super) const HEIGHT: f32 = 72.0;

const TITLE_HEIGHT: f32 = 20.0;
/// Space below the bars for the marks of the chosen frames.
const MARKS_HEIGHT: f32 = 4.0;
const MIN_BAR: f32 = 2.0;
const MAX_BAR: f32 = 16.0;

pub(super) fn show(state: &State, document: &Document, ui: &mut Ui, actions: &mut Vec<Action>) {
    let position = state.shown_series();
    let (Some(series), Some(Some(index))) = (
        document.trace.frame_series.get(position),
        document.frames.get(position),
    ) else {
        ui.weak(tr!("No complete frames", "Keine vollständigen Bilder"));
        return;
    };
    let (title, area) = {
        let rect = ui.available_rect_before_wrap();
        rect.split_top_bottom_at_y(rect.top() + TITLE_HEIGHT)
    };
    ui.scope_builder(egui::UiBuilder::new().max_rect(title), |ui| {
        draw_title(state, document, position, index, ui, actions);
    });

    let limit = state.limits.of(document, position);
    let chart = Chart {
        series,
        index,
        limit,
        columns: Columns::new(series.frames().len(), area.width()),
        area,
        // Between two and four typical frames high: equal frames do not fill the chart, and a
        // very long frame does not make all others invisible. Longer bars are cut off.
        top: {
            let typical = index.typical.max(1);
            let longest = index.longest.range.duration();
            let highest = longest.max(limit.unwrap_or(0));
            highest.clamp(typical.saturating_mul(2), typical.saturating_mul(4))
        },
    };
    let response = ui.interact(area, Id::unique("chart"), Sense::click());
    let column = response
        .interact_pointer_pos()
        .or(response.hover_pos())
        .and_then(|pos| chart.columns.at(pos.x - area.left()));
    chart.draw(state, position, column, ui);

    let hovered = column.and_then(|column| {
        let frames = chart.columns.frames(column);
        Some((frames.len(), chart.longest_of(column)?))
    });
    if let Some((count, frame)) = hovered {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        let target = Some(frame_ref(position, frame));
        if response.clicked() {
            actions.push(if ui.input(|input| input.modifiers.shift) {
                Action::CompareWith(target)
            } else {
                Action::SelectFrame(target)
            });
        }
        show_tooltip(ui, &response, document, position, index, count, frame);
    }
}

fn frame_ref(series: usize, frame: Frame) -> FrameRef {
    FrameRef {
        series,
        index: frame.id.0 as usize,
    }
}

/// So many other series have a button of their own; the rest is in a menu.
const MAX_BUTTONS: usize = 5;

/// Draws the most important numbers and the buttons for the other series.
fn draw_title(
    state: &State,
    document: &Document,
    shown: usize,
    index: &FrameIndex,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    let name = |position: usize| {
        let series = document.trace.frame_series.get(position);
        series.map_or("", |series| &document.label(series.name).text)
    };
    let name_width = ui.available_width() * look::NAME_SHARE;
    // There can be more series than fit.
    ScrollArea::horizontal()
        .scroll_bar_visibility(ScrollBarVisibility::AlwaysHidden)
        .show(ui, |ui| {
            ui.horizontal(|ui| {
                look::short_title(ui, name(shown), name_width);
                ui.label(trf!(
                    "typical {}, longest {}",
                    "typisch {}, längstes {}",
                    duration(index.typical),
                    duration(index.longest.range.duration())
                ));
                let warning = |series: usize| {
                    let count = state.limits.too_long(series).len();
                    let limit = state.limits.of(document, series)?;
                    (count > 0).then(|| trf!("{count} over {}", "{count} über {}", duration(limit)))
                };
                if let Some(text) = warning(shown) {
                    let button = ui.small_button(RichText::new(text).color(look::colors(ui).bad));
                    if button
                        .on_hover_text(tr!("Show the list", "Liste zeigen"))
                        .clicked()
                    {
                        actions.push(Action::OpenTab(Some(Tab::Limit)));
                    }
                }
                let others = document.frames.iter().enumerate();
                let others: Vec<_> = others
                    .filter_map(|(position, other)| Some((position, other.as_ref()?.longest)))
                    .filter(|&(position, _)| position != shown)
                    .collect();
                let mut choose = |ui: &mut Ui, (position, longest): (usize, Frame)| {
                    let text = match warning(position) {
                        Some(warning) => {
                            let text = format!("{}: {warning}", name(position));
                            RichText::new(text).color(look::colors(ui).bad)
                        }
                        None => RichText::new(name(position)),
                    };
                    let button = ui.small_button(text).on_hover_text(tr!(
                        "Show these frames, starting with the longest",
                        "Diese Bilder zeigen, das längste zuerst"
                    ));
                    if button.clicked() {
                        let longest = frame_ref(position, longest);
                        actions.push(Action::SelectFrame(Some(longest)));
                    }
                };
                let (first, rest) = others.split_at(others.len().min(MAX_BUTTONS));
                for &other in first {
                    choose(ui, other);
                }
                if !rest.is_empty() {
                    ui.menu_button(trf!("{} more", "{} weitere", rest.len()), |ui| {
                        let height = ui.text_style_height(&egui::TextStyle::Button);
                        // Lays out only the visible ones.
                        ScrollArea::vertical().max_height(300.0).show_rows(
                            ui,
                            height,
                            rest.len(),
                            |ui, rows| {
                                for &other in rest.get(rows).unwrap_or(&[]) {
                                    choose(ui, other);
                                }
                            },
                        );
                    });
                }
            });
        });
}

/// How the frames are spread over the width.
#[derive(Clone, Copy, Debug)]
struct Columns {
    frames: usize,
    count: usize,
    /// Width of one column.
    width: f32,
}

impl Columns {
    fn new(frames: usize, width: f32) -> Self {
        let most = (width / MIN_BAR).max(1.0) as usize;
        let count = frames.min(most);
        Self {
            frames,
            count,
            width: (width / count.max(1) as f32).min(MAX_BAR),
        }
    }

    /// The column at a distance from the left edge.
    fn at(self, x: f32) -> Option<usize> {
        let column = (x / self.width).floor();
        (column >= 0.0 && column < self.count as f32).then_some(column as usize)
    }

    /// The frames that a column stands for.
    fn frames(self, column: usize) -> Range<usize> {
        let first = |column: usize| {
            (column as u128 * self.frames as u128).div_ceil(self.count.max(1) as u128) as usize
        };
        first(column)..first(column + 1)
    }

    /// The column that shows a frame.
    fn of(self, frame: usize) -> usize {
        (frame as u128 * self.count as u128 / self.frames.max(1) as u128) as usize
    }

    /// The distance from the left edge of a number of frames.
    fn x(self, frames: f64) -> f32 {
        let share = frames / self.frames.max(1) as f64;
        (share * f64::from(self.width) * self.count as f64) as f32
    }
}

struct Chart<'a> {
    series: &'a FrameSeries,
    index: &'a FrameIndex,
    /// The limit of the user.
    limit: Option<u64>,
    columns: Columns,
    area: Rect,
    /// The duration that fills the whole height.
    top: u64,
}

impl Chart<'_> {
    fn longest_of(&self, column: usize) -> Option<Frame> {
        self.index
            .longest_of(self.series, self.columns.frames(column))
    }

    /// The bottom of all bars.
    fn floor(&self) -> f32 {
        self.area.bottom() - MARKS_HEIGHT
    }

    fn y(&self, duration: u64) -> f32 {
        let share = (duration as f64 / self.top as f64).min(1.0) as f32;
        self.floor() - share * (self.floor() - self.area.top())
    }

    /// The bar of a column. Even a frame without a duration can be seen.
    fn bar(&self, column: usize, duration: u64) -> Rect {
        let width = self.columns.width;
        let left = self.area.left() + column as f32 * width;
        let gap = if width > 3.0 { 1.0 } else { 0.0 };
        Rect::from_min_max(
            pos2(left, self.y(duration).min(self.floor() - 1.0)),
            pos2(left + width - gap, self.floor()),
        )
    }

    fn draw(&self, state: &State, position: usize, hovered: Option<usize>, ui: &Ui) {
        let colors = look::colors(ui);
        let painter = ui
            .painter()
            .with_clip_rect(self.area.intersect(ui.clip_rect()));
        painter.rect_filled(self.area, 0.0, colors.sunken);

        let visible = state.view.range(state.width);
        let x = |time| self.area.left() + self.columns.x(self.series.position_at(time));
        let left = x(visible.start);
        let right = x(visible.end).max(left + MIN_BAR);
        let shown = Rect::from_x_y_ranges(left..=right, self.area.y_range());
        painter.rect_filled(shown, 0.0, colors.visible);

        let mut mesh = Mesh::default();
        for column in 0..self.columns.count {
            let Some(frame) = self.longest_of(column) else {
                continue;
            };
            let time = frame.range.duration();
            let too_long = match self.limit {
                Some(limit) => time > limit,
                None => self.index.is_spike(time),
            };
            let mut color = if too_long {
                colors.bad
            } else {
                colors.accent_quiet
            };
            if hovered == Some(column) {
                color = color.lerp_to_gamma(colors.strong, 0.3);
            }
            mesh.add_colored_rect(self.bar(column, time), color);
        }
        // The selected frame last, because it is the more important one.
        for (chosen, color) in [
            (state.question.other, colors.highlight),
            (state.question.frame, colors.strong),
        ] {
            let chosen = chosen.filter(|chosen| chosen.series == position);
            let frame = chosen.and_then(|chosen| self.series.frame(FrameId(chosen.index as u32)));
            if let (Some(chosen), Some(frame)) = (chosen, frame) {
                let bar = self.bar(self.columns.of(chosen.index), frame.range.duration());
                mesh.add_colored_rect(bar, color);
                // Wide enough to find a thin or low bar.
                let mark = Rect::from_x_y_ranges(
                    bar.left() - 2.0..=bar.right() + 2.0,
                    self.floor() + 1.0..=self.area.bottom(),
                );
                mesh.add_colored_rect(mark, color);
            }
        }
        painter.add(Shape::mesh(mesh));
        painter.hline(
            self.area.x_range(),
            self.y(self.index.typical),
            Stroke::new(1.0, colors.text),
        );
        if let Some(limit) = self.limit.filter(|limit| *limit <= self.top) {
            let stroke = Stroke::new(1.0, colors.bad);
            painter.hline(self.area.x_range(), self.y(limit), stroke);
        }
    }
}

fn show_tooltip(
    ui: &Ui,
    response: &Response,
    document: &Document,
    series: usize,
    index: &FrameIndex,
    count: usize,
    frame: Frame,
) {
    egui::Tooltip::always_open(
        ui.ctx().clone(),
        ui.layer_id(),
        response.id.with("tooltip"),
        egui::PopupAnchor::Pointer,
    )
    .gap(12.0)
    .show(|ui| {
        ui.strong(document.frame_title(frame_ref(series, frame)));
        let time = frame.range.duration();
        let mut text = duration(time);
        if index.typical > 0 {
            let factor = time as f64 / index.typical as f64;
            text += &trf!(
                ", {} × typical",
                ", {} × typisch",
                decimal(format!("{factor:.1}"))
            );
        }
        ui.label(text);
        if count > 1 {
            ui.label(trf!(
                "The longest of {count} frames here",
                "Das längste von {count} Bildern hier"
            ));
        }
        ui.label(tr!(
            "Click to select, Shift+click to compare",
            "Klick wählt es, Umschalt+Klick vergleicht"
        ));
    });
}

#[cfg(test)]
mod tests {
    use egui::{ColorImage, Event, Modifiers, Pos2, vec2};
    use trace_format::{
        Chunk, Ending, EventBlock, EventKind, StringDef, StringId, ThreadId, Timestamp,
    };

    use super::super::tests::{HEIGHT as WINDOW_HEIGHT, WIDTH, document, shows, state, with_demo};
    use super::*;
    use crate::headless::Headless;

    /// Opens a trace with frame marks; each list is a series on its own thread.
    fn with_marks(lists: &[Vec<u64>]) -> Headless {
        let mut builder = trace_core::TraceBuilder::default();
        for (number, marks) in lists.iter().enumerate() {
            let name = StringId(number as u32 + 1);
            let definition = StringDef {
                id: name,
                text: format!("Series {number}"),
                color: None,
            };
            builder.add(Chunk::Strings(vec![definition])).unwrap();
            let events = marks.iter().map(|&time| trace_format::Event {
                time: Timestamp(time),
                kind: EventKind::FrameMark { name },
            });
            let block = EventBlock {
                thread: ThreadId(number as u32),
                dropped: 0,
                events: events.collect(),
            };
            builder.add(Chunk::Events(block)).unwrap();
        }
        let document = Document::new("Test".to_owned(), builder.finish(Ending::Clean));
        let mut program = Headless::new(vec2(WIDTH, WINDOW_HEIGHT), 1.0);
        let loaded = Action::Loaded(0, Ok(document.into()));
        assert!(program.app.state.apply(loaded).is_none());
        program.move_to(pos2(0.0, 0.0));
        program
    }

    /// Marks of frames with these durations.
    fn marks(durations: impl IntoIterator<Item = u64>) -> Vec<u64> {
        let mut time = 0;
        let ends = durations.into_iter().map(|duration| {
            time += duration;
            time
        });
        let mut marks = vec![0];
        marks.extend(ends);
        marks
    }

    /// The part of the window with the bars: between the title of the chart and the timeline.
    fn area(program: &Headless) -> Rect {
        let timeline = f64::from(program.height() - super::super::details::HEIGHT)
            - state(program).height
            - 22.0;
        let bottom = timeline as f32 - 4.0;
        let top = bottom - HEIGHT + 2.0 * 2.0 + TITLE_HEIGHT;
        Rect::from_min_max(pos2(8.0, top), pos2(WIDTH - 8.0, bottom))
    }

    /// The lowest pixels of the bar that shows a frame.
    fn foot(program: &Headless, series: usize, frame: usize) -> Pos2 {
        let area = area(program);
        let frames = document(program).trace.frame_series[series].frames().len();
        let columns = Columns::new(frames, area.width());
        let x = (columns.of(frame) as f32 + 0.5) * columns.width;
        pos2(area.left() + x, area.bottom() - MARKS_HEIGHT - 2.0)
    }

    fn pixel(image: &ColorImage, pos: Pos2) -> egui::Color32 {
        image.pixels()[pos.y as usize * image.width() + pos.x as usize]
    }

    fn shift(program: &mut Headless, held: bool) {
        let shift = Modifiers {
            shift: held,
            ..Modifiers::NONE
        };
        program.input([Event::ModifiersChanged(shift)]);
    }

    fn chosen(series: usize, index: usize) -> Option<FrameRef> {
        Some(FrameRef { series, index })
    }

    #[test]
    fn a_click_selects_a_frame_and_jumps_there() {
        let mut program = with_marks(&[marks([100; 50])]);
        let pos = foot(&program, 0, 30);
        program.click(pos, 1);
        assert_eq!(state(&program).question.frame, chosen(0, 30));
        let view = state(&program).view;
        assert!(view.x_of(Timestamp(3_000)) > 0.0);
        assert!(view.x_of(Timestamp(3_100)) < state(&program).width);
        program.move_to(pos2(0.0, 0.0));
        let image = program.screenshot();
        assert_eq!(pixel(&image, pos), look::DARK.strong);
        assert_eq!(
            pixel(&image, foot(&program, 0, 31)),
            look::DARK.accent_quiet
        );
    }

    #[test]
    fn shift_and_a_click_compares() {
        let mut program = with_marks(&[marks([100; 50])]);
        program.click(foot(&program, 0, 30), 1);
        let view = state(&program).view;
        shift(&mut program, true);
        program.click(foot(&program, 0, 7), 1);
        shift(&mut program, false);
        let question = state(&program).question;
        assert_eq!(
            (question.frame, question.other),
            (chosen(0, 30), chosen(0, 7))
        );
        assert_eq!(state(&program).view, view);
        program.move_to(pos2(0.0, 0.0));
        let image = program.screenshot();
        assert_eq!(pixel(&image, foot(&program, 0, 7)), look::DARK.highlight);
        assert_eq!(pixel(&image, foot(&program, 0, 30)), look::DARK.strong);
    }

    #[test]
    fn spikes_are_red_and_the_tooltip_explains_them() {
        let durations = (0..50).map(|i| if i == 20 { 3_000 } else { 1_000 });
        let mut program = with_marks(&[marks(durations)]);
        assert!(shows(&program, "typical 1.0 µs, longest 3.0 µs"));
        let image = program.screenshot();
        let spike = foot(&program, 0, 20);
        assert_eq!(pixel(&image, spike), look::DARK.bad);
        assert_eq!(
            pixel(&image, foot(&program, 0, 21)),
            look::DARK.accent_quiet
        );
        // Three times as high as the others.
        let above = vec2(0.0, 30.0);
        assert_eq!(pixel(&image, spike - above), look::DARK.bad);
        assert_ne!(
            pixel(&image, foot(&program, 0, 21) - above),
            look::DARK.accent_quiet
        );

        program.move_to(spike);
        assert!(shows(&program, "Series 0 20"), "{:?}", program.texts());
        assert!(shows(&program, "3.0 µs, 3.0 × typical"));
        assert!(shows(&program, "Shift+click to compare"));
        program.move_to(pos2(0.0, 0.0));
        assert!(!shows(&program, "Shift+click"));
    }

    #[test]
    fn one_long_frame_among_very_many_is_still_there() {
        let durations = (0..200_000).map(|i| if i == 123_456 { 900 } else { 100 });
        let mut program = with_marks(&[marks(durations)]);
        let spike = foot(&program, 0, 123_456);
        let image = program.screenshot();
        assert_eq!(pixel(&image, spike), look::DARK.bad);
        let red = (0..image.width()).filter(|x| {
            let pos = pos2(*x as f32, spike.y);
            pixel(&image, pos) == look::DARK.bad
        });
        assert!(red.count() <= 3);
        program.move_to(spike);
        assert!(shows(&program, "The longest of"), "{:?}", program.texts());
        program.click(spike, 1);
        assert_eq!(state(&program).question.frame, chosen(0, 123_456));
    }

    #[test]
    fn the_visible_part_of_the_trace_is_marked() {
        let program = with_marks(&[marks([100; 50])]);
        let image = program.screenshot();
        let above = |frame| {
            let pos = foot(&program, 0, frame);
            pixel(&image, pos2(pos.x, area(&program).top() + 3.0))
        };
        assert_eq!(
            (above(2), above(20)),
            (look::DARK.visible, look::DARK.sunken)
        );
    }

    #[test]
    fn a_button_shows_another_series() {
        let mut program = with_marks(&[marks([100; 50]), vec![], marks([10, 10, 20, 10])]);
        assert!(program.button("Series 0").is_none());
        let button = program.button("Series 2").unwrap();
        program.click(button, 1);
        assert_eq!(state(&program).question.frame, chosen(1, 2));
        assert!(shows(&program, "typical 10 ns, longest 20 ns"));
        assert!(program.button("Series 0").is_some());

        let mut program = with_demo();
        program.click(program.button("Audio Block").unwrap(), 1);
        assert!(state(&program).question.frame.is_some());
    }

    #[test]
    fn a_series_with_a_single_mark_does_not_prevent_comparing() {
        let mut program = with_marks(&[vec![5], marks([10, 20, 30])]);
        program.click(program.button("Compare").unwrap(), 1);
        program.wait();
        let choose = "Compare the longest with a typical frame";
        assert!(program.button(choose).is_some());
    }

    #[test]
    fn very_many_series_are_in_a_menu() {
        let series = vec![marks([10, 20]); 2_000];
        let program = with_marks(&series);
        assert!(program.texts().len() < 100);
        assert!(program.button("1994 more").is_some());
    }

    #[test]
    fn odd_series_can_be_drawn_and_clicked() {
        let lists = [
            vec![5],
            vec![5, 5, 5],
            vec![0, u64::MAX],
            vec![u64::MAX - 1, u64::MAX, u64::MAX],
        ];
        for list in lists {
            let complete = list.len() > 1;
            let mut program = with_marks(&[list]);
            assert_eq!(shows(&program, "No complete frames"), !complete);
            program.click(foot(&program, 0, 0), 1);
            assert_eq!(state(&program).question.frame.is_some(), complete);
            program.resize(vec2(10.0, 100.0), 1.0);
        }
    }

    #[test]
    fn every_frame_has_exactly_one_column() {
        for (frames, width) in [
            (1, 500.0),
            (3, 500.0),
            (299, 500.0),
            (1_003, 500.0),
            (7, 0.0),
        ] {
            let columns = Columns::new(frames, width);
            let mut next = 0;
            for column in 0..columns.count {
                let range = columns.frames(column);
                assert!(range.start == next && !range.is_empty());
                assert!(range.clone().all(|frame| columns.of(frame) == column));
                next = range.end;
            }
            assert_eq!(next, frames);
        }
        assert_eq!(Columns::new(3, 500.0).at(3.5 * MAX_BAR), None);
        assert_eq!(Columns::new(3, 500.0).at(-1.0), None);
    }
}
