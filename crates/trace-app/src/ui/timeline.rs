//! The timeline: a ruler, the zones of all threads and the counters.

use egui::{
    Align2, Color32, CursorIcon, Id, Key, Mesh, Modifiers, Painter, PointerButton, Pos2, Rect,
    Response, Sense, Shape, Stroke, Ui, Vec2, pos2, vec2,
};
use trace_core::search::Hits;
use trace_core::timeline::{Bar, CounterIndex, Extremes, Lanes};
use trace_core::{Counter, FrameSeries, Thread, TimeRange};
use trace_format::Timestamp;

use super::details;
use super::look::{self, Colors, small_font};
use crate::document::{CURVE_HEIGHT, Content, Document, FRAMES_HEIGHT, TITLE_HEIGHT};
use crate::format::{duration, value};
use crate::language::{tr, trf};
use crate::markers::Marker;
use crate::state::{Action, State};
use crate::view::{View, ruler_step};
use crate::{color, state};

const RULER_HEIGHT: f32 = 22.0;
/// Bars narrower than this are joined with their neighbours.
const MIN_BAR: f64 = 2.0;
/// A hit of the search is at least this wide.
const MIN_HIT: f32 = 2.0;
/// How far everything that is not a hit fades.
const FADED: f32 = 0.75;
/// Bars narrower than this have no text.
const MIN_LABEL: f32 = 40.0;
/// Bars lower than this have no text either.
const MIN_LABEL_HEIGHT: f32 = 14.0;
/// Frame lines closer than this would only make everything grey.
const MIN_FRAME_LINE: f64 = 4.0;

/// How strongly a marker colours the time that it covers.
const MARKER_GROUND: f32 = 0.12;

pub(super) fn show(state: &State, document: &Document, ui: &mut Ui, actions: &mut Vec<Action>) {
    let rect = ui.available_rect_before_wrap();
    // A fixed id: the automatic one could change between the clicks of a double click.
    let response = ui.interact(rect, Id::unique("timeline"), Sense::click_and_drag());
    let (ruler, area) = rect.split_top_bottom_at_y(rect.top() + RULER_HEIGHT);
    // Above the timeline, which would move otherwise.
    let on_ruler = ui.interact(ruler, Id::unique("ruler"), Sense::click_and_drag());
    let size = (f64::from(area.width()), f64::from(area.height()));
    if size != (state.width, state.height) {
        let (width, height) = size;
        actions.push(Action::Resize { width, height });
    }

    let canvas = Canvas {
        colors: look::colors(ui),
        painter: ui.painter().with_clip_rect(area.intersect(ui.clip_rect())),
        area,
        view: state.view,
        range: state.view.range(size.0),
        pointer: response.hover_pos().filter(|pos| area.contains(*pos)),
    };
    ui.painter().rect_filled(rect, 0.0, canvas.colors.area);
    draw_ruler(&canvas, ui.painter(), ruler);
    if let Some(series) = document.trace.frame_series.first() {
        draw_frame_lines(&canvas, series);
    }
    let mut hovered = None;
    let lane = state.settings.bar_height;
    for row in document.rows_between(state.scroll, state.scroll + size.1, lane) {
        // The difference is small, even if there are millions of rows.
        let top = area.top() + (row.top(lane) - state.scroll) as f32;
        match row.content {
            Content::Thread(index) => {
                let thread = &document.trace.threads[index];
                let below = draw_thread_title(&canvas, document, index, thread, top);
                let lanes = &document.lanes[index];
                let hits = state.search.hits.as_deref();
                let hits = hits.and_then(|hits| Some((hits, hits.lanes(index)?)));
                let found = draw_lanes(&canvas, state, document, thread, lanes, hits, below);
                hovered = hovered.or(found);
            }
            Content::Counter(index) => {
                if let Some((counter, extremes)) = document.counter(index) {
                    draw_counter(&canvas, document, counter, extremes, top);
                }
            }
        }
    }

    mark(state, ui, &response, &on_ruler, &canvas, actions);
    draw_marked(state, &canvas, ui.painter(), ruler);
    draw_markers(state.markers.list(), &canvas, ui.painter(), ruler);
    let pointer = response.hover_pos().or(on_ruler.hover_pos());
    if !ui.ctx().egui_wants_keyboard_input()
        && ui.input(|input| input.modifiers.is_none() && input.key_pressed(Key::M))
    {
        actions.push(Action::AddMarker(pointer.map(|pos| canvas.time(pos))));
    }
    navigate(ui, &response, pointer, &canvas, actions);
    if let Some(bar) = hovered
        && !response.dragged()
    {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        if response.clicked() || response.double_clicked() {
            click(bar, response.double_clicked(), actions);
        }
        show_tooltip(ui, &response, document, bar);
    } else if response.clicked() {
        actions.push(Action::Unpin);
    }
}

/// Where and what to draw.
struct Canvas {
    colors: &'static Colors,
    painter: Painter,
    /// The timeline without the ruler.
    area: Rect,
    view: View,
    /// The visible times.
    range: TimeRange,
    pointer: Option<Pos2>,
}

impl Canvas {
    /// The horizontal position of a time. Positions far outside are moved near the edge, because
    /// huge coordinates are inexact.
    fn x(&self, time: Timestamp) -> f32 {
        let width = f64::from(self.area.width());
        self.area.left() + self.view.x_of(time).clamp(-10.0, width + 10.0) as f32
    }

    fn time(&self, pos: Pos2) -> Timestamp {
        let x = f64::from(pos.x - self.area.left());
        Timestamp(self.view.time_at(x).max(0.0) as u64)
    }

    /// Bars shorter than this are joined.
    fn min_ns(&self) -> u64 {
        (self.view.ns_per_px * MIN_BAR) as u64
    }

    fn text(&self, pos: Pos2, align: Align2, text: impl ToString, color: Color32) {
        self.painter.text(pos, align, text, small_font(), color);
    }

    /// A name inside a bar, at its left end or, if that is not visible, at the left edge.
    fn label(&self, bar: Rect, text: &str, color: Color32) {
        let visible = bar.intersect(self.area);
        if visible.width() < MIN_LABEL {
            return;
        }
        self.painter.with_clip_rect(visible).text(
            visible.left_center() + vec2(4.0, 0.0),
            Align2::LEFT_CENTER,
            text,
            small_font(),
            color,
        );
    }

    fn title(&self, top: f32, text: &str, right: Option<String>) {
        let rect = Rect::from_min_size(
            pos2(self.area.left(), top),
            vec2(self.area.width(), TITLE_HEIGHT as f32),
        );
        self.painter.rect_filled(rect, 0.0, self.colors.raised);
        self.label(rect, text, self.colors.text);
        if let Some(right) = right {
            let pos = rect.right_center() - vec2(6.0, 0.0);
            self.text(pos, Align2::RIGHT_CENTER, right, self.colors.text);
        }
    }
}

fn draw_ruler(canvas: &Canvas, painter: &Painter, ruler: Rect) {
    let painter = painter.with_clip_rect(ruler.union(canvas.area));
    painter.rect_filled(ruler, 0.0, canvas.colors.raised);
    let step = ruler_step(canvas.view.ns_per_px, 110.0);
    let first = (canvas.range.start.0 as f64 / step).ceil();
    let count = canvas.range.duration() as f64 / step;
    for i in 0..=count as u32 {
        let time = Timestamp(((first + f64::from(i)) * step) as u64);
        let x = canvas.x(time);
        painter.vline(x, ruler.y_range(), Stroke::new(1.0, canvas.colors.line));
        painter.text(
            pos2(x + 4.0, ruler.center().y),
            Align2::LEFT_CENTER,
            ruler_text(time.0, step),
            small_font(),
            canvas.colors.text,
        );
    }
}

/// The time with as many decimals as the distance of the marks needs.
fn ruler_text(time: u64, step: f64) -> String {
    let (unit, name) = match step {
        1e9.. => (1e9, "s"),
        1e6.. => (1e6, "ms"),
        1e3.. => (1e3, "µs"),
        _ => (1.0, "ns"),
    };
    format!("{:.0} {name}", time as f64 / unit)
}

fn draw_frame_lines(canvas: &Canvas, series: &FrameSeries) {
    let min = (canvas.view.ns_per_px * MIN_FRAME_LINE) as u64;
    let bars: Vec<_> = series.bars(canvas.range, min).collect();
    // Zoomed out, only the few long frames would have lines, which looks like noise.
    let joined = bars.iter().filter(|bar| bar.count > 1).count();
    if joined > bars.len() / 4 {
        return;
    }
    let lines = bars.iter().map(|bar| bar.frame.range.start);
    for time in lines.chain(bars.last().map(|bar| bar.frame.range.end)) {
        let stroke = Stroke::new(1.0, canvas.colors.line);
        let height = canvas.area.y_range();
        canvas.painter.vline(canvas.x(time), height, stroke);
    }
}

/// Draws the name of a thread and its frames. Returns where the lanes begin.
fn draw_thread_title(
    canvas: &Canvas,
    document: &Document,
    index: usize,
    thread: &Thread,
    top: f32,
) -> f32 {
    let lost = (thread.dropped > 0).then(|| {
        trf!(
            "⚠ {} events lost",
            "⚠ {} Ereignisse verloren",
            thread.dropped
        )
    });
    canvas.title(top, &document.thread_names[index], lost);
    let top = top + TITLE_HEIGHT as f32;
    let Some(series) = document.series_of(thread.id) else {
        return top;
    };
    let bottom = top + FRAMES_HEIGHT as f32;
    if top < canvas.area.bottom() && bottom > canvas.area.top() {
        let name = &document.label(series.name).text;
        for bar in series.bars(canvas.range, canvas.min_ns()) {
            let range = bar.frame.range;
            let rect = Rect::from_min_max(
                pos2(canvas.x(range.start), top + 1.0),
                pos2(canvas.x(range.end), bottom - 1.0),
            );
            let color = canvas.colors.frames[bar.frame.id.0 as usize % 2];
            canvas.painter.rect_filled(rect, 0.0, color);
            if bar.count == 1 {
                let time = duration(range.duration());
                canvas.label(
                    rect,
                    &format!("{name} {}  {time}", bar.frame.id.0),
                    canvas.colors.text,
                );
            }
        }
    }
    bottom
}

/// Draws the zones of a thread. With a search, everything but the hits fades. Returns the bar under the pointer.
fn draw_lanes(
    canvas: &Canvas,
    state: &state::State,
    document: &Document,
    thread: &Thread,
    lanes: &Lanes,
    hits: Option<(&Hits, &Lanes)>,
    top: f32,
) -> Option<Bar> {
    let height = state.settings.bar_height as f32;
    // Only the visible lanes; there can be very many.
    let lane_at = |y: f32| ((y - top) / height).max(0.0) as usize;
    let first = lane_at(canvas.area.top());
    let end = (lane_at(canvas.area.bottom()) + 1).min(lanes.depths());

    let mut hovered = None;
    let mut mesh = Mesh::default();
    let mut labels = Vec::new();
    let mut outline = None;
    for depth in first..end {
        let y = top + depth as f32 * height;
        for bar in lanes.bars(thread, depth, canvas.range, canvas.min_ns()) {
            let left = canvas.x(bar.range.start);
            let right = canvas.x(bar.range.end).max(left + 1.0);
            // A gap between neighbours, unless that would make the bar too thin.
            let gap = if right - left > 3.0 { 1.0 } else { 0.0 };
            let rect = Rect::from_min_max(pos2(left, y), pos2(right - gap, y + height - 1.0));
            let Some(zone) = thread.zones.get(bar.zone.index as usize) else {
                continue;
            };
            let label = document.label(zone.name);
            let mut color = label.color;
            let faded = hits.is_some_and(|(hits, _)| bar.count > 1 || !hits.matches(zone.name));
            if faded {
                color = color.lerp_to_gamma(canvas.colors.area, FADED);
            } else if bar.count > 1 {
                color = color.lerp_to_gamma(canvas.colors.area, 0.35);
            }
            if bar.count == 1 && rect.width() >= MIN_LABEL && height >= MIN_LABEL_HEIGHT {
                let on_bar = color::text_on(color);
                let text = if faded {
                    on_bar.lerp_to_gamma(color, 0.5)
                } else {
                    on_bar
                };
                labels.push((rect, &label.text, text));
            }
            mesh.add_colored_rect(rect, color);
            // The whole height counts, so that there are no dead lines between the lanes.
            let target = Rect::from_min_max(pos2(left, y), pos2(right.max(left + 2.0), y + height));
            if canvas
                .pointer
                .is_some_and(|pointer| target.contains(pointer))
            {
                hovered = Some(bar);
                outline = Some((rect, canvas.colors.outline));
            }
            if (bar.count == 1 || is_moment(bar)) && state.pinned == Some(bar.zone) {
                outline = Some((rect, canvas.colors.strong));
            }
        }
        // Hits that are too short to tell apart from their neighbours were joined and faded above.
        // The others are drawn again in the same place.
        let found = hits.map(|(_, lanes)| lanes.bars(thread, depth, canvas.range, canvas.min_ns()));
        for bar in found.into_iter().flatten() {
            let Some(zone) = thread.zones.get(bar.zone.index as usize) else {
                continue;
            };
            let left = canvas.x(bar.range.start);
            let right = canvas.x(bar.range.end);
            if right - left < MIN_LABEL {
                let gap = if right - left > 3.0 { 1.0 } else { 0.0 };
                let right = (right - gap).max(left + MIN_HIT);
                let rect = Rect::from_min_max(pos2(left, y), pos2(right, y + height - 1.0));
                mesh.add_colored_rect(rect, document.label(zone.name).color);
            }
        }
    }
    canvas.painter.add(Shape::mesh(mesh));
    for (rect, text, color) in labels {
        canvas.label(rect, text, color);
    }
    if let Some((rect, color)) = outline {
        let stroke = Stroke::new(2.0, color);
        canvas
            .painter
            .rect_stroke(rect, 0.0, stroke, egui::StrokeKind::Inside);
    }
    hovered
}

fn draw_counter(
    canvas: &Canvas,
    document: &Document,
    counter: &Counter,
    index: &CounterIndex,
    top: f32,
) {
    let label = document.label(counter.name);
    let Some(overall) = index.overall else {
        return canvas.title(top, &label.text, None);
    };
    let at_pointer = canvas.pointer.and_then(|pointer| {
        let time = canvas
            .view
            .time_at(f64::from(pointer.x - canvas.area.left())) as u64;
        let range = TimeRange {
            start: Timestamp(time),
            end: Timestamp(time.saturating_add(1)),
        };
        // Before the first sample there is no value.
        let begun = counter.samples.first()?.time <= range.start;
        begun.then(|| index.extremes(counter, range)).flatten()
    });
    let (min, max) = (value(overall.min), value(overall.max));
    let mut text = trf!("{min} to {max}", "{min} bis {max}");
    if let Some(now) = at_pointer {
        text = trf!("{} here, {text}", "hier {}, {text}", value(now.max));
    }
    canvas.title(top, &label.text, Some(text));

    let top = top + TITLE_HEIGHT as f32 + 2.0;
    let height = CURVE_HEIGHT as f32 - 4.0;
    // Halves, because the difference of two huge numbers may not be a number.
    let span = overall.max / 2.0 - overall.min / 2.0;
    let y = |value: f64| {
        let share = if span > 0.0 {
            (value / 2.0 - overall.min / 2.0) / span
        } else {
            0.5
        };
        top + height * (1.0 - share as f32)
    };
    let color = label.color;
    let mut mesh = Mesh::default();
    let first = counter.samples.first().map_or(Timestamp(0), |s| s.time);
    for column in 0..canvas.area.width().ceil() as u32 {
        let time = |x: u32| canvas.view.time_at(f64::from(x)).max(0.0) as u64;
        let start = time(column);
        let range = TimeRange {
            start: Timestamp(start),
            end: Timestamp(time(column + 1).max(start.saturating_add(1))),
        };
        if range.end <= first || range.start > document.trace.end {
            continue;
        }
        // Outside of the samples the curve ends; without a normal number there is a gap.
        if let Some(Extremes { min, max }) = index.extremes(counter, range) {
            let left = canvas.area.left() + column as f32;
            let corner = |x: f32, y: f32| pos2(left + x, y);
            let upper = y(max);
            let line = Rect::from_min_max(corner(0.0, upper - 0.75), corner(1.0, y(min) + 0.75));
            let below = Rect::from_min_max(corner(0.0, upper), corner(1.0, top + height + 2.0));
            mesh.add_colored_rect(below, color.gamma_multiply(0.25));
            mesh.add_colored_rect(line, color);
        }
    }
    canvas.painter.add(Shape::mesh(mesh));
}

/// Marks a stretch of time: by dragging on the ruler, or anywhere with the right button.
fn mark(
    state: &State,
    ui: &Ui,
    response: &Response,
    on_ruler: &Response,
    canvas: &Canvas,
    actions: &mut Vec<Action>,
) {
    let time = |pos: Pos2| canvas.time(pos);
    // Remembered as a time and at once: a live view goes on moving until the mouse does.
    let pressed_id = Id::unique("pressed time");
    let pressed = ui.input(|input| {
        let pointer = &input.pointer;
        pointer.any_pressed().then(|| pointer.press_origin())?
    });
    if let Some(pos) = pressed {
        ui.data_mut(|data| data.insert_temp(pressed_id, time(pos)));
    }

    let secondary = PointerButton::Secondary;
    let marking = on_ruler.dragged() || response.dragged_by(secondary);
    let released = on_ruler.drag_stopped() || response.drag_stopped_by(secondary);
    if state.marking.is_some()
        && ui.input_mut(|input| input.consume_key(Modifiers::NONE, Key::Escape))
    {
        actions.push(Action::StopMarking);
    } else if marking || released && state.marking.is_some() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        let from = state.marking.map(|(from, _)| from);
        let from = from.or_else(|| ui.data(|data| data.get_temp(pressed_id)));
        let to = ui.input(|input| input.pointer.interact_pos()).map(time);
        if let (Some(from), Some(to)) = (from, to)
            && state.marking != Some((from, to))
        {
            actions.push(Action::Mark(from, to));
        }
        if released {
            actions.push(Action::SelectMarked);
        }
    } else if state.marking.is_some() {
        actions.push(Action::StopMarking);
    } else if on_ruler.clicked() && state.question.range.is_some() {
        actions.push(Action::SelectFrame(None));
    }
    if !marking && on_ruler.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::ResizeHorizontal);
        let help = tr!(
            "Drag to measure a stretch of time. A click removes it",
            "Ziehe, um eine Zeitspanne zu messen. Ein Klick entfernt sie"
        );
        on_ruler.clone().on_hover_text(help);
    }
}

/// Shows the marked time with its length.
fn draw_marked(state: &State, canvas: &Canvas, painter: &Painter, ruler: Rect) {
    let marked = match state.marking {
        Some(_) => state.marked(),
        None => state.question.range,
    };
    let Some(range) = marked else {
        return;
    };
    let whole = ruler.union(canvas.area);
    let painter = painter.with_clip_rect(whole);
    let columns = canvas.x(range.start)..=canvas.x(range.end);
    let below = Rect::from_x_y_ranges(columns.clone(), canvas.area.y_range());
    painter.rect_filled(below, 0.0, canvas.colors.marked);
    let above = Rect::from_x_y_ranges(columns, ruler.y_range());
    painter.rect_filled(above, 0.0, canvas.colors.selected);
    for x in [below.left(), below.right()] {
        painter.vline(x, whole.y_range(), Stroke::new(1.0, canvas.colors.strong));
    }

    let text = duration(range.duration());
    let galley = painter.layout_no_wrap(text, small_font(), canvas.colors.strong);
    // In the middle of what is visible, and beside it if it is too narrow.
    let visible = above.intersect(ruler);
    if visible.width() < 0.0 {
        return;
    }
    let mut label = Rect::from_center_size(visible.center(), galley.size() + vec2(8.0, 0.0));
    if visible.width() < label.width() {
        label = label.translate(vec2(visible.right() - label.left(), 0.0));
        if label.right() > ruler.right() {
            label = label.translate(vec2(visible.left() - label.right(), 0.0));
        }
        let ground = Rect::from_x_y_ranges(label.x_range(), ruler.y_range());
        painter.rect_filled(ground, 0.0, canvas.colors.selected);
    }
    painter.galley(label.min + vec2(4.0, 0.0), galley, canvas.colors.strong);
}

/// Shows the markers as lines, with their names on the ruler.
fn draw_markers(markers: &[Marker], canvas: &Canvas, painter: &Painter, ruler: Rect) {
    let whole = ruler.union(canvas.area);
    let painter = painter.with_clip_rect(whole);
    let visible = |marker: &&Marker| {
        marker.range.end >= canvas.range.start && marker.range.start <= canvas.range.end
    };
    let mut markers = markers.iter().filter(visible).peekable();
    while let Some(marker) = markers.next() {
        let (left, right) = (canvas.x(marker.range.start), canvas.x(marker.range.end));
        let (strong, shade) = (canvas.colors.strong, canvas.colors.marker_shade);
        let line = marker.color.lerp_to_gamma(strong, shade);
        let stroke = Stroke::new(1.0, line);
        painter.vline(left, whole.y_range(), stroke);
        if marker.range.duration() > 0 {
            let below = Rect::from_x_y_ranges(left..=right, canvas.area.y_range());
            painter.rect_filled(below, 0.0, line.gamma_multiply(MARKER_GROUND));
            painter.vline(right, whole.y_range(), stroke);
        }
        // The name goes on until the next marker begins.
        let start = left.max(ruler.left());
        let next = markers.peek().map(|next| canvas.x(next.range.start));
        let ink = color::text_on(marker.color);
        let galley = painter.layout_no_wrap(marker.name.clone(), small_font(), ink);
        let end = (start + galley.size().x + 8.0).min(next.unwrap_or(f32::INFINITY));
        let flag = Rect::from_x_y_ranges(start..=end.max(start + 3.0), ruler.y_range());
        painter.rect_filled(flag, 0.0, marker.color);
        let pos = pos2(start + 4.0, flag.center().y - galley.size().y / 2.0);
        painter
            .with_clip_rect(flag.intersect(whole))
            .galley(pos, galley, ink);
    }
}

/// Moves and zooms with the mouse.
fn navigate(
    ui: &Ui,
    response: &Response,
    pointer: Option<Pos2>,
    canvas: &Canvas,
    actions: &mut Vec<Action>,
) {
    if response.dragged() && !response.dragged_by(PointerButton::Secondary) {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let delta = response.drag_delta();
        if delta != Vec2::ZERO {
            actions.push(Action::Move {
                dx: delta.x.into(),
                dy: delta.y.into(),
            });
        }
    }
    let Some(pointer) = pointer else {
        return;
    };
    let (wheel, pinch) = ui.input(|input| (input.smooth_scroll_delta(), input.zoom_delta()));
    // The wheel turns by 40 to 120 points per step; this makes a step about a third wider.
    let factor = f64::from(pinch) * (f64::from(wheel.y) / 200.0).exp();
    if factor != 1.0 {
        actions.push(Action::Zoom {
            factor,
            x: (pointer.x - canvas.area.left()).into(),
        });
    }
    // Shift turns the wheel sideways.
    if wheel.x != 0.0 {
        actions.push(Action::Move {
            dx: wheel.x.into(),
            dy: 0.0,
        });
    }
}

fn click(bar: Bar, double: bool, actions: &mut Vec<Action>) {
    if double {
        actions.push(Action::Show(bar.range));
    }
    if bar.count == 1 || is_moment(bar) {
        actions.push(Action::Pin(bar.zone));
    }
}

/// Whether nothing in this bar lasted long enough to be measured, so that zooming in does not
/// help.
fn is_moment(bar: Bar) -> bool {
    bar.range.duration() == 0
}

fn show_tooltip(ui: &Ui, response: &Response, document: &Document, bar: Bar) {
    let Some((_, zone)) = document.zone(bar.zone) else {
        return;
    };
    egui::Tooltip::always_open(
        ui.ctx().clone(),
        ui.layer_id(),
        response.id.with("tooltip"),
        egui::PopupAnchor::Pointer,
    )
    .gap(12.0)
    .show(|ui| {
        if bar.count == 1 {
            ui.strong(&document.label(zone.name).text);
            for line in details::summary(document, bar.zone) {
                ui.label(line);
            }
        } else {
            ui.strong(trf!("{} short zones", "{} kurze Zonen", bar.count));
            if is_moment(bar) {
                ui.label(tr!(
                    "All at the same moment, too short to measure",
                    "Alle im selben Moment, zu kurz zum Messen"
                ));
            } else {
                ui.label(trf!(
                    "Together {}",
                    "Zusammen {}",
                    duration(bar.range.duration())
                ));
                ui.label(tr!("Double-click to zoom in", "Doppelklick zoomt heran"));
            }
        }
    });
}
