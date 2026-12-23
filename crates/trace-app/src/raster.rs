//! Draws the user interface into an image without a graphics card or a screen.
//!
//! Does the same as the shader of the real window: textured triangles, blended in the order they
//! come. It is slow, but gives the same picture on every computer.

use std::collections::HashMap;

use egui::epaint::{ImageData, ImageDelta, Mesh, Primitive, Vertex};
use egui::{
    ClippedPrimitive, Color32, ColorImage, Pos2, Rect, TextureId, TexturesDelta, pos2, vec2,
};

/// The textures that the user interface has created.
#[derive(Default)]
pub(crate) struct Textures(HashMap<TextureId, ColorImage>);

impl Textures {
    /// Applies the changes of one frame.
    pub(crate) fn update(&mut self, mut changes: TexturesDelta) {
        for (id, deltas) in std::mem::take(&mut changes.set) {
            for delta in deltas {
                self.set(id, delta);
            }
        }
        for id in std::mem::take(&mut changes.free) {
            self.0.remove(&id);
        }
    }

    fn set(&mut self, id: TextureId, delta: ImageDelta) {
        let ImageData::Color(image) = delta.image;
        let Some([left, top]) = delta.pos else {
            self.0.insert(id, (*image).clone());
            return;
        };
        let Some(texture) = self.0.get_mut(&id) else {
            return;
        };
        let width = texture.width();
        let rows = image.pixels().chunks(image.width().max(1));
        for (row, y) in rows.zip(top..) {
            let start = y * width + left;
            if let Some(target) = texture.pixels_mut().get_mut(start..start + row.len()) {
                target.copy_from_slice(row);
            }
        }
    }
}

/// Draws everything into an image of `size` pixels with `scale` pixels per point.
pub(crate) fn paint(
    primitives: &[ClippedPrimitive],
    textures: &Textures,
    size: [usize; 2],
    scale: f32,
) -> ColorImage {
    let mut image = ColorImage::filled(size, Color32::BLACK);
    for ClippedPrimitive {
        clip_rect,
        primitive,
    } in primitives
    {
        // The program uses neither of the other kinds.
        let Primitive::Mesh(mesh) = primitive else {
            continue;
        };
        let Some(texture) = textures.0.get(&mesh.texture_id) else {
            continue;
        };
        let whole = Rect::from_min_size(pos2(0.0, 0.0), vec2(size[0] as f32, size[1] as f32));
        let clip = Rect::from_min_max(
            (clip_rect.min * scale).round(),
            (clip_rect.max * scale).round(),
        );
        paint_mesh(&mut image, mesh, texture, clip.intersect(whole), scale);
    }
    image
}

fn paint_mesh(image: &mut ColorImage, mesh: &Mesh, texture: &ColorImage, clip: Rect, scale: f32) {
    for corners in mesh.indices.chunks_exact(3) {
        let corner = |i: usize| mesh.vertices.get(corners[i] as usize).copied();
        if let (Some(a), Some(b), Some(c)) = (corner(0), corner(1), corner(2)) {
            let scaled = [a, b, c].map(|vertex| Vertex {
                pos: vertex.pos * scale,
                ..vertex
            });
            paint_triangle(image, scaled, texture, clip);
        }
    }
}

/// Twice the area of the triangle; positive if it turns clockwise on the screen.
///
/// Swapping `a` and `b` gives exactly the negative number, in spite of rounding. Otherwise pixels
/// on the edge between two triangles could belong to neither.
fn area(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    if (a.x, a.y) > (b.x, b.y) {
        return -area(b, a, c);
    }
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn paint_triangle(
    image: &mut ColorImage,
    [a, mut b, mut c]: [Vertex; 3],
    texture: &ColorImage,
    clip: Rect,
) {
    let mut whole = area(a.pos, b.pos, c.pos);
    if whole < 0.0 {
        std::mem::swap(&mut b, &mut c);
        whole = -whole;
    }
    let bounds = Rect::from_points(&[a.pos, b.pos, c.pos]).intersect(clip);
    if whole == 0.0 || !whole.is_finite() || bounds.is_negative() {
        return;
    }
    // A pixel exactly on the edge between two triangles must belong to only one of them, or
    // transparent colours would be painted twice.
    let owns_edge = |from: Vertex, to: Vertex| {
        let direction = to.pos - from.pos;
        direction.y < 0.0 || (direction.y == 0.0 && direction.x > 0.0)
    };
    let edges = [(b, c), (c, a), (a, b)].map(|(from, to)| (from, to, owns_edge(from, to)));
    let width = image.width();
    for y in bounds.top().floor() as usize..bounds.bottom().ceil() as usize {
        for x in bounds.left().floor() as usize..bounds.right().ceil() as usize {
            let center = pos2(x as f32 + 0.5, y as f32 + 0.5);
            if !clip.contains(center) {
                continue;
            }
            let weights = edges.map(|(from, to, owned)| {
                let weight = area(from.pos, to.pos, center);
                (weight > 0.0 || (weight == 0.0 && owned)).then_some(weight / whole)
            });
            let [Some(wa), Some(wb), Some(wc)] = weights else {
                continue;
            };
            let mix = |value: fn(Vertex) -> f32| value(a) * wa + value(b) * wb + value(c) * wc;
            let texel = sample(texture, mix(|v| v.uv.x), mix(|v| v.uv.y));
            let color = [
                mix(|v| v.color.r().into()),
                mix(|v| v.color.g().into()),
                mix(|v| v.color.b().into()),
                mix(|v| v.color.a().into()),
            ];
            if let Some(pixel) = image.pixels_mut().get_mut(y * width + x) {
                *pixel = blend(*pixel, color, texel);
            }
        }
    }
}

/// The colour of a texture between its four nearest pixels, each channel from 0 to 1.
fn sample(texture: &ColorImage, u: f32, v: f32) -> [f32; 4] {
    let [width, height] = texture.resolution();
    let x = (u * width as f32 - 0.5).clamp(0.0, width.saturating_sub(1) as f32);
    let y = (v * height as f32 - 0.5).clamp(0.0, height.saturating_sub(1) as f32);
    let (left, top) = (x as usize, y as usize);
    let (part_x, part_y) = (x.fract(), y.fract());
    let mut sum = [0.0; 4];
    for (dx, dy, weight) in [
        (0, 0, (1.0 - part_x) * (1.0 - part_y)),
        (1, 0, part_x * (1.0 - part_y)),
        (0, 1, (1.0 - part_x) * part_y),
        (1, 1, part_x * part_y),
    ] {
        if weight > 0.0
            && let Some(texel) = texture.pixels().get((top + dy) * width + left + dx)
        {
            for (sum, channel) in sum.iter_mut().zip(texel.to_array()) {
                *sum += weight * f32::from(channel) / 255.0;
            }
        }
    }
    sum
}

/// Puts a colour over another one. Colours are already multiplied with their opacity.
fn blend(below: Color32, color: [f32; 4], texel: [f32; 4]) -> Color32 {
    let transparency = 1.0 - color[3] * texel[3] / 255.0;
    let mut result = below.to_array();
    for ((below, color), texel) in result.iter_mut().zip(color).zip(texel) {
        // Casting limits the result to 0..=255.
        *below = (color * texel + f32::from(*below) * transparency).round() as u8;
    }
    let [r, g, b, a] = result;
    Color32::from_rgba_premultiplied(r, g, b, a)
}

#[cfg(test)]
mod tests {
    use super::*;

    const TEXTURE: TextureId = TextureId::Managed(0);

    fn textures() -> Textures {
        let mut textures = Textures::default();
        // White on the left, half transparent on the right.
        let pixels = vec![Color32::WHITE, Color32::from_white_alpha(128)];
        let image = ColorImage::new([2, 1], pixels);
        textures.set(TEXTURE, ImageDelta::full(image, Default::default()));
        textures
    }

    fn paint_rect(
        rect: Rect,
        uv: egui::Pos2,
        color: Color32,
        clip: Rect,
        scale: f32,
    ) -> ColorImage {
        let mut mesh = Mesh::with_texture(TEXTURE);
        mesh.add_rect_with_uv(rect, Rect::from_min_max(uv, uv), color);
        let primitive = ClippedPrimitive {
            clip_rect: clip,
            primitive: Primitive::Mesh(mesh),
        };
        paint(&[primitive], &textures(), [10, 10], scale)
    }

    fn rect(left: f32, top: f32, right: f32, bottom: f32) -> Rect {
        Rect::from_min_max(pos2(left, top), pos2(right, bottom))
    }

    fn painted(image: &ColorImage) -> Vec<(usize, usize)> {
        let pixels = image.pixels().iter().enumerate();
        pixels
            .filter(|(_, color)| **color != Color32::BLACK)
            .map(|(i, _)| (i % 10, i / 10))
            .collect()
    }

    const EVERYTHING: Rect = Rect::EVERYTHING;

    #[test]
    fn fills_exactly_the_pixels_of_a_rectangle() {
        let left = pos2(0.0, 0.0);
        let image = paint_rect(
            rect(2.0, 3.0, 4.0, 5.0),
            left,
            Color32::RED,
            EVERYTHING,
            1.0,
        );
        assert_eq!(painted(&image), [(2, 3), (3, 3), (2, 4), (3, 4)]);
        assert_eq!(image.pixels()[32], Color32::RED);
        let image = paint_rect(
            rect(1.0, 1.0, 2.0, 2.0),
            left,
            Color32::RED,
            EVERYTHING,
            2.0,
        );
        assert_eq!(painted(&image), [(2, 2), (3, 2), (2, 3), (3, 3)]);
    }

    #[test]
    fn respects_the_clip_rectangle_and_the_image_border() {
        let clip = rect(0.0, 0.0, 3.0, 4.0);
        let big = rect(-50.0, 3.0, 50.0, 90.0);
        let image = paint_rect(big, pos2(0.0, 0.0), Color32::RED, clip, 1.0);
        assert_eq!(painted(&image), [(0, 3), (1, 3), (2, 3)]);
    }

    #[test]
    fn transparent_colors_are_blended_once() {
        // Square, so the diagonal between both triangles goes through pixel centres.
        let square = rect(0.0, 0.0, 6.0, 6.0);
        let half = Color32::from_white_alpha(128);
        let image = paint_rect(square, pos2(0.0, 0.0), half, EVERYTHING, 1.0);
        assert_eq!(painted(&image).len(), 36);
        assert!(
            painted(&image)
                .iter()
                .all(|(x, y)| image.pixels()[y * 10 + x].r() == 128)
        );
        // The texture is transparent instead of the colour.
        let image = paint_rect(square, pos2(1.0, 0.0), Color32::WHITE, EVERYTHING, 1.0);
        assert_eq!(image.pixels()[0].r(), 128);
    }

    #[test]
    fn there_is_no_gap_between_two_triangles() {
        let mut mesh = Mesh::with_texture(TEXTURE);
        let long = rect(0.3, 0.1, 1279.7, 19.3);
        mesh.add_rect_with_uv(
            long,
            Rect::from_min_max(Pos2::ZERO, Pos2::ZERO),
            Color32::RED,
        );
        let primitive = ClippedPrimitive {
            clip_rect: EVERYTHING,
            primitive: Primitive::Mesh(mesh),
        };
        let image = paint(&[primitive], &textures(), [1280, 19], 1.0);
        assert!(image.pixels().iter().all(|pixel| *pixel == Color32::RED));
    }

    #[test]
    fn parts_of_a_texture_can_be_changed() {
        let mut textures = textures();
        let part = ColorImage::filled([1, 1], Color32::BLUE);
        textures.set(
            TEXTURE,
            ImageDelta::partial([1, 0], part, Default::default()),
        );
        assert_eq!(
            textures.0[&TEXTURE].pixels(),
            [Color32::WHITE, Color32::BLUE]
        );
    }
}
