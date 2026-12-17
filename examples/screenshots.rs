//! Captures du README, faites sans Windows ni fenêtre : le vrai code de dessin
//! (`src/render.rs`) tourne dans un contexte egui hors écran, sur les données de démo,
//! puis un petit rastériseur logiciel pose les triangles sur un fond dégradé.
//!
//! `cargo run --example screenshots` écrit les PNG dans docs/.

#![allow(dead_code)]

#[path = "../src/fonts.rs"]
mod fonts;
#[path = "../src/render.rs"]
mod render;
#[path = "../src/style.rs"]
mod style;

use std::collections::HashMap;
use std::path::Path;

use chrono::{Local, TimeZone, Utc};
use egui::epaint::{ClippedPrimitive, Primitive};
use egui::{ColorImage, ImageData, Pos2, Rect, TextureId, TextureOptions, Vec2};
use usage_core::demo;

use render::{LimitsView, Section, View};
use style::{Look, Theme};

/// Pixels par point : captures nettes sur un écran à 200 %.
const PPP: f32 = 2.0;
/// Fond visible autour du panneau, en points.
const MARGIN: f32 = 28.0;

fn main() {
    let out = Path::new(env!("CARGO_MANIFEST_DIR")).join("docs");
    std::fs::create_dir_all(&out).expect("dossier docs");

    // Une heure fixe : les captures ne changent pas d'une génération à l'autre.
    let now = Local
        .with_ymd_and_hms(2026, 12, 17, 15, 42, 0)
        .single()
        .expect("heure de démo");

    let sections = Section::ALL;
    let classic = Shot {
        look: Look::Classic,
        theme: Theme::Violet,
        sections: &sections,
    };
    let glass = Shot {
        look: Look::Glass,
        ..classic
    };
    save(
        &render_grid(&[classic, glass], 2, now),
        &out.join("styles.png"),
    );

    let compact = [Section::Limits, Section::Today];
    let themes: Vec<Shot> = Theme::ALL
        .into_iter()
        .map(|theme| Shot {
            look: Look::Glass,
            theme,
            sections: &compact,
        })
        .collect();
    save(&render_grid(&themes, 3, now), &out.join("themes.png"));
}

#[derive(Clone, Copy)]
struct Shot<'a> {
    look: Look,
    theme: Theme,
    sections: &'a [Section],
}

/// Panneaux en grille de `columns` colonnes, sur un même fond.
fn render_grid(shots: &[Shot], columns: usize, now: chrono::DateTime<Local>) -> Canvas {
    let limits = demo::limits(now.with_timezone(&Utc));
    let local = demo::local(now);

    let ctx = egui::Context::default();
    fonts::install(&ctx);
    let mut textures = Textures::default();
    let mut frame = |size: Vec2, paint: &mut dyn FnMut(&mut egui::Ui)| {
        let output = ctx.run_ui(input(size), |ui| paint(ui));
        for (id, deltas) in &output.textures_delta.set {
            for delta in deltas {
                textures.apply(*id, delta);
            }
        }
        output
    };

    // Premier passage : les polices sont prises, et chaque panneau mesuré.
    let mut heights = vec![0.0; shots.len()];
    for _ in 0..2 {
        frame(Vec2::splat(2000.0), &mut |ui| {
            let painter = ui.painter().clone();
            for (shot, height) in shots.iter().zip(&mut heights) {
                *height = render::content(
                    ui,
                    &painter,
                    Pos2::ZERO,
                    &make_view(shot, &limits, &local, now),
                );
            }
        });
    }

    let tallest = heights.iter().copied().fold(0.0, f32::max);
    let rows = shots.len().div_ceil(columns);
    let size = Vec2::new(
        MARGIN + columns as f32 * (style::BASE_WIDTH + MARGIN),
        MARGIN + rows as f32 * (tallest + MARGIN),
    );
    let mut canvas = Canvas::background(size);
    // Le verre floute ce qu'il y a derrière : ici, le fond lui-même.
    let blurred = canvas.blurred(18);

    let panels: Vec<(Rect, egui::TextureHandle)> = shots
        .iter()
        .zip(&heights)
        .enumerate()
        .map(|(index, (shot, height))| {
            let left = MARGIN + (index % columns) as f32 * (style::BASE_WIDTH + MARGIN);
            let top = MARGIN + (index / columns) as f32 * (tallest + MARGIN);
            let rect =
                Rect::from_min_size(Pos2::new(left, top), Vec2::new(style::BASE_WIDTH, *height));
            let backdrop = (shot.look == Look::Glass).then(|| blurred.crop(rect));
            let pixels = (rect.size() * PPP).round();
            let image = render::panel_image(
                [pixels.x as usize, pixels.y as usize],
                PPP,
                style::PANEL_RADIUS.min(rect.height() / 2.0),
                shot.theme,
                backdrop.as_ref(),
            );
            let texture = ctx.load_texture("panneau", image, TextureOptions::NEAREST);
            (rect, texture)
        })
        .collect();

    let output = frame(size, &mut |ui| {
        let painter = ui.painter().clone();
        for (shot, (rect, texture)) in shots.iter().zip(&panels) {
            render::panel(&painter, *rect, texture.id());
            render::content(
                ui,
                &painter,
                rect.min,
                &make_view(shot, &limits, &local, now),
            );
        }
    });
    for primitive in &ctx.tessellate(output.shapes, PPP) {
        canvas.draw(primitive, &textures);
    }
    canvas
}

fn make_view<'a>(
    shot: &Shot<'a>,
    limits: &'a usage_core::limits::Limits,
    local: &'a usage_core::local::LocalSnapshot,
    now: chrono::DateTime<Local>,
) -> View<'a> {
    View {
        limits: LimitsView::Ready(limits),
        local: Some(local),
        sections: shot.sections,
        theme: shot.theme,
        scale: 1.0,
        now,
    }
}

fn input(size: Vec2) -> egui::RawInput {
    let mut raw = egui::RawInput {
        screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
        ..Default::default()
    };
    if let Some(viewport) = raw.viewports.get_mut(&egui::ViewportId::ROOT) {
        viewport.native_pixels_per_point = Some(PPP);
    }
    raw
}

#[derive(Default)]
struct Textures(HashMap<TextureId, ColorImage>);

impl Textures {
    fn apply(&mut self, id: TextureId, delta: &egui::epaint::ImageDelta) {
        let ImageData::Color(image) = &delta.image;
        match delta.pos {
            None => {
                self.0.insert(id, (**image).clone());
            }
            Some([x, y]) => {
                let Some(target) = self.0.get_mut(&id) else {
                    return;
                };
                let width = target.width();
                let [w, h] = image.resolution();
                let source = image.pixels();
                let pixels = target.pixels_mut();
                for row in 0..h {
                    for col in 0..w {
                        pixels[(y + row) * width + x + col] = source[row * w + col];
                    }
                }
            }
        }
    }

    /// Échantillon bilinéaire, couleurs prémultipliées.
    fn sample(&self, id: TextureId, uv: Pos2) -> [f32; 4] {
        let Some(image) = self.0.get(&id) else {
            return [1.0; 4];
        };
        let [w, h] = image.resolution();
        let pixels = image.pixels();
        let x = (uv.x * w as f32 - 0.5).clamp(0.0, (w - 1) as f32);
        let y = (uv.y * h as f32 - 0.5).clamp(0.0, (h - 1) as f32);
        let (x0, y0) = (x.floor() as usize, y.floor() as usize);
        let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
        let (fx, fy) = (x - x0 as f32, y - y0 as f32);
        let px = |x: usize, y: usize| pixels[y * w + x].to_array().map(|c| c as f32 / 255.0);
        let (a, b, c, d) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
        std::array::from_fn(|i| {
            let top = a[i] + (b[i] - a[i]) * fx;
            let bottom = c[i] + (d[i] - c[i]) * fx;
            top + (bottom - top) * fy
        })
    }
}

/// Image RGBA prémultipliée, en pixels.
struct Canvas {
    width: usize,
    height: usize,
    pixels: Vec<[f32; 4]>,
}

impl Canvas {
    /// Fond indigo et violet, avec des reflets corail, dans l'esprit du bureau de Nome.
    fn background(size: Vec2) -> Self {
        let width = (size.x * PPP) as usize;
        let height = (size.y * PPP) as usize;
        let glows: [(f32, f32, f32, [f32; 3], f32); 4] = [
            (0.15, 0.10, 0.55, [0.55, 0.25, 0.85], 0.9),
            (0.85, 0.30, 0.45, [1.00, 0.45, 0.40], 0.75),
            (0.45, 0.95, 0.50, [0.95, 0.30, 0.45], 0.6),
            (0.70, 0.80, 0.30, [0.35, 0.40, 1.00], 0.6),
        ];
        let mut pixels = Vec::with_capacity(width * height);
        let aspect = width as f32 / height as f32;
        for y in 0..height {
            for x in 0..width {
                let u = x as f32 / width as f32;
                let v = y as f32 / height as f32;
                let mut rgb = [0.07 + 0.06 * v, 0.05 + 0.03 * v, 0.17 + 0.10 * (1.0 - v)];
                for (cx, cy, radius, color, strength) in glows {
                    let dx = (u - cx) * aspect.min(3.0);
                    let dy = v - cy;
                    let d = (dx * dx + dy * dy).sqrt() / radius;
                    let k = strength * (-d * d * 2.5).exp();
                    for i in 0..3 {
                        rgb[i] += color[i] * k * 0.55;
                    }
                }
                // Fines stries diagonales : le verre a quelque chose à flouter.
                let stripe = ((u * aspect * 9.0 + v * 6.0) * std::f32::consts::TAU).sin();
                let stripe = stripe.max(0.0).powi(12) * 0.07;
                pixels.push([
                    (rgb[0] + stripe).min(1.0),
                    (rgb[1] + stripe * 0.8).min(1.0),
                    (rgb[2] + stripe).min(1.0),
                    1.0,
                ]);
            }
        }
        Self {
            width,
            height,
            pixels,
        }
    }

    /// Flou en boîte, trois passes, de rayon `radius` pixels.
    fn blurred(&self, radius: usize) -> Self {
        let mut pixels = self.pixels.clone();
        for _ in 0..3 {
            pixels = box_blur(&pixels, self.width, self.height, radius, true);
            pixels = box_blur(&pixels, self.width, self.height, radius, false);
        }
        Self {
            width: self.width,
            height: self.height,
            pixels,
        }
    }

    /// Morceau de l'image sous `rect` (en points), en texture egui.
    fn crop(&self, rect: Rect) -> ColorImage {
        let x0 = (rect.left() * PPP) as usize;
        let y0 = (rect.top() * PPP) as usize;
        let w = (rect.width() * PPP) as usize;
        let h = (rect.height() * PPP) as usize;
        let mut rgba = Vec::with_capacity(w * h * 4);
        for y in y0..y0 + h {
            for x in x0..x0 + w {
                let p = self.pixels[y.min(self.height - 1) * self.width + x.min(self.width - 1)];
                rgba.extend(p.map(|c| (c * 255.0).round() as u8));
            }
        }
        ColorImage::from_rgba_premultiplied([w, h], &rgba)
    }

    fn draw(&mut self, primitive: &ClippedPrimitive, textures: &Textures) {
        let Primitive::Mesh(mesh) = &primitive.primitive else {
            return;
        };
        let clip = primitive.clip_rect;
        let clip = [
            (clip.left() * PPP).max(0.0),
            (clip.top() * PPP).max(0.0),
            (clip.right() * PPP).min(self.width as f32),
            (clip.bottom() * PPP).min(self.height as f32),
        ];
        for tri in mesh.indices.chunks_exact(3) {
            let v = [
                &mesh.vertices[tri[0] as usize],
                &mesh.vertices[tri[1] as usize],
                &mesh.vertices[tri[2] as usize],
            ];
            let p: [Pos2; 3] = v.map(|v| Pos2::new(v.pos.x * PPP, v.pos.y * PPP));
            let area = edge(p[0], p[1], p[2]);
            if area.abs() < 1e-6 {
                continue;
            }
            let min_x = p.iter().map(|p| p.x).fold(f32::MAX, f32::min).max(clip[0]);
            let max_x = p.iter().map(|p| p.x).fold(f32::MIN, f32::max).min(clip[2]);
            let min_y = p.iter().map(|p| p.y).fold(f32::MAX, f32::min).max(clip[1]);
            let max_y = p.iter().map(|p| p.y).fold(f32::MIN, f32::max).min(clip[3]);
            if min_x >= max_x || min_y >= max_y {
                continue;
            }
            let colors = v.map(|v| v.color.to_array().map(|c| c as f32 / 255.0));
            for y in min_y.floor() as usize..max_y.ceil() as usize {
                for x in min_x.floor() as usize..max_x.ceil() as usize {
                    let q = Pos2::new(x as f32 + 0.5, y as f32 + 0.5);
                    // Règle haut-gauche : un pixel sur l'arête commune de deux
                    // triangles n'est peint qu'une fois.
                    let sign = area.signum();
                    let e = [
                        edge(p[1], p[2], q) * sign,
                        edge(p[2], p[0], q) * sign,
                        edge(p[0], p[1], q) * sign,
                    ];
                    let owned = |e: f32, a: Pos2, b: Pos2| {
                        let (dx, dy) = ((b.x - a.x) * sign, (b.y - a.y) * sign);
                        e > 0.0 || (e == 0.0 && (dy < 0.0 || (dy == 0.0 && dx > 0.0)))
                    };
                    if !(owned(e[0], p[1], p[2])
                        && owned(e[1], p[2], p[0])
                        && owned(e[2], p[0], p[1]))
                    {
                        continue;
                    }
                    let w0 = e[0] / area.abs();
                    let w1 = e[1] / area.abs();
                    let w2 = 1.0 - w0 - w1;
                    let uv = Pos2::new(
                        v[0].uv.x * w0 + v[1].uv.x * w1 + v[2].uv.x * w2,
                        v[0].uv.y * w0 + v[1].uv.y * w1 + v[2].uv.y * w2,
                    );
                    let texel = textures.sample(mesh.texture_id, uv);
                    let src: [f32; 4] = std::array::from_fn(|i| {
                        (colors[0][i] * w0 + colors[1][i] * w1 + colors[2][i] * w2) * texel[i]
                    });
                    let dst = &mut self.pixels[y * self.width + x];
                    for i in 0..4 {
                        dst[i] = src[i] + dst[i] * (1.0 - src[3]);
                    }
                }
            }
        }
    }
}

fn edge(a: Pos2, b: Pos2, c: Pos2) -> f32 {
    (b.x - a.x) * (c.y - a.y) - (b.y - a.y) * (c.x - a.x)
}

fn box_blur(
    pixels: &[[f32; 4]],
    width: usize,
    height: usize,
    radius: usize,
    horizontal: bool,
) -> Vec<[f32; 4]> {
    let (outer, inner) = if horizontal {
        (height, width)
    } else {
        (width, height)
    };
    let index = |o: usize, i: usize| {
        if horizontal {
            o * width + i
        } else {
            i * width + o
        }
    };
    let mut out = vec![[0.0; 4]; pixels.len()];
    let span = (2 * radius + 1) as f32;
    for o in 0..outer {
        let at = |i: isize| pixels[index(o, i.clamp(0, inner as isize - 1) as usize)];
        let mut sum = [0.0f32; 4];
        for i in -(radius as isize)..=radius as isize {
            let p = at(i);
            for c in 0..4 {
                sum[c] += p[c];
            }
        }
        for i in 0..inner {
            out[index(o, i)] = sum.map(|s| s / span);
            let add = at(i as isize + radius as isize + 1);
            let sub = at(i as isize - radius as isize);
            for c in 0..4 {
                sum[c] += add[c] - sub[c];
            }
        }
    }
    out
}

fn save(canvas: &Canvas, path: &Path) {
    let mut rgba = Vec::with_capacity(canvas.pixels.len() * 4);
    for p in &canvas.pixels {
        let a = p[3].max(1e-6);
        rgba.extend(
            [p[0] / a, p[1] / a, p[2] / a, p[3]].map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8),
        );
    }
    image::save_buffer(
        path,
        &rgba,
        canvas.width as u32,
        canvas.height as u32,
        image::ColorType::Rgba8,
    )
    .expect("écriture du PNG");
    println!("{}", path.display());
}
