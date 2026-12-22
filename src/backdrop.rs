//! Verre liquide, repris de contrib-widget (branche sandbox/liquid-glass, encore en cours) :
//! un processus auxiliaire capture ce qui est derrière le widget, le widget le floute
//! et le déforme sur les bords. Le widget est exclu des captures pour ne pas se voir.

use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, Command, Stdio};
use std::ptr::null_mut;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use eframe::egui::{self, Color32, ColorImage};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DwmGetWindowAttribute,
};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CreateCompatibleBitmap,
    CreateCompatibleDC, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC, GetDIBits, GetWindowRgnBox,
    NULLREGION, ReleaseDC, SRCCOPY, SelectObject,
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GW_HWNDPREV, GWL_EXSTYLE, GWL_STYLE, GetLayeredWindowAttributes, GetWindow,
    GetWindowDisplayAffinity, GetWindowLongPtrW, GetWindowRect, IsIconic, IsWindow,
    IsWindowVisible, IsZoomed, LWA_ALPHA, LWA_COLORKEY, WDA_EXCLUDEFROMCAPTURE, WS_CAPTION,
    WS_EX_LAYERED, WS_EX_TRANSPARENT, WS_THICKFRAME,
};

use crate::background::{Area, Background, paths};
use crate::journal;
use crate::magnet;

/// Une capture du fond toutes les 250 ms : le flou rend un rythme plus rapide invisible,
/// et chaque image envoyée coûte un nouveau rendu du panneau.
pub const REFRESH: Duration = Duration::from_millis(250);
/// Écart, sur 255, en dessous duquel un pixel passe pour inchangé. Une image sans aucun
/// pixel changé n'est pas envoyée : le widget ne se redessine pas pour rien.
const UNCHANGED: u8 = 8;
const IDLE: Duration = Duration::from_millis(500);
/// Largeur de l'ombre que Windows dessine autour des fenêtres, à 100 % d'échelle.
const SHADOW: i32 = 24;
const DOWNSCALE: usize = 4;
const BLUR_RADIUS: usize = 3;
const EDGE_BAND: f32 = 7.0;
const LENS_STRENGTH: f32 = 0.35;

const HELPER_FLAG: &str = "--glass-capture";

pub struct Backdrop {
    latest: Arc<Mutex<Option<ColorImage>>>,
    helper: Option<Child>,
}

impl Backdrop {
    pub fn new() -> Self {
        Self {
            latest: Arc::new(Mutex::new(None)),
            helper: None,
        }
    }

    /// Lance la capture au besoin et rend la dernière image floutée, si une nouvelle
    /// est arrivée depuis l'appel précédent.
    pub fn update(
        &mut self,
        ctx: &egui::Context,
        window: &impl HasWindowHandle,
    ) -> Option<ColorImage> {
        if self.helper.is_none()
            && let Some(hwnd) = hwnd(window)
        {
            match spawn_helper(hwnd, ctx.clone(), self.latest.clone()) {
                Ok(child) => self.helper = Some(child),
                Err(error) => journal::error("capture du fond indisponible", error),
            }
        }
        self.latest.lock().ok().and_then(|mut latest| latest.take())
    }

    pub fn stop(&mut self) {
        if let Some(mut child) = self.helper.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
        if let Ok(mut latest) = self.latest.lock() {
            *latest = None;
        }
    }
}

impl Drop for Backdrop {
    fn drop(&mut self) {
        self.stop();
    }
}

pub fn helper_target() -> Option<isize> {
    let mut args = std::env::args().skip(1);
    if args.next()? != HELPER_FLAG {
        return None;
    }
    args.next()?.parse().ok()
}

pub fn run_helper(target: isize) {
    let hwnd = target as HWND;
    let mut out = std::io::stdout().lock();
    let mut previous: Option<(usize, usize, Vec<u8>)> = None;
    let mut background: Option<Background> = None;
    let mut last_covers = Vec::new();
    while unsafe { IsWindow(hwnd) } != 0 {
        let Some(area) = visible_area(hwnd) else {
            std::thread::sleep(IDLE);
            continue;
        };
        let background = background.get_or_insert_with(|| Background::new(area));
        background.move_to(area);
        let before = covers(hwnd, area);
        if before.iter().any(|(_, cover)| cover.contains(area)) {
            last_covers = before;
            std::thread::sleep(IDLE);
            continue;
        }
        if let Some(screen) = capture(area) {
            let after = covers(hwnd, area);
            // L'écran montre une fenêtre avec un peu de retard, et encore un instant après
            // sa fermeture : on ignore tout son trajet depuis la capture précédente.
            let seen = [last_covers, before, after.clone()].concat();
            background.learn(&screen, &paths(&seen));
            last_covers = after;
        } else {
            last_covers = before;
        }
        let (width, height) = (area.width(), area.height());
        if let Some(pixels) = background.image()
            && !previous
                .as_ref()
                .is_some_and(|(w, h, before)| (*w, *h) == (width, height) && same(before, &pixels))
        {
            let header = [(width as u32).to_le_bytes(), (height as u32).to_le_bytes()].concat();
            if out
                .write_all(&header)
                .and_then(|()| out.write_all(&pixels))
                .and_then(|()| out.flush())
                .is_err()
            {
                return;
            }
            previous = Some((width, height, pixels));
        }
        std::thread::sleep(REFRESH);
    }
}

/// Place du widget à l'écran ; `None` s'il est masqué ou réduit.
fn visible_area(hwnd: HWND) -> Option<Area> {
    if unsafe { IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 } {
        return None;
    }
    window_rect(hwnd)
        .map(Area::from)
        .filter(|area| area.width() > 0 && area.height() > 0)
}

/// Fenêtres posées devant `hwnd` qui cachent une partie de `area`, avec leur place.
fn covers(hwnd: HWND, area: Area) -> Vec<(isize, Area)> {
    let mut found = Vec::new();
    let mut above = unsafe { GetWindow(hwnd, GW_HWNDPREV) };
    while !above.is_null() {
        if hides(above)
            && let Some(cover) = drawn_area(above)
            && cover.intersect(area).is_some()
        {
            found.push((above as isize, cover));
        }
        above = unsafe { GetWindow(above, GW_HWNDPREV) };
    }
    found
}

/// La fenêtre se voit-elle dans une copie de l'écran ? Les calques transparents (overlays
/// de jeu…) couvrent souvent tout l'écran sans rien y dessiner : ils ne comptent pas.
fn hides(window: HWND) -> bool {
    if unsafe { IsWindowVisible(window) == 0 || IsIconic(window) != 0 } {
        return false;
    }
    let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
    if style & WS_EX_TRANSPARENT != 0 || (style & WS_EX_LAYERED != 0 && !evenly_layered(window)) {
        return false;
    }
    // Les autres widgets en verre liquide sont absents des captures, comme celui-ci.
    let mut affinity = 0u32;
    if unsafe { GetWindowDisplayAffinity(window, &mut affinity) } != 0
        && affinity == WDA_EXCLUDEFROMCAPTURE
    {
        return false;
    }
    let mut cloaked = 0u32;
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_CLOAKED as u32,
            (&mut cloaked as *mut u32).cast(),
            4,
        )
    };
    read != 0 || cloaked == 0
}

/// Fenêtre à calque dessinée d'un bloc, à une opacité unique non nulle.
fn evenly_layered(window: HWND) -> bool {
    let (mut alpha, mut flags) = (0u8, 0u32);
    let read =
        unsafe { GetLayeredWindowAttributes(window, null_mut(), &mut alpha, &mut flags) } != 0;
    read && flags & LWA_COLORKEY == 0 && (flags & LWA_ALPHA == 0 || alpha > 0)
}

/// Ce que la fenêtre dessine à l'écran, son ombre comprise.
fn drawn_area(window: HWND) -> Option<Area> {
    let outer = window_rect(window)?;
    // Une région (Island) limite le dessin à une partie de la fenêtre.
    let mut region = EMPTY;
    if unsafe { GetWindowRgnBox(window, &mut region) } > NULLREGION {
        return Some(Area {
            left: outer.left + region.left,
            top: outer.top + region.top,
            right: outer.left + region.right,
            bottom: outer.top + region.bottom,
        });
    }
    let mut frame = EMPTY;
    let read = unsafe {
        DwmGetWindowAttribute(
            window,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            (&mut frame as *mut RECT).cast(),
            size_of::<RECT>() as u32,
        )
    };
    let area = Area::from(if read == 0 { frame } else { outer });
    let style = unsafe { GetWindowLongPtrW(window, GWL_STYLE) } as u32;
    let shadow = style & (WS_CAPTION | WS_THICKFRAME) != 0
        && unsafe { IsZoomed(window) } == 0
        && !magnet::is_widget(window);
    if !shadow {
        return Some(area);
    }
    let dpi = unsafe { GetDpiForWindow(window) }.max(96) as i32;
    Some(area.grow(SHADOW * dpi / 96))
}

const EMPTY: RECT = RECT {
    left: 0,
    top: 0,
    right: 0,
    bottom: 0,
};

impl From<RECT> for Area {
    fn from(r: RECT) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

fn window_rect(window: HWND) -> Option<RECT> {
    let mut rect = EMPTY;
    (unsafe { GetWindowRect(window, &mut rect) } != 0).then_some(rect)
}

fn spawn_helper(
    hwnd: HWND,
    ctx: egui::Context,
    latest: Arc<Mutex<Option<ColorImage>>>,
) -> std::io::Result<Child> {
    let mut child = Command::new(std::env::current_exe()?)
        .arg(HELPER_FLAG)
        .arg((hwnd as isize).to_string())
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()?;
    let mut stdout = child.stdout.take().ok_or(std::io::ErrorKind::BrokenPipe)?;
    std::thread::spawn(move || {
        let mut header = [0u8; 8];
        while stdout.read_exact(&mut header).is_ok() {
            let [w0, w1, w2, w3, h0, h1, h2, h3] = header;
            let width = u32::from_le_bytes([w0, w1, w2, w3]) as usize;
            let height = u32::from_le_bytes([h0, h1, h2, h3]) as usize;
            let mut pixels = vec![0u8; width * height * 4];
            if stdout.read_exact(&mut pixels).is_err() {
                return;
            }
            let image = glass(width, height, &pixels);
            if let Ok(mut slot) = latest.lock() {
                *slot = Some(image);
            }
            ctx.request_repaint();
        }
    });
    Ok(child)
}

fn hwnd(window: &impl HasWindowHandle) -> Option<HWND> {
    match window.window_handle().ok()?.as_raw() {
        RawWindowHandle::Win32(handle) => Some(handle.hwnd.get() as HWND),
        _ => None,
    }
}

/// Deux images de même taille sont-elles pareilles à l'œil ? Chaque pixel compte : une
/// moyenne laisserait en place un petit reste d'une fenêtre déjà partie.
fn same(before: &[u8], after: &[u8]) -> bool {
    before
        .iter()
        .zip(after)
        .all(|(b, a)| b.abs_diff(*a) <= UNCHANGED)
}

/// Copie de l'écran sur `area`, fenêtres de devant comprises ; `None` si Windows la refuse
/// (session verrouillée).
fn capture(area: Area) -> Option<Vec<u8>> {
    let width = area.width() as i32;
    let height = area.height() as i32;
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    let copied;
    unsafe {
        let screen = GetDC(null_mut());
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, bitmap);
        copied = BitBlt(
            memory,
            0,
            0,
            width,
            height,
            screen,
            area.left,
            area.top,
            SRCCOPY | CAPTUREBLT,
        ) != 0;
        SelectObject(memory, old);
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        GetDIBits(
            memory,
            bitmap,
            0,
            height as u32,
            pixels.as_mut_ptr().cast(),
            &mut info,
            DIB_RGB_COLORS,
        );
        DeleteObject(bitmap);
        DeleteDC(memory);
        ReleaseDC(null_mut(), screen);
    }
    copied.then_some(pixels)
}

fn glass(width: usize, height: usize, bgra: &[u8]) -> ColorImage {
    let w = (width / DOWNSCALE).max(1);
    let h = (height / DOWNSCALE).max(1);
    let mut small = vec![[0f32; 3]; w * h];
    for y in 0..h {
        for x in 0..w {
            let mut sum = [0f32; 3];
            for dy in 0..DOWNSCALE {
                for dx in 0..DOWNSCALE {
                    let sx = (x * DOWNSCALE + dx).min(width - 1);
                    let sy = (y * DOWNSCALE + dy).min(height - 1);
                    let i = (sy * width + sx) * 4;
                    sum[0] += bgra[i + 2] as f32;
                    sum[1] += bgra[i + 1] as f32;
                    sum[2] += bgra[i] as f32;
                }
            }
            let n = (DOWNSCALE * DOWNSCALE) as f32;
            small[y * w + x] = [sum[0] / n, sum[1] / n, sum[2] / n];
        }
    }
    for _ in 0..2 {
        small = box_blur(&small, w, h, BLUR_RADIUS, true);
        small = box_blur(&small, w, h, BLUR_RADIUS, false);
    }

    let center = (w as f32 / 2.0, h as f32 / 2.0);
    let mut pixels = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            let (px, py) = (x as f32 + 0.5, y as f32 + 0.5);
            let edge = px.min(py).min(w as f32 - px).min(h as f32 - py);
            let lens = (1.0 - (edge / EDGE_BAND).min(1.0)).powi(2) * LENS_STRENGTH;
            let sx = center.0 + (px - center.0) * (1.0 - lens);
            let sy = center.1 + (py - center.1) * (1.0 - lens);
            let [r, g, b] = sample(&small, w, h, sx - 0.5, sy - 0.5);
            let clamp = |c: f32| c.clamp(0.0, 255.0) as u8;
            pixels.push(Color32::from_rgb(clamp(r), clamp(g), clamp(b)));
        }
    }
    ColorImage::new([w, h], pixels)
}

fn box_blur(
    src: &[[f32; 3]],
    w: usize,
    h: usize,
    radius: usize,
    horizontal: bool,
) -> Vec<[f32; 3]> {
    let mut out = vec![[0f32; 3]; w * h];
    let (len, lines) = if horizontal { (w, h) } else { (h, w) };
    let at = |line: usize, i: usize| {
        if horizontal {
            line * w + i
        } else {
            i * w + line
        }
    };
    for line in 0..lines {
        for i in 0..len {
            let from = i.saturating_sub(radius);
            let to = (i + radius).min(len - 1);
            let mut sum = [0f32; 3];
            for k in from..=to {
                let p = src[at(line, k)];
                sum[0] += p[0];
                sum[1] += p[1];
                sum[2] += p[2];
            }
            let n = (to - from + 1) as f32;
            out[at(line, i)] = [sum[0] / n, sum[1] / n, sum[2] / n];
        }
    }
    out
}

fn sample(src: &[[f32; 3]], w: usize, h: usize, x: f32, y: f32) -> [f32; 3] {
    let x = x.clamp(0.0, (w - 1) as f32);
    let y = y.clamp(0.0, (h - 1) as f32);
    let (x0, y0) = (x.floor() as usize, y.floor() as usize);
    let (x1, y1) = ((x0 + 1).min(w - 1), (y0 + 1).min(h - 1));
    let (fx, fy) = (x - x0 as f32, y - y0 as f32);
    let lerp = |a: [f32; 3], b: [f32; 3], t: f32| {
        [
            a[0] + (b[0] - a[0]) * t,
            a[1] + (b[1] - a[1]) * t,
            a[2] + (b[2] - a[2]) * t,
        ]
    };
    let top = lerp(src[y0 * w + x0], src[y0 * w + x1], fx);
    let bottom = lerp(src[y1 * w + x0], src[y1 * w + x1], fx);
    lerp(top, bottom, fy)
}
