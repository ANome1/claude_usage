#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(not(windows))]
compile_error!(
    "claude-usage est un widget Windows ; `cargo test --lib` teste la logique ailleurs."
);

mod app;
mod autostart;
mod backdrop;
mod background;
mod borderless;
mod config;
mod fonts;
mod journal;
mod magnet;
mod monitors;
mod render;
mod single_instance;
mod source;
mod style;
mod tray;
mod worker;

use eframe::egui::{self, WindowLevel};
use usage_core::local::LocalReader;
use usage_core::paths::ClaudePaths;

use crate::source::{Demo, LimitsSource, LocalSource, UsageApi};

fn main() -> eframe::Result {
    if let Some(target) = backdrop::helper_target() {
        backdrop::run_helper(target);
        return Ok(());
    }
    let Some(_instance) = single_instance::acquire() else {
        return Ok(());
    };

    let config = config::Config::load();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Claude Usage")
        .with_inner_size(config.size())
        .with_min_inner_size(style::MIN_SIZE)
        .with_max_inner_size(style::MAX_SIZE)
        .with_decorations(false)
        .with_transparent(true)
        .with_resizable(false)
        .with_taskbar(false)
        .with_window_level(WindowLevel::AlwaysOnBottom);
    if let Some(position) = config
        .position()
        .filter(|position| monitors::is_visible(*position, config.size()))
    {
        viewport = viewport.with_position(position);
    }

    eframe::run_native(
        "claude-usage",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(|cc| {
            cc.egui_ctx.set_theme(egui::Theme::Dark);
            fonts::install(&cc.egui_ctx);
            let (limits, local) = sources();
            let workers = worker::Workers::spawn(limits, local, cc.egui_ctx.clone());
            Ok(Box::new(app::WidgetApp::new(&cc.egui_ctx, config, workers)))
        }),
    )
}

fn sources() -> (Box<dyn LimitsSource>, Box<dyn LocalSource>) {
    if std::env::var_os("CLAUDE_USAGE_DEMO").is_some() {
        return (Box::new(Demo), Box::new(Demo));
    }
    match ClaudePaths::from_env() {
        Some(paths) => (
            Box::new(UsageApi::new(&paths)),
            Box::new(LocalReader::new(paths)),
        ),
        None => {
            journal::error("dossier utilisateur", "USERPROFILE absent, mode démo");
            (Box::new(Demo), Box::new(Demo))
        }
    }
}
