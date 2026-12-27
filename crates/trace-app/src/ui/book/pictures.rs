//! The drawings of the book. They are made of boxes, so they are sharp at every size.

use egui::{Align2, Color32, Rect, Sense, Stroke, Ui, pos2, vec2};

use crate::color::text_on;
use crate::ui::look::{Colors, colors, small_font};

/// Everything is drawn for this width and becomes narrower in a small window.
const WIDTH: f32 = 560.0;

pub(super) struct Picture {
    height: f32,
    boxes: &'static [Box],
}

#[derive(Clone, Copy)]
enum Paint {
    /// Text on the ground of the picture.
    Nothing,
    /// The same in every look, like the zones.
    Always(Color32),
    /// A colour of the window.
    Of(fn(&Colors) -> Color32),
}

const RAISED: Paint = Paint::Of(|colors| colors.raised);
const SELECTED: Paint = Paint::Of(|colors| colors.selected);
const ACCENT_QUIET: Paint = Paint::Of(|colors| colors.accent_quiet);
const GOOD: Paint = Paint::Of(|colors| colors.good);
const BAD: Paint = Paint::Of(|colors| colors.bad);
const TEXT: Paint = Paint::Of(|colors| colors.text);

struct Box {
    /// Left, top, width and height.
    place: [f32; 4],
    paint: Paint,
    text: &'static str,
}

const fn bar(place: [f32; 4], paint: Paint, text: &'static str) -> Box {
    Box { place, paint, text }
}

/// Text on the ground of the picture.
const fn note(x: f32, y: f32, text: &'static str) -> Box {
    bar([x, y, 0.0, 16.0], Paint::Nothing, text)
}

pub(super) fn draw(picture: &Picture, ui: &mut Ui) {
    let width = ui.available_width().min(WIDTH);
    let (area, _) = ui.allocate_exact_size(vec2(width, picture.height), Sense::hover());
    let painter = ui.painter().with_clip_rect(area.intersect(ui.clip_rect()));
    let colors = colors(ui);
    painter.rect_filled(area, 0.0, colors.sunken);
    let narrower = width / WIDTH;
    for one in picture.boxes {
        let [left, top, width, height] = one.place;
        let min = area.min + vec2(left * narrower, top);
        let rect = Rect::from_min_size(min, vec2(width * narrower, height));
        let color = match one.paint {
            Paint::Nothing => None,
            Paint::Always(color) => Some(color),
            Paint::Of(color) => Some(color(colors)),
        };
        if let Some(color) = color {
            painter.rect_filled(rect, 0.0, color);
        }
        if color == Some(colors.raised) {
            painter.hline(rect.x_range(), rect.bottom(), Stroke::new(1.0, colors.line));
        }
        let (ink, clip) = color.map_or((colors.text, area), |color| (text_on(color), rect));
        painter
            .with_clip_rect(clip.intersect(painter.clip_rect()))
            .text(
                pos2(rect.left() + 4.0, rect.center().y),
                Align2::LEFT_CENTER,
                one.text,
                small_font(),
                ink,
            );
    }
}

const PINK: Paint = Paint::Always(Color32::from_rgb(178, 108, 160));
const BLUE: Paint = Paint::Always(Color32::from_rgb(86, 135, 196));
const ORANGE: Paint = Paint::Always(Color32::from_rgb(196, 125, 116));
const OLIVE: Paint = Paint::Always(Color32::from_rgb(150, 160, 84));
const SLATE: Paint = Paint::Always(Color32::from_rgb(92, 104, 118));
const PURPLE: Paint = Paint::Always(Color32::from_rgb(134, 117, 190));
const YELLOW: Paint = Paint::Always(Color32::from_rgb(255, 210, 80));
const SKY: Paint = Paint::Always(Color32::from_rgb(90, 200, 250));

pub(super) const TIMELINE: Picture = Picture {
    height: 146.0,
    boxes: &[
        bar([0.0, 0.0, 560.0, 20.0], RAISED, "0 ms"),
        note(180.0, 2.0, "5 ms"),
        note(360.0, 2.0, "10 ms"),
        bar([0.0, 22.0, 560.0, 18.0], RAISED, "Render Thread"),
        bar(
            [10.0, 42.0, 380.0, 19.0],
            PINK,
            "Render: wide, so it took long",
        ),
        bar([392.0, 42.0, 160.0, 19.0], SLATE, "Wait"),
        bar([20.0, 62.0, 90.0, 19.0], BLUE, "Shadows"),
        bar([112.0, 62.0, 200.0, 19.0], ORANGE, "Draw: a part of Render"),
        bar([314.0, 62.0, 50.0, 19.0], OLIVE, "Effects"),
        bar(
            [0.0, 88.0, 560.0, 18.0],
            RAISED,
            "Physics Thread: works at the same time",
        ),
        bar([10.0, 108.0, 120.0, 19.0], PURPLE, "Physics"),
    ],
};

pub(super) const STUTTER: Picture = Picture {
    height: 104.0,
    boxes: &[
        bar([10.0, 58.0, 38.0, 40.0], ACCENT_QUIET, ""),
        bar([50.0, 56.0, 38.0, 42.0], ACCENT_QUIET, ""),
        bar([90.0, 59.0, 38.0, 39.0], ACCENT_QUIET, ""),
        bar([130.0, 57.0, 38.0, 41.0], ACCENT_QUIET, ""),
        bar([170.0, 12.0, 38.0, 86.0], BAD, ""),
        note(210.0, 14.0, "This frame took 39 ms: a stutter"),
        bar([210.0, 58.0, 38.0, 40.0], ACCENT_QUIET, ""),
        bar([250.0, 57.0, 38.0, 41.0], ACCENT_QUIET, ""),
        bar([290.0, 59.0, 38.0, 39.0], ACCENT_QUIET, ""),
        bar([330.0, 58.0, 38.0, 40.0], ACCENT_QUIET, ""),
        bar([370.0, 56.0, 38.0, 42.0], ACCENT_QUIET, ""),
        bar([0.0, 56.0, 560.0, 1.0], TEXT, ""),
        note(412.0, 36.0, "typical: 16.6 ms"),
    ],
};

pub(super) const FLAME: Picture = Picture {
    height: 74.0,
    boxes: &[
        bar([10.0, 8.0, 540.0, 19.0], PINK, "Render Frame"),
        bar(
            [10.0, 28.0, 330.0, 19.0],
            ORANGE,
            "Draw Scene: look here first",
        ),
        bar([342.0, 28.0, 130.0, 19.0], BLUE, "Shadows"),
        bar([474.0, 28.0, 60.0, 19.0], OLIVE, "Effects"),
        bar([10.0, 48.0, 250.0, 19.0], PURPLE, "Draw Mesh"),
    ],
};

pub(super) const MARKER: Picture = Picture {
    height: 94.0,
    boxes: &[
        bar([0.0, 0.0, 560.0, 20.0], RAISED, "0 ms"),
        bar([10.0, 30.0, 150.0, 19.0], PINK, "Render"),
        bar([170.0, 30.0, 330.0, 19.0], PINK, "Render"),
        bar([180.0, 50.0, 300.0, 19.0], ORANGE, "Load Texture"),
        bar([60.0, 0.0, 1.0, 94.0], YELLOW, ""),
        bar([60.0, 0.0, 80.0, 20.0], YELLOW, "Level begins"),
        bar([180.0, 0.0, 300.0, 20.0], SELECTED, ""),
        bar([180.0, 0.0, 1.0, 94.0], SKY, ""),
        bar([480.0, 0.0, 1.0, 94.0], SKY, ""),
        bar([180.0, 0.0, 110.0, 20.0], SKY, "Stutter: 25.4 ms"),
    ],
};

pub(super) const COMPARE: Picture = Picture {
    height: 96.0,
    boxes: &[
        note(6.0, 4.0, "Shadows"),
        bar([90.0, 4.0, 300.0, 16.0], SLATE, "Before: 4.2 ms"),
        bar([90.0, 21.0, 180.0, 16.0], GOOD, "After: 2.5 ms"),
        note(274.0, 21.0, "faster"),
        note(6.0, 52.0, "Physics"),
        bar([90.0, 52.0, 150.0, 16.0], SLATE, "Before: 2.1 ms"),
        bar([90.0, 69.0, 215.0, 16.0], BAD, "After: 3.0 ms"),
        note(309.0, 69.0, "slower"),
    ],
};

pub(super) const LIVE: Picture = Picture {
    height: 66.0,
    boxes: &[
        bar([0.0, 0.0, 560.0, 20.0], RAISED, "12.4 s"),
        bar([10.0, 26.0, 100.0, 19.0], PINK, "Render"),
        bar([130.0, 26.0, 100.0, 19.0], PINK, "Render"),
        bar([250.0, 26.0, 100.0, 19.0], PINK, "Render"),
        bar([370.0, 26.0, 80.0, 19.0], PINK, "Render"),
        bar([450.0, 0.0, 2.0, 66.0], BAD, ""),
        note(456.0, 28.0, "now"),
    ],
};

pub(super) const CRASH: Picture = Picture {
    height: 60.0,
    boxes: &[
        bar([10.0, 22.0, 240.0, 19.0], RAISED, "Earlier: not kept"),
        bar(
            [252.0, 22.0, 200.0, 19.0],
            BLUE,
            "The last 30 to 60 seconds",
        ),
        bar([452.0, 6.0, 2.0, 48.0], BAD, ""),
        note(458.0, 24.0, "Crash"),
    ],
};
