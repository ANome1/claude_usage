use eframe::egui::{Pos2, Vec2};
use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::Graphics::Gdi::{MONITOR_DEFAULTTONULL, MonitorFromPoint};
use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;

pub fn is_visible(position: Pos2, size: Vec2) -> bool {
    let center = position + size / 2.0;
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    [1.0, scale]
        .iter()
        .any(|factor| on_a_monitor(center * *factor))
}

fn on_a_monitor(point: Pos2) -> bool {
    let point = POINT {
        x: point.x.round() as i32,
        y: point.y.round() as i32,
    };
    !unsafe { MonitorFromPoint(point, MONITOR_DEFAULTTONULL) }.is_null()
}
