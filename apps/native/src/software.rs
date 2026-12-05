use std::collections::HashMap;

use egui::{
    epaint::{ImageDelta, Primitive, Vertex, WHITE_UV},
    pos2, ClippedPrimitive, Color32, ImageData, Mesh, Pos2, Rect, TextureFilter, TextureId,
    TextureOptions, TextureWrapMode, TexturesDelta, Vec2,
};

type Rgba = [u8; 4];

#[derive(Default)]
pub struct SoftwarePainter {
    pixels: Vec<u32>,
    textures: HashMap<TextureId, Texture>,
}

impl SoftwarePainter {
    pub fn pixels(&self) -> &[u32] {
        &self.pixels
    }

    pub fn pixels_mut(&mut self) -> &mut [u32] {
        &mut self.pixels
    }

    pub fn paint(
        &mut self,
        [width, height]: [u32; 2],
        ppp: f32,
        background: Color32,
        primitives: &[ClippedPrimitive],
        textures: &TexturesDelta,
    ) -> Result<(), String> {
        for (id, delta) in &textures.set {
            self.set_texture(*id, delta);
        }
        paint_surface(
            &mut self.pixels,
            [width, height],
            ppp,
            opaque(background.to_array()),
            primitives,
            &self.textures,
        )?;
        for id in &textures.free {
            self.textures.remove(id);
        }
        Ok(())
    }

    pub fn paint_transparent(
        &self,
        pixels: &mut Vec<u32>,
        size: [u32; 2],
        ppp: f32,
        primitives: &[ClippedPrimitive],
    ) -> Result<(), String> {
        paint_surface(pixels, size, ppp, 0, primitives, &self.textures)
    }

    fn set_texture(&mut self, id: TextureId, delta: &ImageDelta) {
        let size @ [width, height] = delta.image.size();
        if width == 0 || height == 0 {
            return;
        }
        let pixels: Vec<Rgba> = match &delta.image {
            ImageData::Color(image) => image.pixels.iter().map(Color32::to_array).collect(),
            ImageData::Font(image) => image
                .srgba_pixels(None)
                .map(|color| color.to_array())
                .collect(),
        };
        if width.checked_mul(height) != Some(pixels.len()) {
            return;
        }
        let Some([x, y]) = delta.pos else {
            let solid = solid_opaque(&pixels);
            self.textures.insert(
                id,
                Texture {
                    size,
                    pixels,
                    options: delta.options,
                    solid,
                },
            );
            return;
        };
        let Some(texture) = self.textures.get_mut(&id) else {
            return;
        };
        let [stride, rows] = texture.size;
        if x > stride || width > stride - x || y > rows || height > rows - y {
            return;
        }
        for (row, patch) in pixels.chunks_exact(width).enumerate() {
            let start = (y + row) * stride + x;
            texture.pixels[start..start + width].copy_from_slice(patch);
        }
        texture.options = delta.options;
        if size == texture.size {
            texture.solid = solid_opaque(&pixels);
        } else if texture.solid.is_some() && solid_opaque(&pixels) != texture.solid {
            texture.solid = None;
        }
    }
}

fn paint_surface(
    pixels: &mut Vec<u32>,
    [width, height]: [u32; 2],
    ppp: f32,
    clear: u32,
    primitives: &[ClippedPrimitive],
    textures: &HashMap<TextureId, Texture>,
) -> Result<(), String> {
    let len = (width as usize)
        .checked_mul(height as usize)
        .ok_or("Framebuffer size overflow")?;
    if len > pixels.len() {
        pixels
            .try_reserve_exact(len - pixels.len())
            .map_err(|error| format!("Framebuffer allocation: {error}"))?;
    }
    pixels.resize(len, clear);
    pixels.fill(clear);
    let screen = Bounds {
        min: [0, 0],
        max: [width as i32, height as i32],
    };
    for primitive in primitives {
        let Primitive::Mesh(mesh) = &primitive.primitive else {
            continue;
        };
        let Some(texture) = textures.get(&mesh.texture_id) else {
            continue;
        };
        let clip = physical_rect(primitive.clip_rect, ppp);
        let bounds = screen.intersect(Bounds::around(clip));
        if !bounds.empty() && mesh.is_valid() {
            Raster {
                pixels,
                stride: width as usize,
                clip: bounds,
            }
            .draw_mesh(mesh, texture, ppp);
        }
    }
    Ok(())
}

fn solid_opaque(pixels: &[Rgba]) -> Option<Rgba> {
    let &first = pixels.first()?;
    (first[3] == 255 && pixels.iter().all(|&pixel| pixel == first)).then_some(first)
}

struct Texture {
    size: [usize; 2],
    pixels: Vec<Rgba>,
    options: TextureOptions,
    solid: Option<Rgba>,
}

impl Texture {
    fn white_texel(&self, id: TextureId) -> bool {
        id == TextureId::Managed(0)
            && self.options.wrap_mode == TextureWrapMode::ClampToEdge
            && self.pixels[0] == [255; 4]
    }

    fn filter(&self, duv_dx: Vec2, duv_dy: Vec2) -> TextureFilter {
        let [w, h] = self.size;
        let texel_scale = |d: Vec2| egui::vec2(d.x * w as f32, d.y * h as f32).length_sq();
        if texel_scale(duv_dx).max(texel_scale(duv_dy)) > 1.0 {
            self.options.minification
        } else {
            self.options.magnification
        }
    }

    fn sample(&self, uv: Pos2, filter: TextureFilter) -> Rgba {
        let [w, h] = self.size;
        let wrap = self.options.wrap_mode;
        let x = uv.x * w as f32;
        let y = uv.y * h as f32;
        match filter {
            TextureFilter::Nearest => {
                self.pixels[texel_index(y.floor() as i64, h, wrap) * w
                    + texel_index(x.floor() as i64, w, wrap)]
            }
            TextureFilter::Linear => {
                let x = x - 0.5;
                let y = y - 0.5;
                let x0 = x.floor();
                let y0 = y.floor();
                let lx = x - x0;
                let ly = y - y0;
                let xa = texel_index(x0 as i64, w, wrap);
                let xb = texel_index((x0 as i64).saturating_add(1), w, wrap);
                let ya = texel_index(y0 as i64, h, wrap) * w;
                let yb = texel_index((y0 as i64).saturating_add(1), h, wrap) * w;
                let [tl, tr, bl, br] = [xa + ya, xb + ya, xa + yb, xb + yb].map(|i| self.pixels[i]);
                std::array::from_fn(|c| {
                    let top = lerp_u8(tl[c], tr[c], lx);
                    let bottom = lerp_u8(bl[c], br[c], lx);
                    (top + (bottom - top) * ly).round() as u8
                })
            }
        }
    }
}

fn texel_index(index: i64, size: usize, wrap: TextureWrapMode) -> usize {
    let size = size as i64;
    match wrap {
        TextureWrapMode::ClampToEdge => index.clamp(0, size - 1) as usize,
        TextureWrapMode::Repeat => index.rem_euclid(size) as usize,
        TextureWrapMode::MirroredRepeat => {
            let index = index.rem_euclid(2 * size);
            index.min(2 * size - 1 - index) as usize
        }
    }
}

fn lerp_u8(a: u8, b: u8, t: f32) -> f32 {
    f32::from(a) + (f32::from(b) - f32::from(a)) * t
}

fn opaque([r, g, b, _]: Rgba) -> u32 {
    u32::from_le_bytes([b, g, r, 255])
}

fn tint(color: Rgba, texel: Rgba) -> Rgba {
    std::array::from_fn(|c| ((u16::from(color[c]) * u16::from(texel[c]) + 127) / 255) as u8)
}

fn blend(dst: &mut u32, src: Rgba) {
    if src[3] == 255 {
        *dst = opaque(src);
    } else if src != [0; 4] {
        let [b, g, r, a] = dst.to_le_bytes();
        let inverse_alpha = 255 - u16::from(src[3]);
        let over = |src: u8, dst: u8| {
            (u16::from(src) + (u16::from(dst) * inverse_alpha + 127) / 255).min(255) as u8
        };
        *dst = u32::from_le_bytes([over(src[2], b), over(src[1], g), over(src[0], r), over(src[3], a)]);
    }
}

fn physical_rect(rect: Rect, ppp: f32) -> Rect {
    Rect::from_min_max(rect.min * ppp, rect.max * ppp)
}

#[derive(Clone, Copy)]
struct Bounds {
    min: [i32; 2],
    max: [i32; 2],
}

impl Bounds {
    fn around(rect: Rect) -> Self {
        Self {
            min: [rect.min.x.floor() as i32, rect.min.y.floor() as i32],
            max: [rect.max.x.ceil() as i32, rect.max.y.ceil() as i32],
        }
    }

    fn intersect(self, other: Self) -> Self {
        Self {
            min: std::array::from_fn(|i| self.min[i].max(other.min[i])),
            max: std::array::from_fn(|i| self.max[i].min(other.max[i])),
        }
    }

    fn empty(self) -> bool {
        self.min[0] >= self.max[0] || self.min[1] >= self.max[1]
    }
}

struct Raster<'a> {
    pixels: &'a mut [u32],
    stride: usize,
    clip: Bounds,
}

impl Raster<'_> {
    fn draw_mesh(&mut self, mesh: &Mesh, texture: &Texture, ppp: f32) {
        let white = texture.white_texel(mesh.texture_id);
        let mut triangles = mesh.indices.chunks_exact(3).peekable();
        while let Some(first) = triangles.next() {
            if let Some(second) = triangles.peek() {
                if let Some(quad) = Quad::from_triangles(&mesh.vertices, first, second) {
                    if self.draw_quad(&quad, texture, white, ppp) {
                        triangles.next();
                        continue;
                    }
                }
            }
            let vertices = [first[0], first[1], first[2]].map(|i| mesh.vertices[i as usize]);
            self.draw_triangle(vertices, texture, white, ppp);
        }
    }

    fn draw_quad(&mut self, quad: &Quad, texture: &Texture, white: bool, ppp: f32) -> bool {
        let rect = physical_rect(quad.rect, ppp);
        let pixel_edge = |v: f32| (v - 0.5).ceil() as i32;
        let bounds = self.clip.intersect(Bounds {
            min: [pixel_edge(rect.min.x), pixel_edge(rect.min.y)],
            max: [pixel_edge(rect.max.x), pixel_edge(rect.max.y)],
        });
        if bounds.empty() {
            return true;
        }
        let [x0, y0] = bounds.min;
        let [x1, y1] = bounds.max;
        let solid = flat_texel(texture, white, &quad.uv);
        if let Some(texel) = solid {
            let src = tint(quad.color, texel);
            for y in y0..y1 {
                let row = self.row(y, x0, x1);
                if src[3] == 255 {
                    row.fill(opaque(src));
                } else {
                    for pixel in row {
                        blend(pixel, src);
                    }
                }
            }
            return true;
        }

        let [tl, tr, bl, br] = quad.uv;
        let affine = |a: f32, b: f32, c: f32, d: f32| {
            f64::from(a) + f64::from(d) == f64::from(b) + f64::from(c)
        };
        if !affine(tl.x, tr.x, bl.x, br.x) || !affine(tl.y, tr.y, bl.y, br.y) {
            return false;
        }
        let duv_dx = (tr - tl) / rect.width();
        let duv_dy = (bl - tl) / rect.height();
        let filter = texture.filter(duv_dx, duv_dy);
        let first = tl + duv_dx * (x0 as f32 + 0.5 - rect.min.x);
        for y in y0..y1 {
            let start = first + duv_dy * (y as f32 + 0.5 - rect.min.y);
            for (x, pixel) in self.row(y, x0, x1).iter_mut().enumerate() {
                let texel = texture.sample(start + duv_dx * x as f32, filter);
                blend(pixel, tint(quad.color, texel));
            }
        }
        true
    }

    fn draw_triangle(&mut self, mut v: [Vertex; 3], texture: &Texture, white: bool, ppp: f32) {
        let mut p = v.map(|vertex| vertex.pos * ppp);
        let mut area = Edge::new(p[0], p[1]).at(f64::from(p[2].x), f64::from(p[2].y));
        if area == 0.0 || !area.is_finite() {
            return;
        }
        if area < 0.0 {
            p.swap(1, 2);
            v.swap(1, 2);
            area = -area;
        }
        let bounds = self.clip.intersect(Bounds::around(Rect::from_points(&p)));
        if bounds.empty() {
            return;
        }
        let edges = [
            Edge::new(p[1], p[2]),
            Edge::new(p[2], p[0]),
            Edge::new(p[0], p[1]),
        ];
        let uv = v.map(|vertex| vertex.uv);
        let solid = flat_texel(texture, white, &uv);
        let colors = v.map(|vertex| vertex.color.to_array());
        let uniform = (colors[0] == colors[1] && colors[0] == colors[2]).then_some(colors[0]);
        let inv_area = 1.0 / area;
        let duv1 = uv[1] - uv[0];
        let duv2 = uv[2] - uv[0];
        let filter = texture.filter(
            duv1 * (edges[1].dx * inv_area) as f32 + duv2 * (edges[2].dx * inv_area) as f32,
            duv1 * (edges[1].dy * inv_area) as f32 + duv2 * (edges[2].dy * inv_area) as f32,
        );
        let [x0, y0] = bounds.min;
        let [x1, y1] = bounds.max;
        for y in y0..y1 {
            let cy = f64::from(y) + 0.5;
            for (i, pixel) in self.row(y, x0, x1).iter_mut().enumerate() {
                let cx = f64::from(x0) + i as f64 + 0.5;
                let values = edges.map(|edge| edge.at(cx, cy));
                if !edges
                    .iter()
                    .zip(values)
                    .all(|(edge, value)| edge.contains(value))
                {
                    continue;
                }
                let w1 = (values[1] * inv_area) as f32;
                let w2 = (values[2] * inv_area) as f32;
                let color = uniform.unwrap_or_else(|| {
                    std::array::from_fn(|c| {
                        let a = f32::from(colors[0][c]);
                        (a + (f32::from(colors[1][c]) - a) * w1
                            + (f32::from(colors[2][c]) - a) * w2)
                            .round() as u8
                    })
                });
                let texel =
                    solid.unwrap_or_else(|| texture.sample(uv[0] + duv1 * w1 + duv2 * w2, filter));
                blend(pixel, tint(color, texel));
            }
        }
    }

    fn row(&mut self, y: i32, x0: i32, x1: i32) -> &mut [u32] {
        let start = y as usize * self.stride;
        &mut self.pixels[start + x0 as usize..start + x1 as usize]
    }
}

fn flat_texel(texture: &Texture, white: bool, uv: &[Pos2]) -> Option<Rgba> {
    if white && uv.iter().all(|&uv| uv == WHITE_UV) {
        Some([255; 4])
    } else {
        texture.solid
    }
}

struct Quad {
    rect: Rect,
    uv: [Pos2; 4],
    color: Rgba,
}

impl Quad {
    fn from_triangles(vertices: &[Vertex], first: &[u32], second: &[u32]) -> Option<Self> {
        let indices = [
            first[0], first[1], first[2], second[0], second[1], second[2],
        ];
        let v = indices.map(|i| vertices[i as usize]);
        let color = v[0].color;
        if v.iter().any(|vertex| vertex.color != color) {
            return None;
        }
        let rect = Rect::from_points(&v.map(|vertex| vertex.pos));
        if !rect.is_positive() || !rect.is_finite() {
            return None;
        }
        let (lo, hi) = (rect.min, rect.max);
        let mut corners = [None; 4];
        let mut masks = [0u8; 2];
        for (i, vertex) in v.into_iter().enumerate() {
            let corner = match vertex.pos {
                p if p == lo => 0,
                p if p == pos2(hi.x, lo.y) => 1,
                p if p == pos2(lo.x, hi.y) => 2,
                p if p == hi => 3,
                _ => return None,
            };
            let index = indices[i];
            if corners[corner].is_some_and(|existing| existing != index) {
                return None;
            }
            corners[corner] = Some(index);
            masks[i / 3] |= 1 << corner;
        }
        // Each triangle must cover one half of the rectangle, sharing its diagonal.
        if masks[0] | masks[1] != 0b1111 || !matches!(masks[0] & masks[1], 0b1001 | 0b0110) {
            return None;
        }
        Some(Self {
            rect,
            uv: corners.map(|index| vertices[index.unwrap() as usize].uv),
            color: color.to_array(),
        })
    }
}

#[derive(Clone, Copy)]
struct Edge {
    dx: f64,
    dy: f64,
    offset: f64,
    top_left: bool,
}

impl Edge {
    fn new(a: Pos2, b: Pos2) -> Self {
        let [ax, ay, bx, by] = [a.x, a.y, b.x, b.y].map(f64::from);
        Self {
            dx: ay - by,
            dy: bx - ax,
            offset: ax * by - ay * bx,
            top_left: by < ay || (by == ay && bx > ax),
        }
    }

    fn at(self, x: f64, y: f64) -> f64 {
        // Reversing endpoints negates the same terms, including on shared edges.
        self.dx * x + self.dy * y + self.offset
    }

    fn contains(self, value: f64) -> bool {
        value > 0.0 || (value == 0.0 && self.top_left)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::epaint::{ColorImage, FontImage};

    fn clipped(mesh: Mesh, clip_rect: Rect) -> ClippedPrimitive {
        ClippedPrimitive {
            clip_rect,
            primitive: Primitive::Mesh(mesh),
        }
    }

    fn quad(id: TextureId, rect: Rect, uv: Rect, color: Color32) -> Mesh {
        let mut mesh = Mesh::with_texture(id);
        mesh.add_rect_with_uv(rect, uv, color);
        mesh
    }

    fn color_texture(id: TextureId, image: ColorImage) -> TexturesDelta {
        TexturesDelta {
            set: vec![(id, ImageDelta::full(image, TextureOptions::LINEAR))],
            free: vec![],
        }
    }

    #[test]
    fn transparent_surface_keeps_premultiplied_bgra_and_clear_pixels() {
        let id = TextureId::Managed(0);
        let area = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        let atlas = ColorImage::new([1, 1], Color32::WHITE);
        let textures = color_texture(id, atlas);
        let primitive = clipped(
            quad(
                id,
                area,
                Rect::from_min_max(WHITE_UV, WHITE_UV),
                Color32::from_rgba_premultiplied(96, 48, 16, 128),
            ),
            area,
        );
        let mut painter = SoftwarePainter::default();
        painter.paint([2, 1], 1.0, Color32::BLACK, &[], &textures).unwrap();
        let mut pixels = vec![u32::MAX; 2];
        painter.paint_transparent(&mut pixels, [2, 1], 1.0, &[primitive]).unwrap();
        assert_eq!(pixels, [0x8060_3010, 0]);
    }

    #[test]
    fn solid_quads_blend_and_clamp_scaled_clip_bounds() {
        let id = TextureId::Managed(0);
        let mut atlas = ColorImage::new([2, 2], Color32::BLACK);
        atlas.pixels[0] = Color32::WHITE;
        let uv = Rect::from_min_max(WHITE_UV, WHITE_UV);
        let area = Rect::from_min_max(pos2(-2.0, -2.0), pos2(3.0, 3.0));
        let solid = quad(id, area, uv, Color32::from_rgb(16, 32, 48));
        let overlay = quad(
            id,
            area,
            uv,
            Color32::from_rgba_premultiplied(64, 0, 0, 128),
        );
        assert!(
            Quad::from_triangles(&solid.vertices, &solid.indices[..3], &solid.indices[3..])
                .is_some()
        );

        let mut painter = SoftwarePainter::default();
        painter
            .paint(
                [4, 3],
                2.0,
                Color32::from_rgb(2, 4, 6),
                &[
                    clipped(solid, Rect::from_min_max(pos2(-1.0, -1.0), pos2(1.1, 1.1))),
                    clipped(overlay, Rect::from_min_max(pos2(0.6, 0.6), pos2(5.0, 5.0))),
                ],
                &color_texture(id, atlas),
            )
            .unwrap();
        assert_eq!(
            painter.pixels(),
            &[
                0xff102030, 0xff102030, 0xff102030, 0xff020406, 0xff102030, 0xff481018, 0xff481018,
                0xff410203, 0xff102030, 0xff481018, 0xff481018, 0xff410203,
            ]
        );
    }

    #[test]
    fn separate_triangles_share_a_diagonal_without_a_gap_or_double_blend() {
        let id = TextureId::Managed(0);
        let points = [
            pos2(0.5, 0.5),
            pos2(4.5, 0.5),
            pos2(0.5, 4.5),
            pos2(4.5, 4.5),
        ];
        let color = Color32::from_rgba_premultiplied(80, 0, 0, 128);
        let triangle = |indices: [usize; 3]| {
            let mut mesh = Mesh::with_texture(id);
            mesh.vertices.extend(indices.map(|i| Vertex {
                pos: points[i],
                uv: WHITE_UV,
                color,
            }));
            mesh.indices.extend([0, 1, 2]);
            clipped(mesh, Rect::EVERYTHING)
        };
        let mut painter = SoftwarePainter::default();
        painter
            .paint(
                [5, 5],
                1.0,
                Color32::BLACK,
                &[triangle([0, 2, 1]), triangle([3, 2, 1])],
                &color_texture(id, ColorImage::new([1, 1], Color32::WHITE)),
            )
            .unwrap();
        for y in 0..5 {
            for x in 0..5 {
                let expected = if x < 4 && y < 4 {
                    0xff500000
                } else {
                    0xff000000
                };
                assert_eq!(painter.pixels()[y * 5 + x], expected, "pixel ({x}, {y})");
            }
        }
    }

    #[test]
    fn partial_font_update_tints_glyph_and_frees_texture_after_drawing() {
        let id = TextureId::Managed(1);
        let mut glyph = FontImage::new([1, 1]);
        glyph.pixels[0] = 0.25;
        let coverage = u32::from(glyph.srgba_pixels(None).next().unwrap().a());
        let premultiplied = Color32::from_rgba_premultiplied(90, 30, 10, 128);
        let scale = |channel: u32| (channel * coverage + 127) / 255;
        let expected = 0xff000000 | scale(90) << 16 | scale(30) << 8 | scale(10);
        let primitives = [clipped(
            quad(
                id,
                Rect::from_min_max(pos2(0.0, 0.0), pos2(2.0, 2.0)),
                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                premultiplied,
            ),
            Rect::EVERYTHING,
        )];
        let mut painter = SoftwarePainter::default();
        painter
            .paint(
                [2, 2],
                1.0,
                Color32::BLACK,
                &primitives,
                &TexturesDelta {
                    set: vec![
                        (
                            id,
                            ImageDelta::full(FontImage::new([2, 2]), TextureOptions::LINEAR),
                        ),
                        (
                            id,
                            ImageDelta::partial([1, 1], glyph, TextureOptions::NEAREST),
                        ),
                    ],
                    free: vec![id],
                },
            )
            .unwrap();
        assert_eq!(
            painter.pixels(),
            &[0xff000000, 0xff000000, 0xff000000, expected]
        );
        assert!(!painter.textures.contains_key(&id));
        painter
            .paint(
                [2, 2],
                1.0,
                Color32::BLACK,
                &primitives,
                &TexturesDelta::default(),
            )
            .unwrap();
        assert_eq!(painter.pixels(), &[0xff000000; 4]);
    }

    #[test]
    fn textured_quad_uses_filter_for_scale_and_wraps_bilinear_taps() {
        let id = TextureId::Managed(1);
        let primitive = |width, uv| {
            clipped(
                quad(
                    id,
                    Rect::from_min_max(pos2(0.0, 0.0), pos2(width, 1.0)),
                    uv,
                    Color32::WHITE,
                ),
                Rect::EVERYTHING,
            )
        };
        let rgba = ColorImage {
            size: [2, 1],
            pixels: vec![Color32::RED, Color32::BLUE],
        };
        let options = TextureOptions {
            magnification: TextureFilter::Linear,
            minification: TextureFilter::Nearest,
            wrap_mode: TextureWrapMode::Repeat,
            ..TextureOptions::LINEAR
        };
        let mut painter = SoftwarePainter::default();
        let normal_uv = Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0));
        painter
            .paint(
                [4, 1],
                1.0,
                Color32::BLACK,
                &[primitive(4.0, normal_uv)],
                &TexturesDelta {
                    set: vec![(id, ImageDelta::full(rgba, options))],
                    free: vec![],
                },
            )
            .unwrap();
        assert_eq!(
            painter.pixels(),
            &[0xffbf0040, 0xffbf0040, 0xff4000bf, 0xff4000bf]
        );

        painter
            .paint(
                [1, 1],
                1.0,
                Color32::BLACK,
                &[primitive(1.0, normal_uv)],
                &TexturesDelta::default(),
            )
            .unwrap();
        assert_eq!(painter.pixels(), &[0xff0000ff]);
    }
}
