use std::fs;
use std::io;
use std::path::PathBuf;

use eframe::egui::{Pos2, Vec2};
use serde::{Deserialize, Serialize};

use crate::journal;
use crate::style::{self, Look, Theme};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub x: Option<f32>,
    pub y: Option<f32>,
    pub width: f32,
    pub height: f32,
    pub locked: bool,
    /// Taille du contenu : 1 = taille de référence. La fenêtre prend la taille du contenu.
    pub scale: f32,
    pub sections: Sections,
    pub look: Look,
    pub theme: Theme,
}

/// Blocs que le widget affiche, réglables depuis le menu « Éléments affichés ».
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Sections {
    pub limits: bool,
    pub today: bool,
    pub sessions: bool,
    pub scheduled: bool,
}

impl Default for Sections {
    fn default() -> Self {
        Self {
            limits: true,
            today: true,
            sessions: true,
            scheduled: true,
        }
    }
}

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

impl Sections {
    pub fn shows(&self, section: Section) -> bool {
        match section {
            Section::Limits => self.limits,
            Section::Today => self.today,
            Section::Sessions => self.sessions,
            Section::Scheduled => self.scheduled,
        }
    }

    pub fn toggle(&mut self, section: Section) {
        let flag = match section {
            Section::Limits => &mut self.limits,
            Section::Today => &mut self.today,
            Section::Sessions => &mut self.sessions,
            Section::Scheduled => &mut self.scheduled,
        };
        *flag = !*flag;
    }
}

impl Default for Config {
    fn default() -> Self {
        let size = style::DEFAULT_SIZE;
        Self {
            x: None,
            y: None,
            width: size.x,
            height: size.y,
            locked: false,
            scale: 1.0,
            sections: Sections::default(),
            look: Look::default(),
            theme: Theme::default(),
        }
    }
}

impl Config {
    pub fn load() -> Self {
        let Some(path) = path() else {
            return Self::default();
        };
        let config = match fs::read_to_string(&path) {
            Ok(text) => serde_json::from_str(&text).unwrap_or_else(|error| {
                journal::error("config illisible, valeurs par défaut", error);
                Self::default()
            }),
            Err(error) if error.kind() == io::ErrorKind::NotFound => Self::default(),
            Err(error) => {
                journal::error("config non lue, valeurs par défaut", error);
                Self::default()
            }
        };
        config.sanitized()
    }

    pub fn save(&self) -> io::Result<()> {
        let Some(path) = path() else {
            return Err(io::Error::new(io::ErrorKind::NotFound, "APPDATA absent"));
        };
        if let Some(dir) = path.parent() {
            fs::create_dir_all(dir)?;
        }
        let staging = path.with_extension("json.tmp");
        fs::write(&staging, serde_json::to_string_pretty(self)?)?;
        fs::rename(staging, path)
    }

    pub fn size(&self) -> Vec2 {
        Vec2::new(self.width, self.height)
    }

    pub fn position(&self) -> Option<Pos2> {
        Some(Pos2::new(self.x?, self.y?))
    }

    fn sanitized(mut self) -> Self {
        let defaults = Config::default();
        let valid = |v: f32, min: f32, max: f32| v.is_finite() && (min..=max).contains(&v);
        if !valid(self.width, style::MIN_SIZE.x, style::MAX_SIZE.x) {
            self.width = defaults.width;
        }
        if !valid(self.height, style::MIN_SIZE.y, style::MAX_SIZE.y) {
            self.height = defaults.height;
        }
        if !valid(self.scale, style::MIN_SCALE, style::MAX_SCALE) {
            self.scale = defaults.scale;
        }
        let on_screen = |v: Option<f32>| v.filter(|v| valid(*v, -10_000.0, 20_000.0));
        self.x = on_screen(self.x);
        self.y = on_screen(self.y);
        if self.x.is_none() || self.y.is_none() {
            self.x = None;
            self.y = None;
        }
        self
    }
}

fn path() -> Option<PathBuf> {
    let appdata = std::env::var_os("APPDATA")?;
    Some(
        PathBuf::from(appdata)
            .join("claude-usage")
            .join("config.json"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn out_of_range_size_falls_back_to_default() {
        let config = Config {
            width: 50_000.0,
            height: f32::NAN,
            ..Config::default()
        }
        .sanitized();
        assert_eq!(config.size(), Config::default().size());
    }

    #[test]
    fn half_known_position_is_dropped() {
        let config = Config {
            x: Some(120.0),
            y: None,
            ..Config::default()
        }
        .sanitized();
        assert_eq!(config.position(), None);
    }

    #[test]
    fn out_of_range_scale_falls_back_to_default() {
        let config = Config {
            scale: 40.0,
            ..Config::default()
        }
        .sanitized();
        assert_eq!(config.scale, 1.0);
    }

    #[test]
    fn hidden_sections_survive_a_round_trip() {
        let mut config = Config::default();
        config.sections.toggle(Section::Sessions);
        let text = serde_json::to_string(&config).unwrap();
        let back: Config = serde_json::from_str(&text).unwrap();
        assert!(!back.sections.shows(Section::Sessions));
        assert!(back.sections.shows(Section::Limits));
    }

    #[test]
    fn look_and_theme_are_read_by_name() {
        let config: Config =
            serde_json::from_str(r#"{ "look": "classic", "theme": "amber" }"#).unwrap();
        assert_eq!(config.look, Look::Classic);
        assert_eq!(config.theme, Theme::Amber);
    }

    #[test]
    fn valid_position_is_kept() {
        let config = Config {
            x: Some(-1200.0),
            y: Some(300.0),
            ..Config::default()
        }
        .sanitized();
        assert_eq!(config.position(), Some(Pos2::new(-1200.0, 300.0)));
    }

    #[test]
    fn missing_fields_use_defaults() {
        let config: Config = serde_json::from_str(r#"{ "locked": true }"#).unwrap();
        assert!(config.locked);
        assert_eq!(config.size(), Config::default().size());
    }
}
