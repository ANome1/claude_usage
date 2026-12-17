use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_COLOR_NONE, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_DONOTROUND,
    DwmExtendFrameIntoClientArea, DwmSetWindowAttribute,
};
use windows_sys::Win32::UI::Controls::MARGINS;
use windows_sys::Win32::UI::Shell::{DefSubclassProc, SetWindowSubclass};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SWP_FRAMECHANGED, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER,
    SetWindowDisplayAffinity, SetWindowPos, WDA_EXCLUDEFROMCAPTURE, WDA_NONE, WM_NCCALCSIZE,
};

const SUBCLASS_ID: usize = 1;

use crate::journal;

/// `hide_from_capture` : en verre liquide, le widget ne doit pas apparaître dans sa
/// propre capture du fond (ni dans les captures d'écran).
pub fn apply(window: &impl HasWindowHandle, hide_from_capture: bool) {
    let hwnd = match window.window_handle().map(|handle| handle.as_raw()) {
        Ok(RawWindowHandle::Win32(handle)) => handle.hwnd.get() as HWND,
        Ok(_) => return,
        Err(error) => {
            journal::error("fenêtre introuvable pour retirer la bordure", error);
            return;
        }
    };
    set(hwnd, DWMWA_BORDER_COLOR as u32, DWMWA_COLOR_NONE);
    set(
        hwnd,
        DWMWA_WINDOW_CORNER_PREFERENCE as u32,
        DWMWCP_DONOTROUND as u32,
    );
    let no_frame = MARGINS {
        cxLeftWidth: 0,
        cxRightWidth: 0,
        cyTopHeight: 0,
        cyBottomHeight: 0,
    };
    let result = unsafe { DwmExtendFrameIntoClientArea(hwnd, &no_frame) };
    if result < 0 {
        journal::error("ombre de fenêtre non retirée", format!("{result:#x}"));
    }
    remove_top_line(hwnd);
    let affinity = if hide_from_capture {
        WDA_EXCLUDEFROMCAPTURE
    } else {
        WDA_NONE
    };
    if unsafe { SetWindowDisplayAffinity(hwnd, affinity) } == 0 {
        journal::error(
            "exclusion des captures refusée",
            std::io::Error::last_os_error(),
        );
    }
}

fn remove_top_line(hwnd: HWND) {
    if unsafe { SetWindowSubclass(hwnd, Some(full_client_area), SUBCLASS_ID, 0) } == 0 {
        journal::error("bord supérieur non retiré", std::io::Error::last_os_error());
        return;
    }
    let flags = SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE;
    unsafe { SetWindowPos(hwnd, std::ptr::null_mut(), 0, 0, 0, 0, flags) };
}

unsafe extern "system" fn full_client_area(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _id: usize,
    _data: usize,
) -> LRESULT {
    if message == WM_NCCALCSIZE && wparam != 0 {
        return 0;
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

fn set(hwnd: HWND, attribute: u32, value: u32) {
    let result = unsafe {
        DwmSetWindowAttribute(
            hwnd,
            attribute,
            (&value as *const u32).cast(),
            size_of::<u32>() as u32,
        )
    };
    if result < 0 {
        journal::error("attribut DWM refusé", format!("{attribute} -> {result:#x}"));
    }
}
