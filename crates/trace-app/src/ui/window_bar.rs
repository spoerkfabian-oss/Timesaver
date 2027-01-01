//! The window's own frame: the row at the top with the title and the buttons, and the edges that
//! change the size. The system draws none of this for a window without decorations. It looks and
//! works like the one of Musiton.
//!
//! The buttons are drawn from three plain shapes (a bar, a frame, a square), each with a
//! gradient of two colours from the upper left to the lower right, soft at rest and full under
//! the mouse.

use egui::{
    Align2, Color32, CursorIcon, Frame, Mesh, Painter, Panel, PointerButton, Pos2, Rect,
    ResizeDirection, Response, Sense, Ui, ViewportCommand, pos2, vec2,
};

use super::look;
use crate::language::tr;

/// Height of the row at the top.
const HEIGHT: f32 = 28.0;
/// Width of a button.
const BUTTON: f32 = 42.0;
/// Size of its picture (a multiple of 4, so that its parts lie on whole points).
const ICON: f32 = 16.0;
/// How close to the window's edge the mouse changes its size.
const EDGE: f32 = 5.0;
/// The same along an edge from a corner.
const CORNER: f32 = 14.0;

/// What a button does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Button {
    Minimize,
    /// Full size, or back.
    Maximize,
    Close,
}

impl Button {
    /// The gradient's two colours, upper left and lower right: soft at rest (a little deeper on
    /// a light row, where they would fade away), full under the mouse.
    fn colors(self, hovered: bool, dark: bool) -> (Color32, Color32) {
        let rgb = Color32::from_rgb;
        let (full, soft) = match self {
            Self::Minimize => (
                (rgb(255, 228, 92), rgb(255, 61, 139)),
                (rgb(255, 243, 168), rgb(255, 122, 176)),
            ),
            Self::Maximize => (
                (rgb(47, 243, 224), rgb(122, 44, 255)),
                (rgb(157, 255, 245), rgb(168, 120, 255)),
            ),
            Self::Close => (
                (rgb(255, 176, 46), rgb(224, 0, 45)),
                (rgb(255, 212, 138), rgb(255, 74, 102)),
            ),
        };
        let between = |a: Color32, b: Color32| a.lerp_to_gamma(b, 0.5);
        match (hovered, dark) {
            (true, _) => full,
            (false, true) => soft,
            (false, false) => (between(soft.0, full.0), between(soft.1, full.1)),
        }
    }

    /// Its picture inside `r`: rectangles without overlaps.
    fn shape(self, r: Rect) -> Vec<Rect> {
        let q = r.width() / 4.0;
        let part = |x0: f32, y0: f32, x1: f32, y1: f32| {
            Rect::from_min_max(r.min + vec2(x0, y0) * q, r.min + vec2(x1, y1) * q)
        };
        match self {
            Self::Minimize => vec![part(0.0, 3.0, 4.0, 4.0)],
            Self::Maximize => vec![
                part(0.0, 0.0, 4.0, 1.0),
                part(0.0, 1.0, 1.0, 3.0),
                part(3.0, 1.0, 4.0, 3.0),
                part(0.0, 3.0, 4.0, 4.0),
            ],
            Self::Close => vec![r],
        }
    }
}

/// Fills `parts` of `whole` with one gradient that runs over all of `whole`.
fn gradient(painter: &Painter, whole: Rect, parts: &[Rect], (from, to): (Color32, Color32)) {
    let color = |p: Pos2| {
        let along = (p - whole.min) / whole.size();
        from.lerp_to_gamma(to, ((along.x + along.y) / 2.0).clamp(0.0, 1.0))
    };
    let mut mesh = Mesh::default();
    for r in parts {
        let first = mesh.vertices.len() as u32;
        for p in [
            r.left_top(),
            r.right_top(),
            r.right_bottom(),
            r.left_bottom(),
        ] {
            mesh.colored_vertex(p, color(p));
        }
        mesh.add_triangle(first, first + 1, first + 2);
        mesh.add_triangle(first, first + 2, first + 3);
    }
    painter.add(mesh);
}

fn button(ui: &mut Ui, rect: Rect, kind: Button, name: &str) -> Response {
    let resp = ui.interact(rect, ui.scope_id().with(("window", name)), Sense::click());
    resp.widget_info(|| egui::WidgetInfo::labeled(egui::Role::Button, ui.is_enabled(), name));
    let hovered = resp.hovered() || resp.has_focus();
    if hovered {
        let shade = look::colors(ui).strong.gamma_multiply(0.08);
        ui.painter().rect_filled(rect, 0.0, shade);
    }
    let corner = (rect.center() - vec2(ICON, ICON) / 2.0).round();
    let icon = Rect::from_min_size(corner, vec2(ICON, ICON));
    let colors = kind.colors(hovered, ui.visuals().dark_mode);
    let parts = kind.shape(icon);
    let whole = parts.iter().copied().reduce(|a, b| a.union(b));
    gradient(ui.painter(), whole.unwrap_or(icon), &parts, colors);
    resp.on_hover_text(name)
}

fn is_maximized(ui: &Ui) -> bool {
    ui.input(|i| i.viewport().maximized.unwrap_or(false))
}

/// Lets the system move or resize the window with the pressed mouse. It keeps the release of
/// the button for itself, so egui would think it still down and ignore the next press.
fn hand_over(ctx: &egui::Context, command: ViewportCommand) {
    ctx.send_viewport_cmd(command);
    ctx.stop_dragging();
    ctx.input_mut(|i| i.pointer = egui::PointerState::default());
}

/// The row at the top: `title` in the middle, the buttons at the right end. Dragging the row
/// moves the window, a double click makes it full size and back.
pub(super) fn show(title: &str, ui: &mut Ui) {
    Panel::top("window bar")
        .exact_size(HEIGHT)
        .frame(Frame::new().fill(look::colors(ui).area))
        .show_separator_line(false)
        .show(ui, |ui| row(title, ui));
}

fn row(title: &str, ui: &mut Ui) {
    let maximized = is_maximized(ui);
    let (row, drag) = ui.allocate_exact_size(ui.available_size(), Sense::click_and_drag());
    let ctx = ui.ctx().clone();
    if drag.double_clicked_by(PointerButton::Primary) {
        ctx.send_viewport_cmd(ViewportCommand::Maximized(!maximized));
    } else if drag.drag_started_by(PointerButton::Primary) {
        hand_over(&ctx, ViewportCommand::StartDrag);
    }
    let split = row.right() - 3.0 * BUTTON;
    let words = Rect::from_min_max(row.min, pos2(split - 8.0, row.bottom()));
    let color = ui.visuals().weak_text_color();
    let font = egui::TextStyle::Body.resolve(ui.style());
    let text = ui.painter().layout_no_wrap(title.to_owned(), font, color);
    // In the middle of the window if there is room.
    let x = row.center().x.min(words.right() - text.size().x / 2.0);
    let at = Align2::CENTER_CENTER
        .anchor_size(pos2(x, row.center().y), text.size())
        .min;
    ui.painter().with_clip_rect(words).galley(at, text, color);
}

/// The buttons at the right end of the row at the top. They come after the edges, which would
/// keep the clicks in the corner for themselves.
fn buttons(ui: &mut Ui) {
    let maximized = is_maximized(ui);
    let window = ui.ctx().content_rect();
    let split = window.right() - 3.0 * BUTTON;
    let full = if maximized {
        tr!("Restore", "Verkleinern")
    } else {
        tr!("Maximize", "Maximieren")
    };
    let buttons = [
        (
            Button::Minimize,
            tr!("Minimize", "Minimieren"),
            ViewportCommand::Minimized(true),
        ),
        (
            Button::Maximize,
            full,
            ViewportCommand::Maximized(!maximized),
        ),
        (
            Button::Close,
            tr!("Close", "Schließen"),
            ViewportCommand::Close,
        ),
    ];
    for (i, (kind, name, command)) in buttons.into_iter().enumerate() {
        let left = split + i as f32 * BUTTON;
        let rect = Rect::from_min_size(pos2(left, window.top()), vec2(BUTTON, HEIGHT));
        if button(ui, rect, kind, name).clicked() {
            ui.ctx().send_viewport_cmd(command);
        }
    }
}

/// The parts of a window `r` where its size can be changed. Corners come last: they lie on
/// top of the edges.
fn edges(r: Rect) -> [(ResizeDirection, CursorIcon, Rect); 8] {
    use ResizeDirection as D;
    let (min, max) = (r.min, r.max);
    let zone = |x0, y0, x1, y1| Rect::from_min_max(pos2(x0, y0), pos2(x1, y1));
    let corner = |x: f32, y: f32| {
        Rect::from_center_size(pos2(x, y), vec2(CORNER, CORNER) * 2.0).intersect(r)
    };
    [
        (
            D::North,
            CursorIcon::ResizeNorth,
            zone(min.x, min.y, max.x, min.y + EDGE / 2.0),
        ),
        (
            D::South,
            CursorIcon::ResizeSouth,
            zone(min.x, max.y - EDGE, max.x, max.y),
        ),
        (
            D::West,
            CursorIcon::ResizeWest,
            zone(min.x, min.y, min.x + EDGE, max.y),
        ),
        (
            D::East,
            CursorIcon::ResizeEast,
            zone(max.x - EDGE, min.y, max.x, max.y),
        ),
        (
            D::NorthWest,
            CursorIcon::ResizeNorthWest,
            corner(min.x, min.y),
        ),
        (
            D::NorthEast,
            CursorIcon::ResizeNorthEast,
            corner(max.x, min.y),
        ),
        (
            D::SouthWest,
            CursorIcon::ResizeSouthWest,
            corner(min.x, max.y),
        ),
        (
            D::SouthEast,
            CursorIcon::ResizeSouthEast,
            corner(max.x, max.y),
        ),
    ]
}

/// The parts of the frame that lie on top of everything else. Call it last.
pub(super) fn frame(ui: &mut Ui) {
    resize(ui);
    buttons(ui);
}

/// Lets the mouse change the window's size at its edges and draws a thin line around it.
fn resize(ui: &mut Ui) {
    if is_maximized(ui) || ui.input(|i| i.viewport().fullscreen.unwrap_or(false)) {
        return;
    }
    let window = ui.ctx().content_rect();
    let near = |p: Pos2| !window.shrink(EDGE).contains(p);
    // Corners only reach as far inwards as the edges do: the rest belongs to the content.
    // A fast mouse has left the edge before the drag begins.
    let used = ui.input(|i| {
        let pointer = &i.pointer;
        pointer.latest_pos().is_some_and(near) || pointer.press_origin().is_some_and(near)
    });
    if used {
        for (i, (direction, cursor, zone)) in edges(window).into_iter().enumerate() {
            let id = ui.scope_id().with(("window edge", i));
            // Only dragging would begin with the press, before it can become a click on a button.
            let resp = ui
                .interact(zone, id, Sense::click_and_drag())
                .on_hover_cursor(cursor);
            if resp.drag_started_by(PointerButton::Primary) {
                hand_over(ui.ctx(), ViewportCommand::BeginResize(direction));
            }
        }
    }
    let line = ui.visuals().window_stroke;
    ui.painter()
        .rect_stroke(window, 0.0, line, egui::StrokeKind::Inside);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pictures_stay_inside_and_do_not_overlap() {
        let r = Rect::from_min_size(pos2(10.0, 20.0), vec2(ICON, ICON));
        for (kind, share) in [
            (Button::Minimize, 0.25),
            (Button::Maximize, 0.75),
            (Button::Close, 1.0),
        ] {
            let parts = kind.shape(r);
            assert!(parts.iter().all(|p| r.contains_rect(*p)));
            let area: f32 = parts.iter().map(|p| p.area()).sum();
            assert_eq!(area, share * r.area(), "{kind:?}");
        }
    }
}
