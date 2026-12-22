//! Disposition magnétique : pendant un déplacement, le widget se colle aux bords de la
//! zone de travail de l'écran (barre des tâches exclue) et aux autres widgets, à un écart
//! régulier, et s'aligne sur leurs bords. Windows recalcule la position depuis le curseur
//! à chaque `WM_MOVING` : il suffit de s'éloigner pour décoller.
//!
//! Quand un widget change de taille, ses voisins collés à droite et en dessous suivent
//! son bord, en chaîne : il les pousse au lieu de les recouvrir, et ils reviennent quand
//! il rapetisse. Rien ne tourne en continu : seulement au changement de taille.
//!
//! Chaque widget porte la propriété `PROPERTY` sur sa fenêtre, même aimantation coupée,
//! pour que les autres se collent à lui. C'est la seule convention entre widgets.

use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
};
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    EnumWindows, GetPropW, GetWindowRect, IsIconic, IsWindowVisible, SWP_ASYNCWINDOWPOS,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetPropW, SetWindowPos, WINDOWPOS,
};
use windows_sys::core::BOOL;

use crate::journal;

/// Distance en dessous de laquelle un bord attire, à 100 % d'échelle.
const REACH: i32 = 16;
/// Écart laissé entre deux widgets et avec les bords de l'écran, à 100 % d'échelle.
const GAP: i32 = 12;
/// « PrettyFlackoWidget », en UTF-16 terminé par zéro.
const PROPERTY: &[u16] = &[
    b'P' as u16,
    b'r' as u16,
    b'e' as u16,
    b't' as u16,
    b't' as u16,
    b'y' as u16,
    b'F' as u16,
    b'l' as u16,
    b'a' as u16,
    b'c' as u16,
    b'k' as u16,
    b'o' as u16,
    b'W' as u16,
    b'i' as u16,
    b'd' as u16,
    b'g' as u16,
    b'e' as u16,
    b't' as u16,
    0,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Bounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Bounds {
    fn width(self) -> i32 {
        self.right - self.left
    }

    fn height(self) -> i32 {
        self.bottom - self.top
    }

    fn at(self, left: i32, top: i32) -> Self {
        Self {
            left,
            top,
            right: left + self.width(),
            bottom: top + self.height(),
        }
    }
}

impl From<RECT> for Bounds {
    fn from(r: RECT) -> Self {
        Self {
            left: r.left,
            top: r.top,
            right: r.right,
            bottom: r.bottom,
        }
    }
}

/// Position aimantée de `moving`. Chaque axe se colle au bord le plus proche à portée ;
/// sans bord à portée, la position reste celle de la souris. La taille ne change jamais.
pub fn snap(moving: Bounds, work: Bounds, others: &[Bounds], reach: i32, gap: i32) -> Bounds {
    let (w, h) = (moving.width(), moving.height());
    let mut xs = vec![work.left + gap, work.right - gap - w];
    let mut ys = vec![work.top + gap, work.bottom - gap - h];
    for o in others {
        // Un widget n'attire sur un axe que s'il est en face sur l'autre axe.
        if o.top - reach < moving.bottom && moving.top < o.bottom + reach {
            xs.extend([o.right + gap, o.left - gap - w]);
        }
        if o.left - reach < moving.right && moving.left < o.right + reach {
            ys.extend([o.bottom + gap, o.top - gap - h]);
        }
        // Alignement : mêmes bords qu'un widget voisin, sur l'axe où ils se suivent.
        if o.top - gap - reach < moving.bottom && moving.top < o.bottom + gap + reach {
            ys.extend([o.top, o.bottom - h]);
        }
        if o.left - gap - reach < moving.right && moving.left < o.right + gap + reach {
            xs.extend([o.left, o.right - w]);
        }
    }
    moving.at(
        nearest(moving.left, &xs, reach),
        nearest(moving.top, &ys, reach),
    )
}

/// Voisins à déplacer quand `old` devient `new` (même coin haut gauche) : ceux collés à
/// droite suivent le bord droit, ceux collés en dessous le bord bas, et ainsi de suite de
/// proche en proche. Rend l'indice de chaque voisin dans `others` et sa nouvelle place.
pub fn push(
    old: Bounds,
    new: Bounds,
    others: &[Bounds],
    reach: i32,
    gap: i32,
) -> Vec<(usize, Bounds)> {
    let mut placed: Vec<Option<Bounds>> = vec![None; others.len()];
    let mut queue = vec![(old, new)];
    while let Some((before, after)) = queue.pop() {
        let dx = after.right - before.right;
        let dy = after.bottom - before.bottom;
        for (index, other) in others.iter().enumerate() {
            if placed[index].is_some() {
                continue;
            }
            let o = *other;
            let facing_x = o.top < before.bottom + reach && before.top < o.bottom + reach;
            let facing_y = o.left < before.right + reach && before.left < o.right + reach;
            // Collé à droite (ou recouvert en grandissant) : suit le bord droit.
            let right = dx != 0
                && facing_x
                && o.left >= before.right - reach
                && (o.left - before.right <= gap + reach || o.left < after.right + gap);
            // Collé en dessous : suit le bord bas.
            let below = dy != 0
                && facing_y
                && o.top >= before.bottom - reach
                && (o.top - before.bottom <= gap + reach || o.top < after.bottom + gap);
            let moved = match (right, below) {
                (true, _) => o.at(o.left + dx, o.top),
                (false, true) => o.at(o.left, o.top + dy),
                _ => continue,
            };
            placed[index] = Some(moved);
            queue.push((o, moved));
        }
    }
    placed
        .into_iter()
        .enumerate()
        .filter_map(|(index, bounds)| bounds.map(|b| (index, b)))
        .collect()
}

/// `WM_WINDOWPOSCHANGING` : si la taille change, pousse les voisins avant qu'elle ne
/// change.
///
/// # Safety
/// `lparam` doit venir d'un message `WM_WINDOWPOSCHANGING` adressé à `hwnd`.
pub unsafe fn resizing(hwnd: HWND, lparam: LPARAM) {
    let pos = unsafe { &*(lparam as *const WINDOWPOS) };
    if pos.flags & SWP_NOSIZE != 0 || unsafe { IsWindowVisible(hwnd) } == 0 {
        return;
    }
    let mut rect: RECT = unsafe { std::mem::zeroed() };
    if unsafe { GetWindowRect(hwnd, &mut rect) } == 0 {
        return;
    }
    let old = Bounds::from(rect);
    let (left, top) = if pos.flags & SWP_NOMOVE != 0 {
        (old.left, old.top)
    } else {
        (pos.x, pos.y)
    };
    // Seulement un changement de taille sur place : un déplacement n'est pas une poussée.
    if (left, top) != (old.left, old.top) || (pos.cx, pos.cy) == (old.width(), old.height()) {
        return;
    }
    let new = Bounds {
        left,
        top,
        right: left + pos.cx,
        bottom: top + pos.cy,
    };
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
    let scale = |v: i32| v * dpi / 96;
    let neighbours = widgets(hwnd);
    let bounds: Vec<Bounds> = neighbours.iter().map(|(_, b)| *b).collect();
    for (index, moved) in push(old, new, &bounds, scale(REACH), scale(GAP)) {
        let flags = SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS;
        unsafe {
            SetWindowPos(
                neighbours[index].0,
                std::ptr::null_mut(),
                moved.left,
                moved.top,
                0,
                0,
                flags,
            )
        };
    }
}

fn nearest(value: i32, candidates: &[i32], reach: i32) -> i32 {
    candidates
        .iter()
        .map(|&c| ((c - value).abs(), c))
        .filter(|&(distance, _)| distance <= reach)
        .min()
        .map_or(value, |(_, c)| c)
}

/// Marque la fenêtre comme widget, pour que les autres s'y collent.
pub fn mark(hwnd: HWND) {
    if unsafe { SetPropW(hwnd, PROPERTY.as_ptr(), 1 as _) } == 0 {
        journal::error(
            "fenêtre non marquée comme widget",
            std::io::Error::last_os_error(),
        );
    }
}

/// La fenêtre est-elle un widget marqué par `mark` ?
pub fn is_widget(hwnd: HWND) -> bool {
    !unsafe { GetPropW(hwnd, PROPERTY.as_ptr()) }.is_null()
}

/// `WM_MOVING` : `lparam` pointe sur le rectangle proposé, modifiable sur place.
///
/// # Safety
/// `lparam` doit venir d'un message `WM_MOVING` adressé à `hwnd`.
pub unsafe fn moving(hwnd: HWND, lparam: LPARAM) {
    let rect = unsafe { &mut *(lparam as *mut RECT) };
    let proposed = Bounds::from(*rect);
    let Some(work) = work_area(rect) else {
        return;
    };
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
    let scale = |v: i32| v * dpi / 96;
    let snapped = snap(proposed, work, &others(hwnd), scale(REACH), scale(GAP));
    *rect = RECT {
        left: snapped.left,
        top: snapped.top,
        right: snapped.right,
        bottom: snapped.bottom,
    };
}

fn work_area(rect: &RECT) -> Option<Bounds> {
    let monitor = unsafe { MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST) };
    let mut info: MONITORINFO = unsafe { std::mem::zeroed() };
    info.cbSize = size_of::<MONITORINFO>() as u32;
    (unsafe { GetMonitorInfoW(monitor, &mut info) } != 0).then(|| info.rcWork.into())
}

/// Les autres widgets visibles.
fn others(me: HWND) -> Vec<Bounds> {
    widgets(me).into_iter().map(|(_, bounds)| bounds).collect()
}

/// Les autres widgets visibles, avec leur fenêtre.
fn widgets(me: HWND) -> Vec<(HWND, Bounds)> {
    struct Search {
        me: HWND,
        found: Vec<(HWND, Bounds)>,
    }
    unsafe extern "system" fn visit(hwnd: HWND, data: LPARAM) -> BOOL {
        let search = unsafe { &mut *(data as *mut Search) };
        let widget = hwnd != search.me
            && unsafe { IsWindowVisible(hwnd) } != 0
            && unsafe { IsIconic(hwnd) } == 0
            && is_widget(hwnd);
        let mut rect: RECT = unsafe { std::mem::zeroed() };
        if widget && unsafe { GetWindowRect(hwnd, &mut rect) } != 0 {
            search.found.push((hwnd, rect.into()));
        }
        1
    }
    let mut search = Search {
        me,
        found: Vec::new(),
    };
    unsafe { EnumWindows(Some(visit), &mut search as *mut Search as LPARAM) };
    search.found
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Bounds = Bounds {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1032,
    };

    fn rect(left: i32, top: i32, w: i32, h: i32) -> Bounds {
        Bounds {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    }

    #[test]
    fn far_from_everything_stays_under_the_mouse() {
        let r = rect(500, 400, 300, 200);
        assert_eq!(snap(r, WORK, &[], 16, 12), r);
    }

    #[test]
    fn sticks_to_screen_edges_with_a_gap() {
        let snapped = snap(rect(5, 1032 - 200 - 20, 300, 200), WORK, &[], 16, 12);
        assert_eq!((snapped.left, snapped.bottom), (12, 1032 - 12));
    }

    #[test]
    fn sticks_beside_another_widget_and_aligns_its_top() {
        let other = rect(100, 100, 300, 200);
        let snapped = snap(rect(420, 108, 200, 150), WORK, &[other], 16, 12);
        assert_eq!((snapped.left, snapped.top), (100 + 300 + 12, 100));
    }

    #[test]
    fn stacks_under_another_widget_and_aligns_its_left() {
        let other = rect(100, 100, 300, 200);
        let snapped = snap(rect(95, 318, 300, 150), WORK, &[other], 16, 12);
        assert_eq!((snapped.left, snapped.top), (100, 100 + 200 + 12));
    }

    #[test]
    fn a_widget_far_away_on_the_other_axis_does_not_attract() {
        let other = rect(100, 800, 300, 200);
        let r = rect(410, 100, 200, 150);
        assert_eq!(snap(r, WORK, &[other], 16, 12), r);
    }

    #[test]
    fn growing_pushes_the_right_neighbour_and_its_neighbour() {
        let me = rect(0, 0, 100, 100);
        let grown = rect(0, 0, 160, 100);
        let next = rect(112, 0, 80, 80);
        let after_next = rect(204, 10, 50, 50);
        let far = rect(600, 0, 50, 50);
        let moved = push(me, grown, &[next, after_next, far], 16, 12);
        assert_eq!(
            moved,
            vec![(0, rect(172, 0, 80, 80)), (1, rect(264, 10, 50, 50))]
        );
    }

    #[test]
    fn growing_down_pushes_the_widget_below_and_shrinking_pulls_it_back() {
        let me = rect(0, 0, 100, 100);
        let below = rect(0, 112, 100, 50);
        let moved = push(me, rect(0, 0, 100, 200), &[below], 16, 12);
        assert_eq!(moved, vec![(0, rect(0, 212, 100, 50))]);
        let moved = push(rect(0, 0, 100, 200), me, &[rect(0, 212, 100, 50)], 16, 12);
        assert_eq!(moved, vec![(0, below)]);
    }

    #[test]
    fn widgets_beside_on_the_other_axis_stay_put() {
        let me = rect(0, 0, 100, 100);
        let left_of_me = rect(-200, 0, 100, 100);
        let far_below = rect(500, 400, 100, 100);
        assert!(push(me, rect(0, 0, 150, 150), &[left_of_me, far_below], 16, 12).is_empty());
    }

    #[test]
    fn size_never_changes() {
        let r = rect(3, 3, 333, 222);
        let snapped = snap(r, WORK, &[rect(340, 0, 100, 100)], 16, 12);
        assert_eq!((snapped.width(), snapped.height()), (333, 222));
    }
}
