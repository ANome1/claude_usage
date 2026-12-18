use std::sync::mpsc::TryRecvError;

use chrono::{DateTime, Duration, Local};
use eframe::egui::{self, Color32, CursorIcon, Pos2, Rect, Sense, Stroke, Vec2, ViewportCommand};
use usage_core::format;
use usage_core::limits::{Limits, LimitsError};
use usage_core::local::LocalSnapshot;

use crate::autostart;
use crate::backdrop::Backdrop;
use crate::borderless;
use crate::config::{Config, Section};
use crate::journal;
use crate::render::{self, LimitsView, View};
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
    skin: Skin,
}

/// Fond du panneau déjà peint, refait quand la taille, le thème ou le fond capturé
/// changent.
#[derive(Default)]
struct Skin {
    texture: Option<egui::TextureHandle>,
    backdrop: Option<egui::ColorImage>,
    painted: Option<(Vec2, f32, f32, Theme)>,
}

impl Skin {
    fn set_backdrop(&mut self, image: Option<egui::ColorImage>) {
        self.backdrop = image;
        self.painted = None;
    }

    fn texture(
        &mut self,
        ctx: &egui::Context,
        panel: Rect,
        radius: f32,
        theme: Theme,
    ) -> egui::TextureId {
        let ppp = ctx.pixels_per_point();
        let key = (panel.size(), radius, ppp, theme);
        if self.painted != Some(key) || self.texture.is_none() {
            let size = (panel.size() * ppp).round();
            let image = render::panel_image(
                [size.x.max(1.0) as usize, size.y.max(1.0) as usize],
                ppp,
                radius,
                theme,
                self.backdrop.as_ref(),
            );
            match &mut self.texture {
                Some(texture) => texture.set(image, egui::TextureOptions::NEAREST),
                None => {
                    self.texture =
                        Some(ctx.load_texture("panneau", image, egui::TextureOptions::NEAREST))
                }
            }
            self.painted = Some(key);
        }
        self.texture
            .as_ref()
            .map_or(egui::TextureId::default(), |t| t.id())
    }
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
            skin: Skin::default(),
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
                    self.skin.set_backdrop(None);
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
            borderless::apply(frame, self.config.look == Look::Glass, self.config.magnet);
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
        let glass = self.config.look == Look::Glass;
        if glass && let Some(image) = self.backdrop.update(ui.ctx(), frame) {
            self.skin.set_backdrop(Some(image));
        }
        let texture = self
            .skin
            .texture(ui.ctx(), panel, radius, self.config.theme);
        render::panel(&painter, panel, texture);

        let shown: Vec<Section> = Section::ALL
            .into_iter()
            .filter(|section| self.config.sections.shows(*section))
            .collect();
        let limits = match &self.limits {
            LimitsState::Loading => LimitsView::Loading,
            LimitsState::Ready { limits, .. } => LimitsView::Ready(limits),
            LimitsState::Failed(text) => LimitsView::Failed(text),
        };
        let view = View {
            limits,
            local: self.local.as_ref(),
            sections: &shown,
            theme: self.config.theme,
            scale,
            now,
        };
        let measured = render::content(ui, &painter, Pos2::new(content_left, content_top), &view);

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
