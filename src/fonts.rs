//! Police Inter (SIL Open Font License, voir assets/fonts/Inter-LICENSE.txt), embarquée
//! dans l'exe : dessin proche de San Francisco (macOS), chiffres nets aux petites tailles.

use std::sync::Arc;

use eframe::egui::{self, FontData, FontDefinitions, FontFamily, FontId};

const REGULAR: &str = "Inter";
const MEDIUM: &str = "Inter Medium";

/// Famille utilisée pour les libellés et les chiffres mis en avant.
pub fn medium(size: f32) -> FontId {
    FontId::new(size, FontFamily::Name(MEDIUM.into()))
}

pub fn install(ctx: &egui::Context) {
    let mut fonts = FontDefinitions::default();
    fonts.font_data.insert(
        REGULAR.into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-Regular.ttf"
        ))),
    );
    fonts.font_data.insert(
        MEDIUM.into(),
        Arc::new(FontData::from_static(include_bytes!(
            "../assets/fonts/Inter-Medium.ttf"
        ))),
    );
    // Les polices d'egui restent derrière, pour les glyphes absents d'Inter.
    let fallbacks = fonts
        .families
        .get(&FontFamily::Proportional)
        .cloned()
        .unwrap_or_default();
    fonts
        .families
        .entry(FontFamily::Proportional)
        .or_default()
        .insert(0, REGULAR.into());
    let mut medium_family = vec![MEDIUM.to_owned()];
    medium_family.extend(fallbacks);
    fonts
        .families
        .insert(FontFamily::Name(MEDIUM.into()), medium_family);
    ctx.set_fonts(fonts);
}
