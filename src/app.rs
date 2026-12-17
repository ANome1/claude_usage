use std::sync::mpsc::TryRecvError;

use chrono::{DateTime, Duration, Local};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Pos2, Rect, Sense, Stroke, StrokeKind, TextFormat,
    Vec2, ViewportCommand,
    text::{LayoutJob, TextWrapping},
};
use usage_core::format;
use usage_core::limits::{Limits, LimitsError, Window};
use usage_core::local::LocalSnapshot;

use crate::autostart;
use crate::backdrop::Backdrop;
use crate::borderless;
use crate::config::{Config, Section};
use crate::fonts;
use crate::journal;
use crate::style::{self, Look, Theme};
use crate::tray::Tray;
use crate::worker::{Msg, Workers};

/// Au-delà, les limites affichées sont signalées comme périmées.
const LIMITS_STALE_AFTER: Duration = Duration::minutes(15);
/// Horloge lente : les « dans 1 h 24 » et l'âge des données avancent sans repaint continu.
const CLOCK_TICK: std::time::Duration = std::time::Duration::from_secs(30);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Refresh,
    ToggleVisible,
    ToggleLock,
    ToggleAutostart,
    ToggleSection(Section),
    SetLook(Look),
    SetTheme(Theme),
    Quit,
}

enum LimitsState {
    Loading,
    Ready {
        limits: Limits,
        fetched_at: DateTime<Local>,
        problem: Option<String>,
    },
    Failed(String),
}

pub struct WidgetApp {
    limits: LimitsState,
    local: Option<LocalSnapshot>,
    workers: Workers,
    config: Config,
    tray: Option<Tray>,
    visible: bool,
    restyle: bool,
    /// Hauteur du contenu à l'échelle 1, mesurée à l'image précédente.
    content_height: f32,
    /// Poignée de taille en cours de glissement : échelle et largeur au départ, et
    /// distance entre le pointeur et le bord droit.
    grip_drag: Option<GripDrag>,
    backdrop: Backdrop,
}

#[derive(Clone, Copy)]
struct GripDrag {
    scale: f32,
    width: f32,
    to_right_edge: f32,
}

impl WidgetApp {
    pub fn new(ctx: &egui::Context, config: Config, workers: Workers) -> Self {
        let tray = match Tray::new(
            ctx,
            config.locked,
            autostart::is_enabled(),
            config.sections,
            config.look,
            config.theme,
        ) {
            Ok(tray) => Some(tray),
            Err(error) => {
                journal::error("icône de notification indisponible", error);
                None
            }
        };
        Self {
            limits: LimitsState::Loading,
            local: None,
            workers,
            config,
            tray,
            visible: true,
            restyle: true,
            content_height: style::DEFAULT_SIZE.y,
            grip_drag: None,
            backdrop: Backdrop::new(),
        }
    }

    fn poll(&mut self) {
        loop {
            match self.workers.rx.try_recv() {
                Ok(Msg::Limits(Ok(limits))) => {
                    self.limits = LimitsState::Ready {
                        limits,
                        fetched_at: Local::now(),
                        problem: None,
                    }
                }
                Ok(Msg::Limits(Err(error))) => self.limits_problem(&error),
                Ok(Msg::Local(snapshot)) => self.local = Some(snapshot),
                Err(TryRecvError::Empty) => return,
                Err(TryRecvError::Disconnected) => {
                    self.limits = LimitsState::Failed("Le rafraîchissement s'est arrêté".into());
                    return;
                }
            }
        }
    }

    /// Garde les dernières valeurs connues et signale le problème, plutôt que de vider l'écran.
    fn limits_problem(&mut self, error: &LimitsError) {
        let text = error.to_string();
        self.limits = match std::mem::replace(&mut self.limits, LimitsState::Loading) {
            LimitsState::Ready {
                limits, fetched_at, ..
            } if !matches!(error, LimitsError::NotSignedIn | LimitsError::Expired) => {
                LimitsState::Ready {
                    limits,
                    fetched_at,
                    problem: Some(text),
                }
            }
            _ => LimitsState::Failed(text),
        };
    }

    fn apply(&mut self, action: Action, ctx: &egui::Context) {
        match action {
            Action::Refresh => self.workers.refresh(),
            Action::ToggleVisible => self.set_visible(!self.visible, ctx),
            Action::ToggleLock => {
                self.config.locked = !self.config.locked;
                self.restyle = true;
                self.save_config();
                if let Some(tray) = &self.tray {
                    tray.set_locked(self.config.locked);
                }
            }
            Action::ToggleAutostart => {
                let wanted = !autostart::is_enabled();
                if let Err(error) = autostart::set(wanted) {
                    journal::error("démarrage automatique non modifié", error);
                }
                if let Some(tray) = &self.tray {
                    tray.set_autostart(autostart::is_enabled());
                }
            }
            Action::ToggleSection(section) => {
                self.config.sections.toggle(section);
                self.save_config();
                if let Some(tray) = &self.tray {
                    tray.set_section(section, self.config.sections.shows(section));
                }
            }
            Action::SetLook(look) => {
                self.config.look = look;
                if look == Look::Classic {
                    self.backdrop.stop();
                }
                self.restyle = true;
                self.save_config();
                if let Some(tray) = &self.tray {
                    tray.set_look(look);
                }
            }
            Action::SetTheme(theme) => {
                self.config.theme = theme;
                self.save_config();
                if let Some(tray) = &self.tray {
                    tray.set_theme(theme);
                }
            }
            Action::Quit => ctx.send_viewport_cmd(ViewportCommand::Close),
        }
    }

    fn set_visible(&mut self, visible: bool, ctx: &egui::Context) {
        self.visible = visible;
        ctx.send_viewport_cmd(ViewportCommand::Visible(visible));
        if let Some(tray) = &self.tray {
            tray.set_visible(visible);
        }
    }

    fn remember_window(&mut self, ctx: &egui::Context) {
        if ctx.input(|i| i.pointer.any_down()) {
            return;
        }
        let (outer, inner) = ctx.input(|i| (i.viewport().outer_rect, i.viewport().inner_rect));
        let mut next = self.config.clone();
        if let Some(outer) = outer {
            next.x = Some(outer.min.x.round());
            next.y = Some(outer.min.y.round());
        }
        if let Some(inner) = inner {
            next.width = inner.width().round();
            next.height = inner.height().round();
        }
        if next != self.config {
            self.config = next;
            self.save_config();
        }
    }

    /// Poignée bas droite : glisser change l'échelle du contenu, la fenêtre suit.
    /// Le bord gauche ne bouge pas, donc la position du pointeur dans la fenêtre suffit.
    fn resize_grip(
        &mut self,
        ui: &mut egui::Ui,
        painter: &egui::Painter,
        panel: Rect,
        radius: f32,
    ) {
        let inset = radius * 0.29 + 6.0;
        let center = panel.max - Vec2::splat(inset);
        let grip = ui
            .allocate_rect(
                Rect::from_center_size(center, Vec2::splat(18.0)),
                Sense::drag(),
            )
            .on_hover_cursor(CursorIcon::ResizeNwSe);
        let active = grip.hovered() || self.grip_drag.is_some();
        let color = Color32::from_white_alpha(if active { 200 } else { 110 });
        let stroke = Stroke::new(1.5, color);
        painter.line_segment(
            [center + Vec2::new(-5.0, 5.0), center + Vec2::new(5.0, -5.0)],
            stroke,
        );
        painter.line_segment(
            [center + Vec2::new(0.0, 5.0), center + Vec2::new(5.0, 0.0)],
            stroke,
        );
        let pointer = ui.ctx().pointer_latest_pos();
        if grip.drag_started_by(egui::PointerButton::Primary)
            && let Some(pointer) = pointer
        {
            self.grip_drag = Some(GripDrag {
                scale: self.config.scale,
                width: panel.width(),
                to_right_edge: panel.right() - pointer.x,
            });
        }
        if let (Some(drag), Some(pointer)) = (self.grip_drag, pointer) {
            let width = (pointer.x - panel.left() + drag.to_right_edge).max(1.0);
            self.config.scale =
                (drag.scale * width / drag.width).clamp(style::MIN_SCALE, style::MAX_SCALE);
        }
        if self.grip_drag.is_some() && !ui.ctx().input(|i| i.pointer.primary_down()) {
            self.grip_drag = None;
            self.save_config();
        }
    }

    fn save_config(&self) {
        if let Err(error) = self.config.save() {
            journal::error("config non enregistrée", error);
        }
    }
}

impl eframe::App for WidgetApp {
    fn logic(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll();
        let actions = self.tray.as_ref().map(Tray::actions).unwrap_or_default();
        for action in actions {
            self.apply(action, ctx);
        }
        ctx.request_repaint_after(CLOCK_TICK);
    }

    fn ui(&mut self, ui: &mut egui::Ui, frame: &mut eframe::Frame) {
        if std::mem::take(&mut self.restyle) {
            borderless::apply(frame, self.config.look == Look::Glass);
        }
        self.remember_window(ui.ctx());

        let panel = ui.max_rect();
        // La fenêtre prend la taille du contenu : la poignée règle l'échelle, les blocs
        // affichés règlent la hauteur.
        let scale = self.config.scale;
        let content_left = panel.left();
        let content_top = panel.top();
        let painter = ui.painter().clone();
        let locked = self.config.locked;
        let now = Local::now();

        let panel_resp = ui.allocate_rect(panel, Sense::click_and_drag());
        if !locked && panel_resp.drag_started_by(egui::PointerButton::Primary) {
            ui.ctx().send_viewport_cmd(ViewportCommand::StartDrag);
        }
        if panel_resp.secondary_clicked()
            && let Some(tray) = &self.tray
        {
            tray.show_menu(frame);
        }

        let radius = (style::PANEL_RADIUS * scale).min(panel.height() / 2.0);
        let theme = self.config.theme;
        if self.config.look == Look::Glass {
            self.backdrop.update(ui.ctx(), frame);
        }
        match self.backdrop.texture() {
            Some(texture) if self.config.look == Look::Glass => {
                let uv = Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0));
                painter.add(
                    egui::epaint::RectShape::filled(panel, radius, Color32::WHITE)
                        .with_texture(texture.id(), uv),
                );
                painter.rect_filled(panel, radius, theme.glass_tint());
                painter.add(sheen(panel.shrink(1.5), radius - 1.5));
                painter.rect_stroke(
                    panel.shrink(0.5),
                    radius,
                    Stroke::new(1.0, style::RIM),
                    StrokeKind::Inside,
                );
            }
            _ => {
                painter.rect_filled(panel, radius, theme.panel());
            }
        }

        let mut pen = Pen {
            painter: &painter,
            left: content_left + style::PADDING.x * scale,
            right: content_left + (style::BASE_WIDTH - style::PADDING.x) * scale,
            y: content_top + style::PADDING.y * scale,
            scale,
            theme,
        };
        let shown: Vec<Section> = Section::ALL
            .into_iter()
            .filter(|section| self.config.sections.shows(*section))
            .collect();
        for (index, section) in shown.iter().enumerate() {
            if index > 0 {
                pen.rule();
            }
            match section {
                Section::Limits => draw_limits(ui, &mut pen, &self.limits, now),
                Section::Today => draw_today(ui, &mut pen, self.local.as_ref()),
                Section::Sessions => draw_sessions(&mut pen, self.local.as_ref(), now),
                Section::Scheduled => draw_scheduled(&mut pen, self.local.as_ref(), now),
            }
        }
        if shown.is_empty() {
            pen.row(
                (
                    "Tout est masqué : clic droit → Éléments affichés",
                    style::SMALL_SIZE,
                    style::TEXT_DIM,
                ),
                None,
            );
        }

        if let Some(problem) = problem_text(&self.limits, now) {
            let center = Pos2::new(panel.right() - 14.0 * scale, panel.top() + 12.0 * scale);
            painter.circle_filled(center, 3.0 * scale, style::ALERT);
            ui.allocate_rect(
                Rect::from_center_size(center, Vec2::splat(16.0 * scale)),
                Sense::hover(),
            )
            .on_hover_text(problem);
        }

        if !locked && (panel_resp.contains_pointer() || self.grip_drag.is_some()) {
            self.resize_grip(ui, &painter, panel, radius);
        }

        let measured = (pen.y - pen.gap() - content_top) / scale + style::PADDING.y;
        if (measured - self.content_height).abs() > 0.5 {
            self.content_height = measured;
            ui.ctx().request_repaint();
        }
        let wanted =
            (Vec2::new(style::BASE_WIDTH, self.content_height) * self.config.scale).round();
        if (wanted - panel.size()).length() > 1.0 {
            ui.ctx()
                .send_viewport_cmd(ViewportCommand::InnerSize(wanted));
        }
    }

    fn clear_color(&self, _visuals: &egui::Visuals) -> [f32; 4] {
        [0.0; 4]
    }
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

fn draw_limits(ui: &mut egui::Ui, pen: &mut Pen, state: &LimitsState, now: DateTime<Local>) {
    let (limits, message) = match state {
        LimitsState::Loading => (None, None),
        LimitsState::Ready { limits, .. } => (Some(limits), None),
        LimitsState::Failed(text) => (None, Some(text.as_str())),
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

/// Reflet en haut du verre, qui s'efface vers le milieu. Repris de contrib-widget.
fn sheen(panel: Rect, radius: f32) -> egui::Shape {
    let top = panel.top();
    let bottom = panel.center().y;
    let r = radius.min(bottom - top);
    let mut outline = vec![Pos2::new(panel.left(), bottom)];
    let steps = 8;
    for (cx, from) in [(panel.left() + r, 180.0f32), (panel.right() - r, 270.0)] {
        for i in 0..=steps {
            let angle = (from + 90.0 * i as f32 / steps as f32).to_radians();
            outline.push(Pos2::new(cx + r * angle.cos(), top + r + r * angle.sin()));
        }
    }
    outline.push(Pos2::new(panel.right(), bottom));
    let color = |y: f32| style::SHEEN.gamma_multiply(1.0 - (y - top) / (bottom - top));
    let mut mesh = egui::Mesh::default();
    let center = Pos2::new(panel.center().x, (top + bottom) / 2.0);
    mesh.colored_vertex(center, color(center.y));
    for point in &outline {
        mesh.colored_vertex(*point, color(point.y));
    }
    for i in 1..outline.len() as u32 {
        mesh.add_triangle(0, i, i + 1);
    }
    egui::Shape::mesh(mesh)
}

fn problem_text(state: &LimitsState, now: DateTime<Local>) -> Option<String> {
    let LimitsState::Ready {
        fetched_at,
        problem,
        ..
    } = state
    else {
        return None;
    };
    let age = format::age(*fetched_at, now);
    match problem {
        Some(problem) => Some(format!("{problem}\nLimites mises à jour {age}")),
        None if now - *fetched_at > LIMITS_STALE_AFTER => {
            Some(format!("Limites mises à jour {age}"))
        }
        None => None,
    }
}
