//! Mémoire de ce qu'il y a derrière le widget. La copie de l'écran contient aussi les
//! fenêtres posées devant lui : leurs zones sont ignorées, on y garde la dernière image
//! connue du fond, ou à défaut la couleur connue la plus proche.

/// Zone de l'écran, en pixels ; `right` et `bottom` sont exclus.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Area {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Area {
    pub fn width(self) -> usize {
        (self.right - self.left).max(0) as usize
    }

    pub fn height(self) -> usize {
        (self.bottom - self.top).max(0) as usize
    }

    pub fn grow(self, by: i32) -> Self {
        Self {
            left: self.left - by,
            top: self.top - by,
            right: self.right + by,
            bottom: self.bottom + by,
        }
    }

    pub fn contains(self, other: Self) -> bool {
        self.intersect(other) == Some(other)
    }

    /// Plus petite zone qui contient les deux.
    fn hull(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    pub fn intersect(self, other: Self) -> Option<Self> {
        let both = Self {
            left: self.left.max(other.left),
            top: self.top.max(other.top),
            right: self.right.min(other.right),
            bottom: self.bottom.min(other.bottom),
        };
        (both.left < both.right && both.top < both.bottom).then_some(both)
    }
}

/// Zone balayée par chaque fenêtre entre ses places successives.
pub fn paths(seen: &[(isize, Area)]) -> Vec<Area> {
    let mut paths: Vec<(isize, Area)> = Vec::new();
    for &(window, area) in seen {
        match paths.iter_mut().find(|(known, _)| *known == window) {
            Some((_, path)) => *path = path.hull(area),
            None => paths.push((window, area)),
        }
    }
    paths.into_iter().map(|(_, path)| path).collect()
}

/// Fond connu d'une zone de l'écran : un pixel BGRA par point, `None` s'il n'a encore
/// jamais été vu.
pub struct Background {
    area: Area,
    pixels: Vec<Option<[u8; 4]>>,
}

impl Background {
    pub fn new(area: Area) -> Self {
        Self {
            area,
            pixels: vec![None; area.width() * area.height()],
        }
    }

    /// Suit le widget : ce qui est déjà connu reste à sa place sur l'écran.
    pub fn move_to(&mut self, area: Area) {
        if area == self.area {
            return;
        }
        let mut moved = Self::new(area);
        if let Some(common) = area.intersect(self.area) {
            for y in common.top..common.bottom {
                let from = self.index(common.left, y);
                let to = moved.index(common.left, y);
                let n = common.width();
                moved.pixels[to..to + n].copy_from_slice(&self.pixels[from..from + n]);
            }
        }
        *self = moved;
    }

    /// Retient `screen`, copie BGRA de la zone, sauf sous les fenêtres `covers`.
    pub fn learn(&mut self, screen: &[u8], covers: &[Area]) {
        let mut hidden = vec![false; self.pixels.len()];
        for cover in covers.iter().filter_map(|c| c.intersect(self.area)) {
            for y in cover.top..cover.bottom {
                let start = self.index(cover.left, y);
                hidden[start..start + cover.width()].fill(true);
            }
        }
        let (seen, _) = screen.as_chunks::<4>();
        for ((known, pixel), hidden) in self.pixels.iter_mut().zip(seen).zip(hidden) {
            if !hidden {
                *known = Some(*pixel);
            }
        }
    }

    /// Image BGRA complète, les trous bouchés ; `None` si rien n'a encore été vu.
    pub fn image(&self) -> Option<Vec<u8>> {
        let width = self.area.width();
        if width == 0 {
            return None;
        }
        let rows: Vec<Option<Vec<[u8; 4]>>> = self.pixels.chunks(width).map(fill).collect();
        let rows = fill(&rows)?;
        Some(rows.into_iter().flatten().flatten().collect())
    }

    fn index(&self, x: i32, y: i32) -> usize {
        (y - self.area.top) as usize * self.area.width() + (x - self.area.left) as usize
    }
}

/// Remplace chaque trou par la valeur connue la plus proche ; `None` s'il n'y en a aucune.
fn fill<T: Clone>(line: &[Option<T>]) -> Option<Vec<T>> {
    let mut before = None;
    let mut after = line.iter().position(Option::is_some)?;
    let mut filled = Vec::with_capacity(line.len());
    for i in 0..line.len() {
        if line[i].is_some() {
            before = Some(i);
        }
        if after < i {
            after = (i..line.len())
                .find(|&k| line[k].is_some())
                .unwrap_or(usize::MAX);
        }
        let nearest = match before {
            Some(b) if i - b <= after.saturating_sub(i) => b,
            _ => after,
        };
        filled.push(line[nearest].clone()?);
    }
    Some(filled)
}

#[cfg(test)]
mod tests {
    use super::*;

    const RED: [u8; 4] = [0, 0, 255, 255];
    const BLUE: [u8; 4] = [255, 0, 0, 255];

    fn area(left: i32, top: i32, right: i32, bottom: i32) -> Area {
        Area {
            left,
            top,
            right,
            bottom,
        }
    }

    fn plain(area: Area, color: [u8; 4]) -> Vec<u8> {
        color.repeat(area.width() * area.height())
    }

    #[test]
    fn a_window_in_front_never_shows() {
        let widget = area(100, 100, 120, 110);
        let mut background = Background::new(widget);
        background.learn(&plain(widget, BLUE), &[]);
        let window = area(110, 0, 300, 300);
        let mut screen = plain(widget, BLUE);
        for (i, pixel) in screen.chunks_mut(4).enumerate() {
            if i % 20 >= 10 {
                pixel.copy_from_slice(&RED);
            }
        }
        background.learn(&screen, &[window]);
        assert_eq!(background.image().unwrap(), plain(widget, BLUE));
    }

    #[test]
    fn unseen_background_takes_the_nearest_color() {
        let widget = area(0, 0, 6, 4);
        let mut background = Background::new(widget);
        let mut screen = plain(widget, RED);
        for y in 0..4 {
            screen[y * 24..y * 24 + 4].copy_from_slice(&BLUE);
        }
        // Seules la première et la dernière colonne des deux premières lignes sont vues.
        background.learn(&screen, &[area(1, 0, 5, 4), area(0, 2, 6, 4)]);
        let row = [BLUE, BLUE, BLUE, RED, RED, RED].concat();
        assert_eq!(background.image().unwrap(), row.repeat(4));
    }

    #[test]
    fn a_moving_window_covers_its_whole_path() {
        let (a, b, other) = (area(0, 0, 10, 10), area(40, 5, 50, 15), area(7, 7, 9, 9));
        assert_eq!(
            paths(&[(1, a), (2, other), (1, b)]),
            [area(0, 0, 50, 15), other]
        );
    }

    #[test]
    fn nothing_seen_gives_no_image() {
        let widget = area(0, 0, 4, 4);
        let mut background = Background::new(widget);
        background.learn(&plain(widget, RED), &[widget.grow(5)]);
        assert!(background.image().is_none());
    }

    #[test]
    fn uncovered_background_is_refreshed() {
        let widget = area(-10, -10, 0, 0);
        let mut background = Background::new(widget);
        background.learn(&plain(widget, BLUE), &[]);
        background.learn(&plain(widget, RED), &[]);
        assert_eq!(background.image().unwrap(), plain(widget, RED));
    }

    #[test]
    fn moving_keeps_what_is_known_in_place_on_screen() {
        let mut background = Background::new(area(0, 0, 4, 1));
        background.learn(&[BLUE, BLUE, RED, RED].concat(), &[]);
        background.move_to(area(1, 0, 5, 1));
        assert_eq!(background.pixels, [Some(BLUE), Some(RED), Some(RED), None]);
    }
}
