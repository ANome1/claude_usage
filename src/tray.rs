use std::sync::Arc;
use std::sync::mpsc::{self, Receiver};

use eframe::egui;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use tray_icon::menu::{
    CheckMenuItem, ContextMenu, IsMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem,
    Submenu,
};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIcon, TrayIconBuilder, TrayIconEvent};

use crate::app::Action;
use crate::config::{Section, Sections};

pub struct Tray {
    _icon: TrayIcon,
    menu: Menu,
    rx: Receiver<Action>,
    visible: CheckMenuItem,
    locked: CheckMenuItem,
    autostart: CheckMenuItem,
    sections: Vec<(Section, CheckMenuItem)>,
}

impl Tray {
    pub fn new(
        ctx: &egui::Context,
        locked: bool,
        autostart: bool,
        shown: Sections,
    ) -> Result<Self, String> {
        let sections: Vec<(Section, CheckMenuItem)> = Section::ALL
            .iter()
            .map(|section| {
                let item =
                    CheckMenuItem::new(section.menu_label(), true, shown.shows(*section), None);
                (*section, item)
            })
            .collect();
        let section_items: Vec<&dyn IsMenuItem> = sections
            .iter()
            .map(|(_, item)| item as &dyn IsMenuItem)
            .collect();
        let sections_menu = Submenu::with_items("Éléments affichés", true, &section_items)
            .map_err(|e| e.to_string())?;
        let visible_item = CheckMenuItem::new("Afficher le widget", true, true, None);
        let refresh = MenuItem::new("Rafraîchir maintenant", true, None);
        let locked_item = CheckMenuItem::new("Verrouiller la position", true, locked, None);
        let autostart_item = CheckMenuItem::new("Démarrer avec Windows", true, autostart, None);
        let quit = MenuItem::new("Quitter", true, None);

        let menu = Menu::new();
        menu.append_items(&[
            &visible_item,
            &refresh,
            &PredefinedMenuItem::separator(),
            &sections_menu,
            &locked_item,
            &autostart_item,
            &PredefinedMenuItem::separator(),
            &quit,
        ])
        .map_err(|e| e.to_string())?;

        let mut ids: Vec<(MenuId, Action)> = vec![
            (visible_item.id().clone(), Action::ToggleVisible),
            (refresh.id().clone(), Action::Refresh),
            (locked_item.id().clone(), Action::ToggleLock),
            (autostart_item.id().clone(), Action::ToggleAutostart),
            (quit.id().clone(), Action::Quit),
        ];
        ids.extend(
            sections
                .iter()
                .map(|(section, item)| (item.id().clone(), Action::ToggleSection(*section))),
        );

        let (tx, rx) = mpsc::channel();
        let menu_tx = tx.clone();
        let menu_ctx = ctx.clone();
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            if let Some((_, action)) = ids.iter().find(|(id, _)| *id == event.id) {
                let _ = menu_tx.send(*action);
                menu_ctx.request_repaint();
            }
        })));

        let click_ctx = ctx.clone();
        TrayIconEvent::set_event_handler(Some(move |event: TrayIconEvent| {
            if let TrayIconEvent::Click {
                button: MouseButton::Left,
                button_state: MouseButtonState::Up,
                ..
            } = event
            {
                let _ = tx.send(Action::ToggleVisible);
                click_ctx.request_repaint();
            }
        }));

        let icon = TrayIconBuilder::new()
            .with_menu(Box::new(menu.clone()))
            .with_menu_on_left_click(false)
            .with_tooltip("Claude Usage")
            .with_icon(Icon::from_resource(1, Some((32, 32))).map_err(|e| e.to_string())?)
            .build()
            .map_err(|e| e.to_string())?;

        Ok(Self {
            _icon: icon,
            menu,
            rx,
            visible: visible_item,
            locked: locked_item,
            autostart: autostart_item,
            sections,
        })
    }

    pub fn show_menu(&self, window: &impl HasWindowHandle) {
        if let Ok(RawWindowHandle::Win32(handle)) = window.window_handle().map(|h| h.as_raw()) {
            unsafe {
                self.menu
                    .show_context_menu_for_hwnd(handle.hwnd.get(), None)
            };
        }
    }

    pub fn actions(&self) -> Vec<Action> {
        self.rx.try_iter().collect()
    }

    pub fn set_visible(&self, value: bool) {
        self.visible.set_checked(value);
    }

    pub fn set_locked(&self, value: bool) {
        self.locked.set_checked(value);
    }

    pub fn set_section(&self, section: Section, value: bool) {
        if let Some((_, item)) = self.sections.iter().find(|(s, _)| *s == section) {
            item.set_checked(value);
        }
    }

    pub fn set_autostart(&self, value: bool) {
        self.autostart.set_checked(value);
    }
}
