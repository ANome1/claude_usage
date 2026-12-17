//! Palette et mesures. Reprend la DA de contrib-widget pour que les deux widgets
//! se lisent comme une famille sur le même fond d'écran violet.

use eframe::egui::{Color32, Vec2};
use serde::{Deserialize, Serialize};

/// Largeur de référence : à cette largeur, l'échelle vaut 1. La hauteur suit le contenu.
pub const BASE_WIDTH: f32 = 300.0;
pub const DEFAULT_SIZE: Vec2 = Vec2::new(BASE_WIDTH, 360.0);
pub const MIN_SIZE: Vec2 = Vec2::new(100.0, 40.0);
pub const MAX_SIZE: Vec2 = Vec2::new(900.0, 1800.0);
pub const MIN_SCALE: f32 = 0.6;
pub const MAX_SCALE: f32 = 2.5;

pub const PANEL_RADIUS: f32 = 30.0;
pub const PADDING: Vec2 = Vec2::new(22.0, 20.0);

/// Barres de limite : 10 cases de 10 %, mêmes cases que le calendrier de contributions.
pub const CELLS: usize = 10;
pub const CELL: f32 = 14.0;
pub const CELL_RADIUS: f32 = 4.0;

/// Reflet du haut et liseré du verre liquide, repris de contrib-widget.
pub const SHEEN: Color32 = Color32::from_rgba_premultiplied(22, 22, 22, 22);
pub const RIM: Color32 = Color32::from_rgba_premultiplied(40, 40, 40, 40);
/// Corail des erreurs : reste le même quel que soit le thème.
pub const ALERT: Color32 = Color32::from_rgb(255, 122, 122);

const PANEL_ALPHA: u8 = 107;
const GLASS_TINT_ALPHA: u8 = 77;
const CELL_EMPTY_ALPHA: u8 = 20;
const CELL_FULL_ALPHA: u8 = 200;

/// Rendu du panneau, comme dans contrib-widget (branche sandbox/liquid-glass).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Look {
    Classic,
    #[default]
    Glass,
}

impl Look {
    pub const ALL: [Look; 2] = [Look::Classic, Look::Glass];

    pub fn label(self) -> &'static str {
        match self {
            Look::Classic => "Classique",
            Look::Glass => "Verre liquide",
        }
    }
}

/// Mêmes six thèmes que contrib-widget, pour que les deux widgets s'accordent.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Violet,
    Blue,
    Green,
    Pink,
    Amber,
    Graphite,
}

struct Palette {
    panel: [u8; 3],
    cell: [u8; 3],
    accent: [u8; 3],
}

impl Theme {
    pub const ALL: [Theme; 6] = [
        Theme::Violet,
        Theme::Blue,
        Theme::Green,
        Theme::Pink,
        Theme::Amber,
        Theme::Graphite,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Theme::Violet => "Violet",
            Theme::Blue => "Bleu nuit",
            Theme::Green => "Vert",
            Theme::Pink => "Rose",
            Theme::Amber => "Ambre",
            Theme::Graphite => "Graphite",
        }
    }

    fn palette(self) -> Palette {
        let (panel, cell, accent) = match self {
            Theme::Violet => ([19, 12, 69], [255, 255, 255], [255, 122, 122]),
            Theme::Blue => ([8, 24, 70], [175, 212, 255], [255, 196, 102]),
            Theme::Green => ([6, 40, 24], [110, 230, 150], [255, 122, 122]),
            Theme::Pink => ([62, 12, 42], [255, 178, 214], [255, 228, 140]),
            Theme::Amber => ([56, 32, 6], [255, 204, 120], [130, 200, 255]),
            Theme::Graphite => ([22, 22, 26], [235, 235, 240], [255, 122, 122]),
        };
        Palette {
            panel,
            cell,
            accent,
        }
    }

    pub fn panel(self) -> Color32 {
        let [r, g, b] = self.palette().panel;
        Color32::from_rgba_unmultiplied(r, g, b, PANEL_ALPHA)
    }

    pub fn glass_tint(self) -> Color32 {
        let [r, g, b] = self.palette().panel;
        Color32::from_rgba_unmultiplied(r, g, b, GLASS_TINT_ALPHA)
    }

    fn cell_alpha(self, alpha: u8) -> Color32 {
        let [r, g, b] = self.palette().cell;
        Color32::from_rgba_unmultiplied(r, g, b, alpha)
    }

    pub fn cell_empty(self) -> Color32 {
        self.cell_alpha(CELL_EMPTY_ALPHA)
    }

    pub fn cell_full(self) -> Color32 {
        self.cell_alpha(CELL_FULL_ALPHA)
    }

    /// Couleur de la case « aujourd'hui » dans contrib-widget : ici limite presque
    /// atteinte et session qui travaille.
    pub fn accent(self) -> Color32 {
        let [r, g, b] = self.palette().accent;
        Color32::from_rgb(r, g, b)
    }

    /// Case de barre selon la part de ses 10 % déjà consommée (0 à 1).
    pub fn meter_cell(self, fill: f32, alert: bool) -> Color32 {
        let full = if alert {
            self.accent()
        } else {
            self.cell_full()
        };
        if fill <= 0.0 {
            return self.cell_empty();
        }
        lerp(self.cell_empty(), full, fill.min(1.0))
    }
}

pub const TEXT: Color32 = Color32::from_rgba_premultiplied(230, 230, 230, 230);
pub const TEXT_DIM: Color32 = Color32::from_rgba_premultiplied(150, 150, 150, 150);
pub const TEXT_FAINT: Color32 = Color32::from_rgba_premultiplied(95, 95, 95, 95);
pub const RULE: Color32 = Color32::from_rgba_premultiplied(22, 22, 22, 22);

/// À partir de ce taux, une barre passe en corail.
pub const ALERT_PERCENT: f32 = 80.0;

/// Tailles de police, en points à l'échelle 1.
pub const LABEL_SIZE: f32 = 10.5;
pub const LABEL_SPACING: f32 = 2.6;
pub const BODY_SIZE: f32 = 13.0;
pub const SMALL_SIZE: f32 = 11.0;
pub const PERCENT_SIZE: f32 = 13.5;
pub const FIGURE_SIZE: f32 = 17.0;

/// Combien de sessions et de planifications au plus.
pub const MAX_SESSIONS: usize = 4;
pub const MAX_SCHEDULED: usize = 3;

fn lerp(from: Color32, to: Color32, t: f32) -> Color32 {
    let [r0, g0, b0, a0] = from.to_array();
    let [r1, g1, b1, a1] = to.to_array();
    let mix = |a: u8, b: u8| (a as f32 + (b as f32 - a as f32) * t).round() as u8;
    Color32::from_rgba_premultiplied(mix(r0, r1), mix(g0, g1), mix(b0, b1), mix(a0, a1))
}

/// Part (0 à 1) de la case `index` remplie pour un taux `percent`.
pub fn cell_fill(percent: f32, index: usize) -> f32 {
    let per_cell = 100.0 / CELLS as f32;
    ((percent - index as f32 * per_cell) / per_cell).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_fill_in_tenths() {
        assert_eq!(cell_fill(42.0, 0), 1.0);
        assert_eq!(cell_fill(42.0, 3), 1.0);
        assert!((cell_fill(42.0, 4) - 0.2).abs() < 1e-5);
        assert_eq!(cell_fill(42.0, 5), 0.0);
        assert_eq!(cell_fill(140.0, 9), 1.0);
    }

    #[test]
    fn empty_and_full_cells_use_palette_ends() {
        for theme in Theme::ALL {
            assert_eq!(theme.meter_cell(0.0, false), theme.cell_empty());
            assert_eq!(theme.meter_cell(1.0, false), theme.cell_full());
            assert_eq!(theme.meter_cell(1.0, true), theme.accent());
        }
    }
}
