use std::sync::mpsc::TryRecvError;

use chrono::{DateTime, Duration, Local};
use eframe::egui::{
    self, Align2, Color32, CursorIcon, FontId, Pos2, Rect, ResizeDirection, Sense, Stroke,
    TextFormat, Vec2, ViewportCommand,
    text::{LayoutJob, TextWrapping},
};
use usage_core::format;
use usage_core::limits::{Limits, LimitsError, Window};
use usage_core::local::LocalSnapshot;

use crate::autostart;
use crate::borderless;
use crate::config::Config;
use crate::fonts;
use crate::journal;
use crate::style;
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
}

impl WidgetApp {
    pub fn new(ctx: &egui::Context, config: Config, workers: Workers) -> Self {
        let tray = match Tray::new(ctx, config.locked, autostart::is_enabled()) {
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
                ctx.send_viewport_cmd(ViewportCommand::Resizable(!self.config.locked));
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
            borderless::apply(frame);
        }
        self.remember_window(ui.ctx());

        let panel = ui.max_rect();
        // Le contenu entier tient toujours dans la fenêtre : l'échelle est limitée par la
        // largeur ou par la hauteur, et le surplus reste vide au lieu de couper des lignes.
        let scale = (panel.width() / style::BASE_WIDTH)
            .min(panel.height() / self.content_height)
            .max(0.3);
        let content_left = panel.center().x - style::BASE_WIDTH * scale / 2.0;
        let content_top =
            panel.top() + ((panel.height() - self.content_height * scale) / 2.0).max(0.0);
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
        painter.rect_filled(panel, radius, style::PANEL_FILL);

        let mut pen = Pen {
            painter: &painter,
            left: content_left + style::PADDING.x * scale,
            right: content_left + (style::BASE_WIDTH - style::PADDING.x) * scale,
            y: content_top + style::PADDING.y * scale,
            scale,
        };
        draw_limits(ui, &mut pen, &self.limits, now);
        pen.rule();
        draw_today(ui, &mut pen, self.local.as_ref());
        pen.rule();
        draw_tasks(&mut pen, self.local.as_ref());
        pen.rule();
        draw_scheduled(&mut pen, self.local.as_ref(), now);

        if let Some(problem) = problem_text(&self.limits, now) {
            let center = Pos2::new(panel.right() - 14.0 * scale, panel.top() + 12.0 * scale);
            painter.circle_filled(center, 3.0 * scale, style::CORAL);
            ui.allocate_rect(
                Rect::from_center_size(center, Vec2::splat(16.0 * scale)),
                Sense::hover(),
            )
            .on_hover_text(problem);
        }

        if !locked && panel_resp.contains_pointer() {
            resize_grip(ui, &painter, panel, radius);
        }

        let measured = (pen.y - pen.gap() - content_top) / scale + style::PADDING.y;
        if (measured - self.content_height).abs() > 0.5 {
            self.content_height = measured;
            ui.ctx().request_repaint();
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
                style::CORAL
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
            style::CORAL,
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
        pen.painter
            .rect_filled(rect, style::CELL_RADIUS * s, style::cell_color(fill, alert));
    }
    let bar = Rect::from_min_size(Pos2::new(bar_left, pen.y), Vec2::new(bar_width, cell));

    if let Some(used) = used {
        let color = if alert { style::CORAL } else { style::TEXT };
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

    match &local.active_project {
        Some(project) => {
            let dot = 3.0 * pen.scale;
            let middle = pen.y + style::SMALL_SIZE * pen.scale * 0.65;
            pen.painter
                .circle_filled(Pos2::new(pen.left + dot, middle), dot, style::CORAL);
            let y = pen.y;
            pen.text(
                Pos2::new(pen.left + dot * 2.0 + 6.0 * pen.scale, y),
                Align2::LEFT_TOP,
                &format!("session active · {project}"),
                style::SMALL_SIZE,
                style::TEXT_DIM,
                pen.width() - 14.0 * pen.scale,
            );
            pen.y += style::SMALL_SIZE * pen.scale * 1.3;
        }
        None => {
            pen.row(
                (
                    "aucune session active",
                    style::SMALL_SIZE,
                    style::TEXT_FAINT,
                ),
                None,
            );
        }
    }
    pen.end_section();
}

fn draw_tasks(pen: &mut Pen, local: Option<&LocalSnapshot>) {
    pen.label("Tâches");
    let Some(local) = local else {
        pen.row(("…", style::BODY_SIZE, style::TEXT_FAINT), None);
        return pen.end_section();
    };
    if local.tasks.is_empty() {
        pen.row(
            (
                "Aucune tâche en cours",
                style::SMALL_SIZE,
                style::TEXT_FAINT,
            ),
            None,
        );
        return pen.end_section();
    }
    for entry in local.tasks.iter().take(style::MAX_TASK_LISTS) {
        let project = entry.project.as_deref().unwrap_or("session");
        let progress = format!("{}/{}", entry.list.done, entry.list.total);
        pen.row(
            (project, style::SMALL_SIZE, style::TEXT_DIM),
            Some((&progress, style::SMALL_SIZE, style::TEXT_FAINT)),
        );
        match (&entry.list.current, &entry.list.next) {
            (Some(current), _) => {
                // Petite case pleine, comme dans les barres : « en cours ». Pas de glyphe,
                // toutes les polices n'en ont pas.
                let size = 6.0 * pen.scale;
                let middle = pen.y + style::BODY_SIZE * pen.scale * 0.65;
                let marker = Rect::from_min_size(
                    Pos2::new(pen.left, middle - size / 2.0),
                    Vec2::splat(size),
                );
                pen.painter
                    .rect_filled(marker, 1.5 * pen.scale, style::CELL_FULL);
                let indent = size + 7.0 * pen.scale;
                pen.left += indent;
                pen.row((current, style::BODY_SIZE, style::TEXT), None);
                pen.left -= indent;
            }
            (None, Some(next)) => {
                pen.row(
                    (
                        &format!("ensuite : {next}"),
                        style::BODY_SIZE,
                        style::TEXT_DIM,
                    ),
                    None,
                );
            }
            (None, None) => {}
        }
        pen.y += 4.0 * pen.scale;
    }
    let hidden = local.tasks.len().saturating_sub(style::MAX_TASK_LISTS);
    if hidden > 0 {
        let text = if hidden == 1 {
            "+1 autre liste".to_owned()
        } else {
            format!("+{hidden} autres listes")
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

fn resize_grip(ui: &mut egui::Ui, painter: &egui::Painter, panel: Rect, radius: f32) {
    let inset = radius * 0.29 + 6.0;
    let center = panel.max - Vec2::splat(inset);
    let grip = ui
        .allocate_rect(
            Rect::from_center_size(center, Vec2::splat(18.0)),
            Sense::drag(),
        )
        .on_hover_cursor(CursorIcon::ResizeNwSe);
    let color = Color32::from_white_alpha(if grip.hovered() { 200 } else { 110 });
    let stroke = Stroke::new(1.5, color);
    painter.line_segment(
        [center + Vec2::new(-5.0, 5.0), center + Vec2::new(5.0, -5.0)],
        stroke,
    );
    painter.line_segment(
        [center + Vec2::new(0.0, 5.0), center + Vec2::new(5.0, 0.0)],
        stroke,
    );
    if grip.drag_started_by(egui::PointerButton::Primary) {
        ui.ctx()
            .send_viewport_cmd(ViewportCommand::BeginResize(ResizeDirection::SouthEast));
    }
}
