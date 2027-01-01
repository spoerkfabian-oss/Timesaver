//! The look of the window: fonts, colours, spacing. Flat and square, like the owner's other programs.
//!
//! The colours of zones are in [`crate::color`].

use std::sync::Arc;

use crate::language::number_formatter;

use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Label,
    Margin, RichText, Shadow, Stroke, Style, TextStyle, Theme, Ui, vec2,
};

/// All colours of the window. There is one set for a dark and one for a light ground.
#[derive(Debug)]
pub(super) struct Colors {
    /// Behind the areas. It shows in the thin gaps between them.
    pub(super) back: Color32,
    /// An area of the window.
    pub(super) area: Color32,
    /// A box on an area, such as the title of a thread.
    pub(super) raised: Color32,
    /// A hole in an area, such as the ground of the chart.
    pub(super) sunken: Color32,
    /// Lines between things.
    pub(super) line: Color32,
    pub(super) text: Color32,
    /// Text that is less important.
    quiet: Color32,
    /// Explanations and titles of columns.
    weak: Color32,
    /// What stands out most against the ground: white or black.
    pub(super) strong: Color32,
    /// Around the bar under the mouse.
    pub(super) outline: Color32,
    /// Many values next to each other, so that a few in other colours stand out.
    pub(super) accent_quiet: Color32,
    /// What is selected, and the text on it.
    pub(super) selected: Color32,
    on_selected: Color32,
    /// What needs attention.
    pub(super) highlight: Color32,
    pub(super) good: Color32,
    pub(super) bad: Color32,
    /// The part of the chart that the timeline shows.
    pub(super) visible: Color32,
    /// Over everything in the marked time.
    pub(super) marked: Color32,
    /// How far the lines of the markers go towards `strong`, because their colours are bright.
    pub(super) marker_shade: f32,
    /// Every other frame has the second one.
    pub(super) frames: [Color32; 2],
    /// Buttons: as they are, under the mouse, pressed, and with an open menu.
    buttons: [Color32; 4],
    /// A window over the others: its ground and its border.
    window: [Color32; 2],
    shadow: Color32,
}

pub(super) static DARK: Colors = Colors {
    back: Color32::from_gray(12),
    area: Color32::from_gray(27),
    raised: Color32::from_gray(35),
    sunken: Color32::from_gray(14),
    line: Color32::from_gray(44),
    text: Color32::from_gray(222),
    quiet: Color32::from_gray(200),
    weak: Color32::from_gray(140),
    strong: Color32::WHITE,
    outline: Color32::from_rgba_premultiplied(140, 140, 140, 140),
    accent_quiet: Color32::from_rgb(35, 108, 136),
    selected: Color32::from_rgb(0, 92, 128),
    on_selected: Color32::from_rgb(213, 241, 255),
    highlight: Color32::from_rgb(255, 210, 80),
    good: Color32::from_rgb(110, 210, 130),
    bad: Color32::from_rgb(240, 90, 80),
    visible: Color32::from_gray(48),
    marked: Color32::from_rgba_premultiplied(14, 14, 14, 14),
    marker_shade: 0.0,
    frames: [Color32::from_gray(62), Color32::from_gray(50)],
    buttons: [
        Color32::from_gray(43),
        Color32::from_gray(58),
        Color32::from_gray(70),
        Color32::from_gray(52),
    ],
    window: [Color32::from_gray(33), Color32::from_gray(62)],
    shadow: Color32::from_black_alpha(130),
};

pub(super) static LIGHT: Colors = Colors {
    back: Color32::from_gray(185),
    area: Color32::from_gray(243),
    raised: Color32::from_gray(227),
    sunken: Color32::from_gray(253),
    line: Color32::from_gray(205),
    text: Color32::from_gray(32),
    quiet: Color32::from_gray(55),
    weak: Color32::from_gray(98),
    strong: Color32::BLACK,
    outline: Color32::from_black_alpha(160),
    accent_quiet: Color32::from_rgb(120, 178, 204),
    selected: Color32::from_rgb(158, 212, 238),
    on_selected: Color32::from_rgb(0, 44, 66),
    highlight: Color32::from_rgb(134, 82, 0),
    good: Color32::from_rgb(14, 106, 40),
    bad: Color32::from_rgb(188, 32, 24),
    visible: Color32::from_gray(222),
    marked: Color32::from_black_alpha(22),
    marker_shade: 0.4,
    frames: [Color32::from_gray(203), Color32::from_gray(214)],
    buttons: [
        Color32::from_gray(219),
        Color32::from_gray(204),
        Color32::from_gray(190),
        Color32::from_gray(210),
    ],
    window: [Color32::from_gray(248), Color32::from_gray(165)],
    shadow: Color32::from_black_alpha(60),
};

/// The colours for the look that is shown now.
pub(super) fn colors(ui: &Ui) -> &'static Colors {
    if ui.visuals().dark_mode {
        &DARK
    } else {
        &LIGHT
    }
}

/// Name of the font for titles.
const SEMIBOLD: &str = "semibold";
/// Space between the areas.
const GAP: i8 = 1;

/// The font inside bars and next to lines.
pub(super) fn small_font() -> FontId {
    FontId::proportional(11.0)
}

/// The frame of an area at the top of the window, with the gap to the next one.
pub(super) fn top_area(ui: &Ui) -> Frame {
    area(ui).outer_margin(Margin {
        bottom: GAP,
        ..Margin::ZERO
    })
}

/// The frame of an area at the bottom of the window, with the gap to the one above.
pub(super) fn bottom_area(ui: &Ui) -> Frame {
    area(ui).outer_margin(Margin {
        top: GAP,
        ..Margin::ZERO
    })
}

fn area(ui: &Ui) -> Frame {
    Frame::new()
        .fill(colors(ui).area)
        .inner_margin(Margin::symmetric(8, 2))
}

/// Gives the window its fonts and styles.
pub(crate) fn apply(ctx: &Context) {
    ctx.set_theme(Theme::Dark);
    ctx.set_fonts(fonts());
    ctx.style_mut_of(Theme::Dark, |style| set_style(style, &DARK));
    ctx.style_mut_of(Theme::Light, |style| set_style(style, &LIGHT));
}

fn fonts() -> FontDefinitions {
    let mut fonts = FontDefinitions::default();
    let medium = &include_bytes!("../../assets/fonts/Inter-Medium.otf")[..];
    let semibold = &include_bytes!("../../assets/fonts/Inter-SemiBold.otf")[..];
    // The fonts of egui stay behind for signs that Inter lacks.
    let rest = fonts.families.get(&FontFamily::Proportional).cloned();
    let rest = rest.unwrap_or_default();
    for (family, name, bytes) in [
        (FontFamily::Proportional, "medium", medium),
        (FontFamily::Name(SEMIBOLD.into()), SEMIBOLD, semibold),
    ] {
        let data = Arc::new(FontData::from_static(bytes));
        fonts.font_data.insert(name.to_owned(), data);
        let mut list = vec![name.to_owned()];
        list.extend(rest.iter().cloned());
        fonts.families.insert(family, list);
    }
    fonts
}

fn set_style(style: &mut Style, colors: &Colors) {
    style.number_formatter = number_formatter();
    let visuals = &mut style.visuals;
    visuals.panel_fill = colors.area;
    visuals.window_fill = colors.window[0];
    visuals.window_stroke = Stroke::new(1.0, colors.window[1]);
    visuals.window_corner_radius = CornerRadius::ZERO;
    visuals.menu_corner_radius = CornerRadius::ZERO;
    visuals.extreme_bg_color = colors.sunken;
    visuals.error_fg_color = colors.bad;
    visuals.weak_text_color = Some(colors.weak);
    visuals.window_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: colors.shadow,
    };
    visuals.popup_shadow = visuals.window_shadow;
    visuals.selection.bg_fill = colors.selected;
    visuals.selection.stroke = Stroke::new(1.0, colors.on_selected);
    let [normal, hovered, active, open] = colors.buttons;
    let widgets = &mut visuals.widgets;
    for (state, fill, text) in [
        (&mut widgets.noninteractive, colors.area, colors.quiet),
        (&mut widgets.inactive, normal, colors.text),
        (&mut widgets.hovered, hovered, colors.strong),
        (&mut widgets.active, active, colors.strong),
        (&mut widgets.open, open, colors.strong),
    ] {
        state.bg_fill = fill.lerp_to_gamma(text, 0.12);
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::NONE;
        state.fg_stroke = Stroke::new(1.0, text);
        state.corner_radius = CornerRadius::ZERO;
        state.expansion = 0.0;
    }
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, colors.line);

    let spacing = &mut style.spacing;
    spacing.item_spacing = vec2(6.0, 5.0);
    spacing.button_padding = vec2(8.0, 3.0);
    spacing.interact_size.y = 22.0;
    spacing.menu_margin = Margin::same(5);
    let semibold = FontFamily::Name(SEMIBOLD.into());
    for (text, size, family) in [
        (TextStyle::Small, 10.5, FontFamily::Proportional),
        (TextStyle::Body, 12.5, FontFamily::Proportional),
        (TextStyle::Button, 12.5, FontFamily::Proportional),
        (TextStyle::Heading, 17.0, semibold),
    ] {
        style.text_styles.insert(text, FontId::new(size, family));
    }
}

/// The part of the width that a long name may take when something important follows.
pub(super) const NAME_SHARE: f32 = 0.35;

/// A title that is cut off instead of pushing away what follows.
pub(super) fn short_title(ui: &mut Ui, text: &str, width: f32) {
    ui.scope(|ui| {
        ui.set_max_width(width);
        ui.add(Label::new(RichText::new(text).strong()).truncate());
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::headless::Headless;

    /// The signs that the program shows and that not every font has.
    const SIGNS: &str = "…•⚠×µ−|äöüß";

    #[test]
    fn the_fonts_have_all_signs() {
        let program = Headless::new(vec2(100.0, 100.0), 1.0);
        for style in [TextStyle::Body, TextStyle::Heading] {
            let font = program.ctx.style_of(Theme::Dark).text_styles[&style].clone();
            program.ctx.fonts_mut(|fonts| {
                assert!(fonts.has_glyphs(&font, SIGNS), "{style:?}");
            });
        }
    }

    #[test]
    fn nothing_is_round() {
        let ctx = Context::default();
        apply(&ctx);
        for theme in [Theme::Dark, Theme::Light] {
            let visuals = ctx.style_of(theme).visuals.clone();
            let widgets = &visuals.widgets;
            for corners in [
                visuals.window_corner_radius,
                visuals.menu_corner_radius,
                widgets.noninteractive.corner_radius,
                widgets.inactive.corner_radius,
                widgets.hovered.corner_radius,
                widgets.active.corner_radius,
                widgets.open.corner_radius,
            ] {
                assert_eq!(corners, CornerRadius::ZERO);
            }
        }
    }

    /// How well two colours can be told apart, from 1 to 21, as the rules for web pages define it.
    fn contrast(one: Color32, other: Color32) -> f32 {
        let brightness = |color: Color32| {
            let [r, g, b, _] = egui::Rgba::from(color).to_array();
            0.2126 * r + 0.7152 * g + 0.0722 * b + 0.05
        };
        let (one, other) = (brightness(one), brightness(other));
        one.max(other) / one.min(other)
    }

    #[test]
    fn everything_can_be_read_in_both_looks() {
        for colors in [&DARK, &LIGHT] {
            for ground in [colors.area, colors.raised, colors.window[0]] {
                for text in [
                    colors.text,
                    colors.quiet,
                    colors.weak,
                    colors.strong,
                    colors.highlight,
                    colors.good,
                    colors.bad,
                ] {
                    let contrast = contrast(text, ground);
                    assert!(contrast >= 4.5, "{text:?} on {ground:?}: {contrast}");
                }
            }
            for ground in colors.buttons.into_iter().chain(colors.frames) {
                assert!(contrast(colors.text, ground) >= 4.5, "{ground:?}");
            }
            assert!(contrast(colors.on_selected, colors.selected) >= 4.5);
            assert!(contrast(colors.strong, colors.selected) >= 4.5);
            for color in crate::markers::PALETTE {
                let line = color.lerp_to_gamma(colors.strong, colors.marker_shade);
                assert!(contrast(line, colors.area) >= 3.0, "{line:?}");
            }
            // A spike is seen among the others, and all of them on their ground.
            assert!(contrast(colors.accent_quiet, colors.sunken) >= 2.0);
            assert!(contrast(colors.bad, colors.accent_quiet) >= 1.5);
        }
    }
}
