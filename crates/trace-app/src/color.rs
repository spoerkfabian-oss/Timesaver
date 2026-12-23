//! Colours of zones and counters.

use egui::Color32;
use trace_core::Name;

/// Muted colours that are easy to tell apart on a dark background.
const PALETTE: [Color32; 12] = [
    Color32::from_rgb(86, 135, 196),
    Color32::from_rgb(196, 138, 74),
    Color32::from_rgb(98, 163, 105),
    Color32::from_rgb(178, 108, 160),
    Color32::from_rgb(77, 163, 168),
    Color32::from_rgb(190, 164, 80),
    Color32::from_rgb(134, 117, 190),
    Color32::from_rgb(150, 160, 84),
    Color32::from_rgb(196, 125, 116),
    Color32::from_rgb(92, 150, 142),
    Color32::from_rgb(164, 134, 112),
    Color32::from_rgb(122, 142, 178),
];

/// The colour of a name: the one chosen by the program, or else one that depends only on the
/// text, so that it is the same in every trace.
pub(crate) fn of_name(name: &Name) -> Color32 {
    if let Some(color) = name.color {
        return Color32::from_rgb(color.r, color.g, color.b);
    }
    // FNV-1a, which never changes, unlike the hash of the standard library.
    let hash = name
        .text
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325_u64, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0100_0000_01b3)
        });
    // Similar texts give similar hashes; this mixes them (the end of MurmurHash3).
    let hash = (hash ^ (hash >> 33)).wrapping_mul(0xff51_afd7_ed55_8ccd);
    let hash = (hash ^ (hash >> 33)).wrapping_mul(0xc4ce_b9fe_1a85_ec53);
    PALETTE[((hash >> 32) % PALETTE.len() as u64) as usize]
}

/// Black or white, whichever is easier to read on `background`.
pub(crate) fn text_on(background: Color32) -> Color32 {
    let [r, g, b, _] = background.to_array().map(f32::from);
    if 0.299 * r + 0.587 * g + 0.114 * b > 120.0 {
        Color32::BLACK
    } else {
        Color32::WHITE
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use trace_format::{Color, StringId};

    fn name(id: u32, text: &str, color: Option<Color>) -> Name {
        Name {
            text: text.to_owned(),
            color,
            group: StringId(id),
        }
    }

    #[test]
    fn colors_depend_on_the_text_only() {
        let physics = of_name(&name(1, "Physics", None));
        assert_eq!(physics, of_name(&name(99, "Physics", None)));
        let texts = "Render Frame,Culling,Shadows,Draw Scene,Draw Mesh,Solver,Synth,Reverb,Mixer";
        let different: std::collections::HashSet<_> = texts
            .split(',')
            .map(|text| of_name(&name(1, text, None)))
            .collect();
        assert!(different.len() >= 6);
    }

    #[test]
    fn a_chosen_color_wins() {
        let chosen = Color { r: 1, g: 2, b: 3 };
        let color = of_name(&name(1, "Physics", Some(chosen)));
        assert_eq!(color, Color32::from_rgb(1, 2, 3));
        assert_eq!(text_on(color), Color32::WHITE);
        assert_eq!(text_on(Color32::YELLOW), Color32::BLACK);
    }
}
