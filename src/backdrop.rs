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
use windows_sys::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows_sys::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CAPTUREBLT, CombineRgn, CreateCompatibleBitmap,
    CreateCompatibleDC, CreateRectRgnIndirect, DIB_RGB_COLORS, DeleteDC, DeleteObject, GetDC,
    GetDIBits, NULLREGION, RGN_DIFF, ReleaseDC, SRCCOPY, SelectObject,
};
use windows_sys::Win32::System::Threading::CREATE_NO_WINDOW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GW_HWNDPREV, GWL_EXSTYLE, GetWindow, GetWindowLongPtrW, GetWindowRect, IsIconic, IsWindow,
    IsWindowVisible, WS_EX_LAYERED, WS_EX_TRANSPARENT,
};

use crate::journal;

/// Une capture du fond toutes les 250 ms : le flou rend un rythme plus rapide invisible,
/// et chaque image envoyée coûte un nouveau rendu du panneau.
pub const REFRESH: Duration = Duration::from_millis(250);
/// Écart moyen, sur 255, en dessous duquel une capture passe pour identique à la
/// précédente et n'est pas envoyée : le widget ne se redessine pas pour rien.
const UNCHANGED: u64 = 2;
const IDLE: Duration = Duration::from_millis(500);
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
    while unsafe { IsWindow(hwnd) } != 0 {
        if !on_screen(hwnd) {
            std::thread::sleep(IDLE);
            continue;
        }
        if let Some((width, height, pixels)) = capture(hwnd)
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

fn on_screen(hwnd: HWND) -> bool {
    if unsafe { IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 } {
        return false;
    }
    let Some(rect) = window_rect(hwnd) else {
        return false;
    };
    let visible = unsafe { CreateRectRgnIndirect(&rect) };
    let mut above = unsafe { GetWindow(hwnd, GW_HWNDPREV) };
    let mut uncovered = true;
    while !above.is_null() {
        if hides(above)
            && let Some(cover) = window_rect(above)
        {
            let cover = unsafe { CreateRectRgnIndirect(&cover) };
            let left = unsafe { CombineRgn(visible, visible, cover, RGN_DIFF) };
            unsafe { DeleteObject(cover) };
            if left == NULLREGION {
                uncovered = false;
                break;
            }
        }
        above = unsafe { GetWindow(above, GW_HWNDPREV) };
    }
    unsafe { DeleteObject(visible) };
    uncovered
}

fn hides(window: HWND) -> bool {
    if unsafe { IsWindowVisible(window) == 0 || IsIconic(window) != 0 } {
        return false;
    }
    let style = unsafe { GetWindowLongPtrW(window, GWL_EXSTYLE) } as u32;
    if style & (WS_EX_LAYERED | WS_EX_TRANSPARENT) != 0 {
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

fn window_rect(window: HWND) -> Option<RECT> {
    let mut rect = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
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

/// Deux captures de même taille sont-elles pareilles à l'œil, une fois floutées ? On
/// compare un pixel sur 16, c'est assez pour un fond flouté et quasi gratuit.
fn same(before: &[u8], after: &[u8]) -> bool {
    let step = 16 * 4;
    let mut total = 0u64;
    let mut count = 0u64;
    for i in (0..after.len().min(before.len())).step_by(step) {
        for c in 0..3 {
            total += u64::from(before[i + c].abs_diff(after[i + c]));
        }
        count += 3;
    }
    count == 0 || total / count < UNCHANGED
}

fn capture(hwnd: HWND) -> Option<(usize, usize, Vec<u8>)> {
    let rect = window_rect(hwnd)?;
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width <= 0 || height <= 0 {
        return None;
    }
    let mut pixels = vec![0u8; (width * height * 4) as usize];
    unsafe {
        let screen = GetDC(null_mut());
        let memory = CreateCompatibleDC(screen);
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, bitmap);
        BitBlt(
            memory,
            0,
            0,
            width,
            height,
            screen,
            rect.left,
            rect.top,
            SRCCOPY | CAPTUREBLT,
        );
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
    Some((width as usize, height as usize, pixels))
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
