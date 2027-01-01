//! The flame graph in the analysis panel.

use egui::{
    Align2, CursorIcon, Id, Mesh, Pos2, Rect, Response, Sense, Shape, Stroke, StrokeKind, Ui, pos2,
    vec2,
};
use trace_core::flame::{Flame, FlameBar};

use crate::analysis::Analysis;
use crate::color;
use crate::document::Document;
use crate::format::duration;
use crate::language::{decimal, tr, trf};
use crate::state::{Action, State};

const ROW_HEIGHT: f32 = 20.0;
/// Bars narrower than this are left out, together with everything inside them.
const MIN_BAR: f32 = 0.5;
/// Bars narrower than this have no text.
const MIN_LABEL: f32 = 40.0;

pub(super) fn show(
    state: &State,
    document: &Document,
    analysis: &Analysis,
    ui: &mut Ui,
    actions: &mut Vec<Action>,
) {
    let flame = &analysis.flame;
    if flame.total == 0 {
        ui.weak(tr!(
            "Nothing was measured here.",
            "Hier wurde nichts gemessen."
        ));
        return;
    }
    let focus = state.flame_focus.filter(|&position| {
        let bar = flame.bars.get(position);
        // A bar without a length cannot be enlarged.
        bar.is_some_and(|bar| bar.total > 0)
    });
    // Always there, so that the bars do not move when one is clicked.
    ui.horizontal(|ui| {
        if focus.is_none() {
            ui.weak(tr!(
                "Click a bar to enlarge it. Wider bars took more time.",
                "Klicke auf einen Balken, um ihn zu vergrößern. Breitere Balken brauchten mehr \
                 Zeit."
            ));
        } else if ui
            .button(tr!("Show everything", "Alles anzeigen"))
            .clicked()
        {
            actions.push(Action::FocusFlame(None));
        }
    });

    let view = View::new(flame, focus);
    let size = vec2(ui.available_width(), view.depths as f32 * ROW_HEIGHT);
    let (_, area) = ui.allocate_space(size);
    // The empty space below the bars can be clicked too.
    let bottom = area.bottom().max(ui.clip_rect().bottom());
    let clickable = area.with_max_y(bottom);
    // A fixed id: the automatic one could change between pressing and releasing the button.
    let response = ui.interact(clickable, Id::unique("flame graph"), Sense::click());
    if let Some(position) = draw(&view, document, ui, area, response.hover_pos()) {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        if response.clicked() {
            actions.push(Action::FocusFlame(Some(position)));
        }
        show_tooltip(ui, &response, document, flame, &flame.bars[position]);
    } else if response.clicked() && focus.is_some() {
        actions.push(Action::FocusFlame(None));
    }
}

/// The part of the flame graph that is shown.
struct View<'a> {
    bars: &'a [FlameBar],
    /// The enlarged bar.
    focus: Option<usize>,
    /// The time at the left edge.
    start: u64,
    /// The time that fills the width.
    total: u64,
    /// How many rows there are.
    depths: u32,
}

impl<'a> View<'a> {
    fn new(flame: &'a Flame, focus: Option<usize>) -> Self {
        let bar = focus.and_then(|position| flame.bars.get(position));
        Self {
            bars: &flame.bars,
            focus,
            start: bar.map_or(0, |bar| bar.start),
            total: bar.map_or(flame.total, |bar| bar.total),
            depths: bar.map_or(flame.depths, |bar| bar.depths),
        }
    }

    /// Calls `found` for all bars in these rows that are wide enough to be seen, with their left
    /// and right edge in pixels. Bars around the enlarged one fill the width.
    fn for_each(&self, first: u32, last: u32, width: f32, mut found: impl FnMut(usize, f32, f32)) {
        let bar = |position: Option<usize>| self.bars.get(position?);
        let mut around = bar(self.focus).and_then(|bar| bar.parent);
        while let Some(position) = around {
            let depth = self.bars[position].depth;
            if (first..=last).contains(&depth) {
                found(position, 0.0, width);
            }
            around = self.bars[position].parent;
        }

        let scale = f64::from(width) / self.total as f64;
        let end = bar(self.focus).map_or(self.bars.len(), |bar| bar.end);
        let mut position = self.focus.unwrap_or(0);
        while position < end {
            let bar = &self.bars[position];
            let bar_width = (bar.total as f64 * scale) as f32;
            if bar_width < MIN_BAR {
                // The bars to the right are not longer, so they are left out too.
                position = bar.parent.map_or(end, |parent| self.bars[parent].end);
                continue;
            }
            if bar.depth >= first && bar.depth <= last {
                let left = (bar.start.saturating_sub(self.start) as f64 * scale) as f32;
                found(position, left, left + bar_width);
            }
            position = if bar.depth < last {
                position + 1
            } else {
                bar.end
            };
        }
    }
}

/// Draws the visible bars. Returns the one under the pointer.
fn draw(
    view: &View,
    document: &Document,
    ui: &Ui,
    area: Rect,
    pointer: Option<Pos2>,
) -> Option<usize> {
    let visible = ui.clip_rect().intersect(area);
    let row_at = |y: f32| ((y - area.top()) / ROW_HEIGHT).max(0.0) as u32;
    let background = ui.visuals().panel_fill;
    let mut hovered = None;
    let mut mesh = Mesh::default();
    let mut labels = Vec::new();
    let (first, last) = (row_at(visible.top()), row_at(visible.bottom()));
    view.for_each(first, last, area.width(), |position, left, right| {
        let bar = &view.bars[position];
        let top = area.top() + bar.depth as f32 * ROW_HEIGHT;
        let (left, right) = (area.left() + left, area.left() + right);
        // A gap between neighbours, unless that would make the bar too thin.
        let gap = if right - left > 3.0 { 1.0 } else { 0.0 };
        let rect = Rect::from_min_max(pos2(left, top), pos2(right - gap, top + ROW_HEIGHT - 1.0));
        let label = document.label(bar.name);
        let mut color = label.color;
        if view.focus.is_some_and(|focus| position < focus) {
            color = color.lerp_to_gamma(background, 0.5);
        }
        mesh.add_colored_rect(rect, color);
        if rect.width() >= MIN_LABEL {
            labels.push((rect, &label.text, color::text_on(color)));
        }
        // The whole height counts, so that there are no dead lines between the rows.
        let target = Rect::from_min_max(rect.min, pos2(right, top + ROW_HEIGHT));
        if pointer.is_some_and(|pointer| target.contains(pointer)) {
            hovered = Some((position, rect));
        }
    });

    let painter = ui.painter();
    painter.add(Shape::mesh(mesh));
    for (rect, text, color) in labels {
        painter
            .with_clip_rect(rect.shrink2(vec2(2.0, 0.0)).intersect(visible))
            .text(
                rect.left_center() + vec2(4.0, 0.0),
                Align2::LEFT_CENTER,
                text,
                super::look::small_font(),
                color,
            );
    }
    let (position, rect) = hovered?;
    let stroke = Stroke::new(2.0, super::look::colors(ui).outline);
    painter.rect_stroke(rect, 0.0, stroke, StrokeKind::Inside);
    Some(position)
}

fn show_tooltip(ui: &Ui, response: &Response, document: &Document, flame: &Flame, bar: &FlameBar) {
    egui::Tooltip::always_open(
        ui.ctx().clone(),
        ui.layer_id(),
        response.id.with("tooltip"),
        egui::PopupAnchor::Pointer,
    )
    .gap(12.0)
    .show(|ui| {
        ui.strong(&document.label(bar.name).text);
        let share = bar.total as f64 / flame.total as f64 * 100.0;
        ui.label(trf!(
            "{}, {} % of everything",
            "{}, {} % von allem",
            duration(bar.total),
            decimal(format!("{share:.1}"))
        ));
        ui.label(trf!(
            "{} in itself",
            "{} davon selbst",
            duration(bar.self_time)
        ));
        let zones = if bar.count == 1 {
            tr!("zone", "Zone")
        } else {
            tr!("zones", "Zonen")
        };
        ui.label(format!("{} {zones}", bar.count));
    });
}

#[cfg(test)]
mod tests {
    use egui::{Pos2, pos2};
    use trace_core::flame::{Flame, FlameBar};
    use trace_format::StringId;

    use super::super::details;
    use super::super::tests::{HEIGHT, WIDTH, document, shows, state, with_demo};
    use super::{MIN_BAR, ROW_HEIGHT, View};
    use crate::headless::Headless;
    use crate::state::Action;

    fn click_button(program: &mut Headless, label: &str) {
        let button = program.button(label).unwrap();
        program.click(button, 1);
    }

    /// The program with the flame graph, and the top of its outermost row.
    fn with_flame() -> (Headless, f32) {
        let mut program = with_demo();
        click_button(&mut program, "Flame graph");
        program.wait();
        let panel = HEIGHT - details::HEIGHT - state(&program).settings.page_height;
        let mut rows = (0..120).map(|y| panel + y as f32);
        let top = rows.find(|&y| {
            program.move_to(pos2(20.0, y));
            shows(&program, "% of everything")
        });
        (program, top.expect("no bars"))
    }

    fn flame(program: &Headless) -> &Flame {
        &state(program).analysis.as_ref().unwrap().flame
    }

    fn name(program: &Headless, position: usize) -> String {
        let name = flame(program).bars[position].name;
        document(program).label(name).text.clone()
    }

    /// The position of the first bar with this name.
    fn find(program: &Headless, wanted: &str) -> usize {
        let mut positions = 0..flame(program).bars.len();
        positions
            .find(|&position| name(program, position) == wanted)
            .unwrap()
    }

    fn in_row(top: f32, depth: u32, x: f32) -> Pos2 {
        pos2(x, top + (depth as f32 + 0.5) * ROW_HEIGHT)
    }

    /// The left end of a bar while everything is shown.
    fn place(program: &Headless, top: f32, position: usize) -> Pos2 {
        const MARGIN: f32 = 8.0;
        let flame = flame(program);
        let bar = &flame.bars[position];
        let share = bar.start as f64 / flame.total as f64;
        let x = MARGIN + share as f32 * (WIDTH - 2.0 * MARGIN);
        in_row(top, bar.depth, x + 5.0)
    }

    #[test]
    fn the_tooltip_explains_a_bar() {
        let (mut program, top) = with_flame();
        let scene = find(&program, "Draw Scene");
        program.move_to(place(&program, top, scene));
        let bar = flame(&program).bars[scene];
        assert!(shows(&program, "Draw Scene"));
        assert!(shows(&program, &format!("{} zones", bar.count)));
        assert!(shows(&program, "in itself"));
        let share = bar.total as f64 / flame(&program).total as f64 * 100.0;
        assert!(shows(&program, &format!("{share:.1} % of everything")));
        program.move_to(pos2(20.0, 5.0));
        assert!(!shows(&program, "% of everything"));
    }

    #[test]
    fn a_click_enlarges_a_bar_and_a_click_on_an_outer_bar_goes_back() {
        let (mut program, top) = with_flame();
        let (outer, inner) = (find(&program, "Render Frame"), find(&program, "Shadows"));
        let right = WIDTH - 30.0;
        program.click(place(&program, top, inner), 1);
        assert_eq!(state(&program).flame_focus, Some(inner));
        // Now both fill the width.
        for (depth, position) in [(0, outer), (1, inner)] {
            program.move_to(in_row(top, depth, right));
            assert!(shows(&program, &name(&program, position)), "{depth}");
            assert!(shows(&program, "% of everything"));
        }
        program.click(in_row(top, 0, right), 1);
        assert_eq!(state(&program).flame_focus, Some(outer));
        click_button(&mut program, "Show everything");
        assert_eq!(state(&program).flame_focus, None);
        assert!(program.button("Show everything").is_none());
    }

    #[test]
    fn a_click_on_nothing_shows_everything() {
        let (mut program, top) = with_flame();
        let present = find(&program, "Present");
        program.click(place(&program, top, present), 1);
        assert_eq!(state(&program).flame_focus, Some(present));
        // Below the bars.
        program.click(in_row(top, 3, 20.0), 1);
        assert_eq!(state(&program).flame_focus, None);
    }

    #[test]
    fn a_wrong_focus_shows_everything() {
        let (mut program, top) = with_flame();
        let effect = program.app.state.apply(Action::FocusFlame(Some(1 << 40)));
        assert!(effect.is_none());
        program.move_to(in_row(top, 0, 20.0));
        assert!(shows(&program, "% of everything"));
        assert!(program.button("Show everything").is_none());
    }

    /// An outermost bar of 1000 with bars of 900 and many of 1 inside. Each of them has one more
    /// bar inside, which is as long.
    fn many_narrow_bars() -> Flame {
        let bar = |depth, start, total, parent, end| FlameBar {
            name: StringId(0),
            depth,
            start,
            total,
            self_time: 0,
            count: 1,
            parent,
            end,
            depths: 3,
        };
        let mut bars = vec![bar(0, 0, 1_000, None, 203)];
        let starts = std::iter::once((0, 900)).chain((900..1_000).map(|start| (start, 1)));
        for (start, total) in starts {
            let position = bars.len();
            bars.push(bar(1, start, total, Some(0), position + 2));
            bars.push(bar(2, start, total, Some(position), position + 2));
        }
        Flame {
            bars,
            total: 1_000,
            depths: 3,
        }
    }

    fn visible(flame: &Flame, focus: Option<usize>, rows: (u32, u32), width: f32) -> Vec<usize> {
        let mut found = Vec::new();
        View::new(flame, focus).for_each(rows.0, rows.1, width, |position, left, right| {
            assert!(left >= 0.0 && right <= width + 0.01 && right - left >= MIN_BAR);
            found.push(position);
        });
        found
    }

    #[test]
    fn only_visible_bars_are_visited() {
        let flame = many_narrow_bars();
        assert_eq!(visible(&flame, None, (0, 9), 100.0), [0, 1, 2]);
        assert_eq!(visible(&flame, None, (0, 9), 1_000.0).len(), 203);
        assert_eq!(visible(&flame, None, (0, 1), 1_000.0).len(), 102);
        assert_eq!(visible(&flame, None, (2, 2), 100.0), [2]);
        // The bars around the enlarged one stay, but not those next to it.
        assert_eq!(visible(&flame, Some(3), (0, 9), 100.0), [0, 3, 4]);
        assert_eq!(visible(&flame, Some(4), (1, 9), 100.0), [3, 4]);
    }

    #[test]
    fn an_empty_flame_graph_is_explained() {
        let mut program = with_demo();
        click_button(&mut program, "Flame graph");
        program.wait();
        program.app.state.analysis.as_mut().unwrap().flame = Flame::default();
        program.move_to(pos2(20.0, 5.0));
        assert!(shows(&program, "Nothing was measured here."));
    }
}
