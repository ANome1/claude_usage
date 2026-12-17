//! Dessin du panneau et des blocs, sans fenêtre ni système : le widget s'en sert à chaque
//! image, et `examples/screenshots.rs` pour les captures du README.

use chrono::{DateTime, Local};
use egui::{
    Align2, Color32, ColorImage, FontId, Pos2, Rect, Sense, Stroke, TextFormat, TextureId, Vec2,
    text::{LayoutJob, TextWrapping},
};
use usage_core::format;
use usage_core::limits::{Limits, Window};
use usage_core::local::LocalSnapshot;

use crate::fonts;
use crate::style::{self, Theme};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Section {
    Limits,
    Today,
    Sessions,
    Scheduled,
}

impl Section {
    pub const ALL: [Section; 4] = [
        Section::Limits,
        Section::Today,
        Section::Sessions,
        Section::Scheduled,
    ];

    pub fn menu_label(self) -> &'static str {
        match self {
            Section::Limits => "Limites 5 h et semaine",
            Section::Today => "Tokens du jour",
            Section::Sessions => "Sessions en cours",
            Section::Scheduled => "Tâches planifiées",
        }
    }
}

/// Ce que le bloc des limites a à montrer.
pub enum LimitsView<'a> {
    Loading,
    Ready(&'a Limits),
    Failed(&'a str),
}

/// Tout ce qu'il faut pour dessiner le contenu.
pub struct View<'a> {
    pub limits: LimitsView<'a>,
    pub local: Option<&'a LocalSnapshot>,
    /// Blocs à afficher, dans l'ordre.
    pub sections: &'a [Section],
    pub theme: Theme,
    pub scale: f32,
    pub now: DateTime<Local>,
}

/// Fond du panneau, peint d'un seul tenant au pixel près : coins arrondis lissés par
/// distance signée, puis, en verre, image floutée du fond, teinte, reflet et liseré.
/// Peindre chaque couche avec son propre bord adouci laissait des coins granuleux.
///
/// `size` en pixels physiques, `radius` en points.
pub fn panel_image(
    size: [usize; 2],
    pixels_per_point: f32,
    radius: f32,
    theme: Theme,
    backdrop: Option<&ColorImage>,
) -> ColorImage {
    let [width, height] = size;
    let ppp = pixels_per_point;
    let half = Vec2::new(width as f32, height as f32) / 2.0;
    let radius = (radius * ppp).min(half.x).min(half.y);
    let rim_center = 1.0 * ppp;
    let rim_half = 0.5 * ppp;
    let sheen_inset = 1.5 * ppp;
    let sheen_bottom = half.y;

    let panel = rgba(theme.panel());
    let tint = rgba(theme.glass_tint());
    let sheen = rgba(style::SHEEN);
    let rim = rgba(style::RIM);

    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        for x in 0..width {
            let p = Vec2::new(x as f32 + 0.5, y as f32 + 0.5);
            let d = rounded_rect_distance(p - half, half, radius);
            let coverage = (0.5 - d).clamp(0.0, 1.0);
            if coverage <= 0.0 {
                pixels.push(Color32::TRANSPARENT);
                continue;
            }
            let color = match backdrop {
                Some(image) => {
                    let mut c = sample(image, p.x / width as f32, p.y / height as f32);
                    c = over(tint, c);
                    let inner = (0.5 - (d + sheen_inset)).clamp(0.0, 1.0);
                    let fade = (1.0 - p.y / sheen_bottom).max(0.0);
                    c = over(scale(sheen, inner * fade), c);
                    let ring = (rim_half + 0.5 - (d + rim_center).abs()).clamp(0.0, 1.0);
                    over(scale(rim, ring), c)
                }
                None => panel,
            };
            let [r, g, b, a] = scale(color, coverage).map(|c| (c * 255.0).round() as u8);
            pixels.push(Color32::from_rgba_premultiplied(r, g, b, a));
        }
    }
    ColorImage::new(size, pixels)
}

/// Distance signée au bord d'un rectangle arrondi centré (négative à l'intérieur).
fn rounded_rect_distance(p: Vec2, half: Vec2, radius: f32) -> f32 {
    let q = p.abs() - half + Vec2::splat(radius);
    q.max(Vec2::ZERO).length() + q.x.max(q.y).min(0.0) - radius
}

fn rgba(color: Color32) -> [f32; 4] {
    color.to_array().map(|c| c as f32 / 255.0)
}

fn scale(color: [f32; 4], k: f32) -> [f32; 4] {
    color.map(|c| c * k)
}

/// `top` par-dessus `bottom`, couleurs prémultipliées.
fn over(top: [f32; 4], bottom: [f32; 4]) -> [f32; 4] {
    std::array::from_fn(|i| top[i] + bottom[i] * (1.0 - top[3]))
}

/// Échantillon bilinéaire, `u` et `v` de 0 à 1.
fn sample(image: &ColorImage, u: f32, v: f32) -> [f32; 4] {
    let [w, h] = image.resolution();
    let pixels = image.pixels();
    if w == 0 || h == 0 {
        return [0.0; 4];
    }
    let x = (u * w as f32 - 0.5).clamp(0.0, (w - 1) as f32);
    let y = (v * h as f32 - 0.5).clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x as usize, y as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let px = |x: usize, y: usize| rgba(pixels[y * w + x]);
    let (a, b, c, d) = (px(x0, y0), px(x1, y0), px(x0, y1), px(x1, y1));
    std::array::from_fn(|i| {
        let top = a[i] + (b[i] - a[i]) * fx;
        let bottom = c[i] + (d[i] - c[i]) * fx;
        top + (bottom - top) * fy
    })
}

/// Pose le fond préparé par `panel_image` sur tout le panneau.
pub fn panel(painter: &egui::Painter, panel: Rect, texture: TextureId) {
    let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
    painter.image(texture, panel, uv, Color32::WHITE);
}

/// Dessine les blocs à partir du coin `origin` du panneau. Rend la hauteur du contenu
/// à l'échelle 1, marges comprises.
pub fn content(ui: &mut egui::Ui, painter: &egui::Painter, origin: Pos2, view: &View) -> f32 {
    let scale = view.scale;
    let mut pen = Pen {
        painter,
        left: origin.x + style::PADDING.x * scale,
        right: origin.x + (style::BASE_WIDTH - style::PADDING.x) * scale,
        y: origin.y + style::PADDING.y * scale,
        scale,
        theme: view.theme,
    };
    for (index, section) in view.sections.iter().enumerate() {
        if index > 0 {
            pen.rule();
        }
        match section {
            Section::Limits => draw_limits(ui, &mut pen, &view.limits, view.now),
            Section::Today => draw_today(ui, &mut pen, view.local),
            Section::Sessions => draw_sessions(&mut pen, view.local, view.now),
            Section::Scheduled => draw_scheduled(&mut pen, view.local, view.now),
        }
    }
    if view.sections.is_empty() {
        pen.row(
            (
                "Tout est masqué : clic droit → Éléments affichés",
                style::SMALL_SIZE,
                style::TEXT_DIM,
            ),
            None,
        );
    }
    (pen.y - pen.gap() - origin.y) / scale + style::PADDING.y
}

/// Curseur d'écriture qui descend le long du panneau.
struct Pen<'a> {
    painter: &'a egui::Painter,
    left: f32,
    right: f32,
    y: f32,
    scale: f32,
    theme: Theme,
}

impl Pen<'_> {
    fn width(&self) -> f32 {
        self.right - self.left
    }

    fn gap(&self) -> f32 {
        8.0 * self.scale
    }

    /// Au-dessus de la taille du corps de texte, Inter Medium : chiffres mis en avant.
    fn font(&self, size: f32) -> FontId {
        if size > style::BODY_SIZE {
            fonts::medium(size * self.scale)
        } else {
            FontId::proportional(size * self.scale)
        }
    }

    /// Libellé de section en capitales espacées, comme l'horloge du bureau.
    fn label(&mut self, text: &str) {
        let mut job = LayoutJob::default();
        job.append(
            &text.to_uppercase(),
            0.0,
            TextFormat {
                font_id: fonts::medium(style::LABEL_SIZE * self.scale),
                color: style::TEXT_DIM,
                extra_letter_spacing: style::LABEL_SPACING * self.scale,
                ..Default::default()
            },
        );
        let galley = self.painter.layout_job(job);
        let height = galley.size().y;
        self.painter
            .galley(Pos2::new(self.left, self.y), galley, style::TEXT_DIM);
        self.y += height + self.gap();
    }

    /// Une ligne de texte coupée par « … » si elle dépasse `max_width`. Rend sa zone.
    fn text(
        &self,
        pos: Pos2,
        align: Align2,
        text: &str,
        size: f32,
        color: Color32,
        max_width: f32,
    ) -> Rect {
        self.text_rows(pos, align, text, size, color, max_width, 1)
    }

    /// Comme `text`, sur `max_rows` lignes au plus, coupées entre les mots.
    #[allow(clippy::too_many_arguments)]
    fn text_rows(
        &self,
        pos: Pos2,
        align: Align2,
        text: &str,
        size: f32,
        color: Color32,
        max_width: f32,
        max_rows: usize,
    ) -> Rect {
        let mut job = LayoutJob::single_section(
            text.to_owned(),
            TextFormat {
                font_id: self.font(size),
                color,
                ..Default::default()
            },
        );
        job.wrap = TextWrapping {
            max_width: max_width.max(1.0),
            max_rows,
            break_anywhere: max_rows == 1,
            overflow_character: Some('…'),
        };
        let galley = self.painter.layout_job(job);
        let rect = align.anchor_size(pos, galley.size());
        self.painter.galley(rect.min, galley, color);
        rect
    }

    /// Texte à gauche et à droite sur une même ligne ; la gauche cède la place à la droite.
    fn row(
        &mut self,
        left: (&str, f32, Color32),
        right: Option<(&str, f32, Color32)>,
    ) -> (Rect, Option<Rect>) {
        let height = left.1.max(right.map_or(0.0, |r| r.1)) * self.scale * 1.3;
        let middle = self.y + height / 2.0;
        let right_rect = right.map(|(text, size, color)| {
            self.text(
                Pos2::new(self.right, middle),
                Align2::RIGHT_CENTER,
                text,
                size,
                color,
                self.width() * 0.6,
            )
        });
        let room = right_rect.map_or(self.width(), |r| r.left() - self.left - 10.0 * self.scale);
        let left_rect = self.text(
            Pos2::new(self.left, middle),
            Align2::LEFT_CENTER,
            left.0,
            left.1,
            left.2,
            room,
        );
        self.y += height + 3.0 * self.scale;
        (left_rect, right_rect)
    }

    fn rule(&mut self) {
        self.y += 6.0 * self.scale;
        self.painter.hline(
            self.left..=self.right,
            self.y,
            Stroke::new(1.0, style::RULE),
        );
        self.y += 14.0 * self.scale;
    }

    fn end_section(&mut self) {
        self.y += self.gap();
    }
}

fn draw_limits(ui: &mut egui::Ui, pen: &mut Pen, state: &LimitsView, now: DateTime<Local>) {
    let (limits, message) = match *state {
        LimitsView::Loading => (None, None),
        LimitsView::Ready(limits) => (Some(limits), None),
        LimitsView::Failed(text) => (None, Some(text)),
    };
    let session = limits.and_then(|l| l.session.as_ref());
    let week = limits.and_then(|l| l.week.as_ref());
    meter(ui, pen, "5 h", "de la fenêtre de 5 h", session, now);
    meter(ui, pen, "7 j", "de la semaine (tous modèles)", week, now);
    if let Some(limits) = limits {
        for (model, window) in &limits.per_model {
            let text = format!("{model} · {} sur 7 j", format::percent(window.used_percent));
            let color = if window.used_percent >= style::ALERT_PERCENT {
                pen.theme.accent()
            } else {
                style::TEXT_FAINT
            };
            pen.row((&text, style::SMALL_SIZE, color), None);
        }
    }
    if let Some(text) = message {
        let y = pen.y;
        let rect = pen.text_rows(
            Pos2::new(pen.left, y),
            Align2::LEFT_TOP,
            text,
            style::SMALL_SIZE,
            style::ALERT,
            pen.width(),
            2,
        );
        pen.y += rect.height() + 2.0 * pen.scale;
    }
}

/// Une limite : libellé, 10 cases de 10 %, pourcentage, puis l'heure de remise à zéro.
fn meter(
    ui: &mut egui::Ui,
    pen: &mut Pen,
    name: &str,
    meaning: &str,
    window: Option<&Window>,
    now: DateTime<Local>,
) {
    let s = pen.scale;
    let cell_gap = 4.0 * s;
    let label_width = 36.0 * s;
    let percent_width = 46.0 * s;
    let bar_left = pen.left + label_width;
    let bar_width = pen.width() - label_width - percent_width;
    let step = bar_width / style::CELLS as f32;
    let cell = (step - cell_gap).min(style::CELL * s).max(2.0);
    let middle = pen.y + cell / 2.0;

    let mut job = LayoutJob::default();
    job.append(
        &name.to_uppercase(),
        0.0,
        TextFormat {
            font_id: fonts::medium(style::LABEL_SIZE * s),
            color: style::TEXT_DIM,
            extra_letter_spacing: style::LABEL_SPACING * s,
            ..Default::default()
        },
    );
    let galley = pen.painter.layout_job(job);
    let label_pos = Pos2::new(pen.left, middle - galley.size().y / 2.0);
    pen.painter.galley(label_pos, galley, style::TEXT_DIM);

    let used = window.map(|w| w.used_percent);
    let alert = used.is_some_and(|u| u >= style::ALERT_PERCENT);
    for index in 0..style::CELLS {
        let min = Pos2::new(bar_left + index as f32 * step, pen.y);
        let rect = Rect::from_min_size(min, Vec2::splat(cell));
        let fill = used.map_or(0.0, |u| style::cell_fill(u, index));
        pen.painter.rect_filled(
            rect,
            style::CELL_RADIUS * s,
            pen.theme.meter_cell(fill, alert),
        );
    }
    let bar = Rect::from_min_size(Pos2::new(bar_left, pen.y), Vec2::new(bar_width, cell));

    if let Some(used) = used {
        let color = if alert {
            pen.theme.accent()
        } else {
            style::TEXT
        };
        pen.text(
            Pos2::new(pen.right, middle),
            Align2::RIGHT_CENTER,
            &format::percent(used),
            style::PERCENT_SIZE,
            color,
            percent_width,
        );
        ui.allocate_rect(bar, Sense::hover())
            .on_hover_text(format!("{} {meaning} utilisés", format::percent(used)));
    }
    pen.y += cell + 5.0 * s;

    let reset = window
        .and_then(|w| w.resets_at)
        .map(|at| at.with_timezone(&Local))
        .map(|at| {
            format!(
                "remise à zéro {} · {}",
                format::when(at, now),
                format::remaining(at, now)
            )
        });
    if let Some(text) = reset {
        let y = pen.y;
        pen.text(
            Pos2::new(bar_left, y),
            Align2::LEFT_TOP,
            &text,
            style::SMALL_SIZE,
            style::TEXT_FAINT,
            bar_width + percent_width,
        );
    }
    pen.y += style::SMALL_SIZE * s * 1.3 + pen.gap();
}

fn draw_today(ui: &mut egui::Ui, pen: &mut Pen, local: Option<&LocalSnapshot>) {
    pen.label("Aujourd'hui");
    let Some(local) = local else {
        pen.row(("…", style::BODY_SIZE, style::TEXT_FAINT), None);
        return pen.end_section();
    };
    if !local.claude_found {
        pen.row(
            (
                "Dossier .claude introuvable",
                style::SMALL_SIZE,
                style::TEXT_FAINT,
            ),
            None,
        );
        return pen.end_section();
    }
    let usage = local.today;
    let total = format!("{} tokens", format::tokens(usage.total()));
    let replies = match usage.replies {
        0 => "aucune réponse".to_owned(),
        1 => "1 réponse".to_owned(),
        n => format!("{n} réponses"),
    };
    let (figure, _) = pen.row(
        (&total, style::FIGURE_SIZE, style::TEXT),
        Some((&replies, style::SMALL_SIZE, style::TEXT_DIM)),
    );
    ui.allocate_rect(figure, Sense::hover())
        .on_hover_text(format!(
            "Entrée {} · Sortie {} · Cache écrit {} · Cache lu {}",
            format::tokens(usage.input),
            format::tokens(usage.output),
            format::tokens(usage.cache_write),
            format::tokens(usage.cache_read),
        ));

    pen.end_section();
}

fn draw_sessions(pen: &mut Pen, local: Option<&LocalSnapshot>, now: DateTime<Local>) {
    pen.label("Sessions");
    let Some(local) = local else {
        pen.row(("…", style::BODY_SIZE, style::TEXT_FAINT), None);
        return pen.end_section();
    };
    if local.sessions.is_empty() {
        pen.row(
            (
                "Aucune session depuis 2 h",
                style::SMALL_SIZE,
                style::TEXT_FAINT,
            ),
            None,
        );
        return pen.end_section();
    }
    for session in local.sessions.iter().take(style::MAX_SESSIONS) {
        // Point couleur d'accent : la session travaille en ce moment (activité < 5 min).
        let dot = 3.0 * pen.scale;
        let middle = pen.y + style::SMALL_SIZE * pen.scale * 0.65;
        let dot_color = if session.live {
            pen.theme.accent()
        } else {
            pen.theme.cell_empty()
        };
        pen.painter
            .circle_filled(Pos2::new(pen.left + dot, middle), dot, dot_color);
        let indent = dot * 2.0 + 7.0 * pen.scale;
        let project = session.project.as_deref().unwrap_or("session");
        let activity = session.last_activity.with_timezone(&Local);
        let detail = format!(
            "{} · {}",
            format::tokens(session.today.total()),
            format::age(activity, now)
        );
        pen.left += indent;
        pen.row(
            (project, style::SMALL_SIZE, style::TEXT_DIM),
            Some((&detail, style::SMALL_SIZE, style::TEXT_FAINT)),
        );
        let headline = session.current_task.as_deref().or(session.title.as_deref());
        if let Some(headline) = headline {
            pen.row((headline, style::BODY_SIZE, style::TEXT), None);
        }
        pen.left -= indent;
        pen.y += 4.0 * pen.scale;
    }
    let hidden = local.sessions.len().saturating_sub(style::MAX_SESSIONS);
    if hidden > 0 {
        let text = if hidden == 1 {
            "+1 autre session".to_owned()
        } else {
            format!("+{hidden} autres sessions")
        };
        pen.row((&text, style::SMALL_SIZE, style::TEXT_FAINT), None);
    }
    pen.end_section();
}

fn draw_scheduled(pen: &mut Pen, local: Option<&LocalSnapshot>, now: DateTime<Local>) {
    pen.label("Planifié");
    let Some(local) = local else {
        pen.row(("…", style::BODY_SIZE, style::TEXT_FAINT), None);
        return;
    };
    if local.scheduled.is_empty() {
        pen.row(
            (
                "Rien de planifié sur ce PC",
                style::SMALL_SIZE,
                style::TEXT_FAINT,
            ),
            None,
        );
        return;
    }
    for task in local.scheduled.iter().take(style::MAX_SCHEDULED) {
        let when = format::when(task.next_run, now);
        pen.row(
            (&task.name, style::BODY_SIZE, style::TEXT),
            Some((&when, style::SMALL_SIZE, style::TEXT_DIM)),
        );
    }
    let hidden = local.scheduled.len().saturating_sub(style::MAX_SCHEDULED);
    if hidden > 0 {
        let text = if hidden == 1 {
            "+1 autre".to_owned()
        } else {
            format!("+{hidden} autres")
        };
        pen.row((&text, style::SMALL_SIZE, style::TEXT_FAINT), None);
    }
}
