//! The look of the window: fonts, colours, spacing. Flat and square, like the owner's other programs.
//!
//! The colours of zones are in [`crate::color`].

use std::sync::Arc;

use egui::{
    Color32, Context, CornerRadius, FontData, FontDefinitions, FontFamily, FontId, Frame, Label,
    Margin, RichText, Shadow, Stroke, Style, TextStyle, Theme, Ui, vec2,
};

/// Behind the areas. It shows in the thin gaps between them.
pub(super) const BACK: Color32 = Color32::from_gray(12);
/// An area of the window.
pub(super) const AREA: Color32 = Color32::from_gray(27);
/// A box on an area, such as the title of a thread.
pub(super) const RAISED: Color32 = Color32::from_gray(35);
/// A hole in an area, such as the ground of the chart.
pub(super) const SUNKEN: Color32 = Color32::from_gray(14);
/// Lines between things.
pub(super) const LINE: Color32 = Color32::from_gray(44);
pub(super) const TEXT: Color32 = Color32::from_gray(222);
/// Text that is less important.
const QUIET: Color32 = Color32::from_gray(200);
/// Many values next to each other, so that a few in other colours stand out.
pub(super) const ACCENT_QUIET: Color32 = Color32::from_rgb(35, 108, 136);
/// What is selected, and the text on it.
pub(super) const SELECTED: Color32 = Color32::from_rgb(0, 92, 128);
const ON_SELECTED: Color32 = Color32::from_rgb(213, 241, 255);
/// What needs attention.
pub(super) const HIGHLIGHT: Color32 = Color32::from_rgb(255, 210, 80);
pub(super) const GOOD: Color32 = Color32::from_rgb(110, 210, 130);
pub(super) const BAD: Color32 = Color32::from_rgb(240, 90, 80);

/// Name of the font for titles.
const SEMIBOLD: &str = "semibold";
/// Space between the areas.
const GAP: i8 = 1;

/// The font inside bars and next to lines.
pub(super) fn small_font() -> FontId {
    FontId::proportional(11.0)
}

/// The frame of an area at the top of the window, with the gap to the next one.
pub(super) fn top_area() -> Frame {
    area().outer_margin(Margin {
        bottom: GAP,
        ..Margin::ZERO
    })
}

/// The frame of an area at the bottom of the window, with the gap to the one above.
pub(super) fn bottom_area() -> Frame {
    area().outer_margin(Margin {
        top: GAP,
        ..Margin::ZERO
    })
}

fn area() -> Frame {
    Frame::new()
        .fill(AREA)
        .inner_margin(Margin::symmetric(8, 2))
}

/// Gives the window its fonts and styles.
pub(crate) fn apply(ctx: &Context) {
    ctx.set_theme(Theme::Dark);
    ctx.set_fonts(fonts());
    ctx.style_mut_of(Theme::Dark, set_style);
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

fn set_style(style: &mut Style) {
    let visuals = &mut style.visuals;
    visuals.panel_fill = AREA;
    visuals.window_fill = Color32::from_gray(33);
    visuals.window_stroke = Stroke::new(1.0, Color32::from_gray(62));
    visuals.window_corner_radius = CornerRadius::ZERO;
    visuals.menu_corner_radius = CornerRadius::ZERO;
    visuals.extreme_bg_color = SUNKEN;
    visuals.error_fg_color = BAD;
    visuals.window_shadow = Shadow {
        offset: [0, 6],
        blur: 18,
        spread: 0,
        color: Color32::from_black_alpha(130),
    };
    visuals.popup_shadow = visuals.window_shadow;
    visuals.selection.bg_fill = SELECTED;
    visuals.selection.stroke = Stroke::new(1.0, ON_SELECTED);
    let widgets = &mut visuals.widgets;
    for (state, fill, text) in [
        (&mut widgets.noninteractive, AREA, QUIET),
        (&mut widgets.inactive, Color32::from_gray(43), TEXT),
        (&mut widgets.hovered, Color32::from_gray(58), Color32::WHITE),
        (&mut widgets.active, Color32::from_gray(70), Color32::WHITE),
        (&mut widgets.open, Color32::from_gray(52), Color32::WHITE),
    ] {
        state.bg_fill = fill.lerp_to_gamma(text, 0.12);
        state.weak_bg_fill = fill;
        state.bg_stroke = Stroke::NONE;
        state.fg_stroke = Stroke::new(1.0, text);
        state.corner_radius = CornerRadius::ZERO;
        state.expansion = 0.0;
    }
    widgets.noninteractive.bg_stroke = Stroke::new(1.0, LINE);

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
        let visuals = ctx.style_of(Theme::Dark).visuals.clone();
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
