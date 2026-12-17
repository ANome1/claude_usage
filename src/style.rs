//! Palette et mesures. Reprend la DA de contrib-widget pour que les deux widgets
//! se lisent comme une famille sur le même fond d'écran violet.

use eframe::egui::{Color32, Vec2};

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

/// Fond du panneau : indigo foncé à ~42 % d'opacité, identique à contrib-widget.
pub const PANEL_FILL: Color32 = Color32::from_rgba_premultiplied(8, 5, 29, 107);
/// Corail du reflet de l'œil : sert d'alerte (limite presque atteinte, problème)
/// et de témoin de session active. Jamais décoratif.
pub const CORAL: Color32 = Color32::from_rgb(255, 122, 122);

pub const TEXT: Color32 = Color32::from_rgba_premultiplied(230, 230, 230, 230);
pub const TEXT_DIM: Color32 = Color32::from_rgba_premultiplied(150, 150, 150, 150);
pub const TEXT_FAINT: Color32 = Color32::from_rgba_premultiplied(95, 95, 95, 95);
pub const CELL_EMPTY: Color32 = Color32::from_rgba_premultiplied(20, 20, 20, 20);
pub const CELL_FULL: Color32 = Color32::from_rgba_premultiplied(200, 200, 200, 200);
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

/// Couleur d'une case de barre selon la part de ses 10 % déjà consommée (0 à 1).
pub fn cell_color(fill: f32, alert: bool) -> Color32 {
    let full = if alert { CORAL } else { CELL_FULL };
    if fill <= 0.0 {
        return CELL_EMPTY;
    }
    lerp(CELL_EMPTY, full, fill.min(1.0))
}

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
        assert_eq!(cell_color(0.0, false), CELL_EMPTY);
        assert_eq!(cell_color(1.0, false), CELL_FULL);
        assert_eq!(cell_color(1.0, true), CORAL);
    }
}
