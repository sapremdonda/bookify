//! The book as an object on the desk: the cover that lifts open, its colour, ribbon
//! bookmarks, how worn it looks, and recent books standing on the shelf.

use std::f32::consts::PI;

use glam::Vec3;
use pdf_loader::PageImage;
use render_3d::{Ribbon, RibbonPlace, ShelfBook};

/// The front cover's swing. `angle` is π when shut, 0 when lying open.
#[derive(Debug, Clone, Copy)]
pub struct Cover {
    pub angle: f32,
    pub target: f32,
    /// Being lifted by hand: the angle follows the pointer.
    pub dragging: bool,
    /// Page to go to once the cover is open (where the reader left off).
    pub resume: Option<u32>,
}

impl Cover {
    pub fn closed(resume: u32) -> Self {
        Self {
            angle: PI,
            target: PI,
            dragging: false,
            resume: Some(resume),
        }
    }

    /// Fully open and resting.
    pub fn is_open(&self) -> bool {
        self.angle <= 1e-3 && self.target <= 1e-3 && !self.dragging
    }

    pub fn open(&mut self) {
        self.target = 0.0;
        self.dragging = false;
    }

    pub fn close(&mut self, resume: u32) {
        self.target = PI;
        self.resume = Some(resume);
    }

    /// Animate towards the target. Returns true while moving.
    pub fn update(&mut self, dt: f32) -> bool {
        if self.dragging {
            return true;
        }
        let d = self.target - self.angle;
        if d.abs() < 1e-3 {
            self.angle = self.target;
            return false;
        }
        // Ease out, but never crawl at the end.
        let step = (d * (1.0 - (-dt * 6.0).exp()))
            .abs()
            .max(dt * 0.6)
            .min(d.abs());
        self.angle += step * d.signum();
        true
    }

    /// Follow the pointer while dragging: `x` is the book-plane x of the pointer,
    /// `reach` the cover's half width.
    pub fn drag_to(&mut self, x: f32, reach: f32) {
        self.dragging = true;
        // The cover's free edge is at x = −reach·cos(angle): x = +reach is shut (π),
        // x = −reach lies open (0).
        let t = (x / reach.max(1e-3)).clamp(-1.0, 1.0);
        self.angle = (-t).acos();
    }

    /// Let go: finish opening if it was lifted far enough, else fall shut.
    pub fn release(&mut self) {
        self.dragging = false;
        self.target = if self.angle < PI * 0.8 { 0.0 } else { PI };
    }
}

/// Cover cloth colour from the first page's picture: a deepened version of its main
/// colour, or (for plain white title pages) a classic cloth colour chosen by title.
pub fn cover_color(img: &PageImage, title: &str) -> Vec3 {
    let level = img.mips.len().saturating_sub(4).min(img.mips.len() - 1);
    let (w, h) = img.mip_size(level);
    let px = &img.mips[level];
    let lin = |v: u8| (v as f32 / 255.0).powf(2.2);
    let mut sum = Vec3::ZERO;
    let mut sat_sum = 0.0;
    let mut n = 0.0;
    for p in px.chunks_exact(4).take((w * h) as usize) {
        let c = Vec3::new(lin(p[0]), lin(p[1]), lin(p[2]));
        let sat = c.max_element() - c.min_element();
        // Colourful pixels count more, so a picture's colour wins over white margins.
        let weight = 0.05 + sat * 4.0;
        sum += c * weight;
        sat_sum += sat;
        n += weight;
    }
    let mean = if n > 0.0 { sum / n } else { Vec3::splat(1.0) };
    let colourful = sat_sum / ((w * h) as f32).max(1.0) > 0.06;
    if colourful {
        // Deepen into book-cloth range.
        let m = mean / mean.max_element().max(1e-3);
        return (m * 0.42).max(Vec3::splat(0.02));
    }
    classic_cloth(title)
}

/// A traditional bookcloth colour picked by title (stable for each book).
pub fn classic_cloth(title: &str) -> Vec3 {
    const CLOTHS: [[f32; 3]; 7] = [
        [0.32, 0.07, 0.06],  // oxblood
        [0.06, 0.12, 0.26],  // navy
        [0.08, 0.2, 0.11],   // bottle green
        [0.42, 0.28, 0.12],  // tan
        [0.2, 0.09, 0.2],    // plum
        [0.05, 0.05, 0.055], // black
        [0.5, 0.45, 0.36],   // linen
    ];
    let hash = title
        .bytes()
        .fold(2166136261u32, |h, b| (h ^ b as u32).wrapping_mul(16777619));
    Vec3::from(CLOTHS[(hash % CLOTHS.len() as u32) as usize])
}

pub fn to_rgb(c: Vec3) -> u32 {
    let s = |v: f32| (v.clamp(0.0, 1.0).powf(1.0 / 2.2) * 255.0).round() as u32;
    (s(c.x) << 16) | (s(c.y) << 8) | s(c.z)
}

pub fn from_rgb(rgb: u32) -> Vec3 {
    let l = |v: u32| (v as f32 / 255.0).powf(2.2);
    Vec3::new(l((rgb >> 16) & 255), l((rgb >> 8) & 255), l(rgb & 255))
}

/// How used a book looks, from the hours spent reading it.
pub fn wear(seconds_read: i64) -> f32 {
    let hours = seconds_read.max(0) as f32 / 3600.0;
    1.0 - (-hours / 12.0).exp()
}

const RIBBON_COLORS: [[f32; 3]; 3] = [[0.5, 0.04, 0.05], [0.05, 0.12, 0.38], [0.06, 0.26, 0.1]];

/// Up to three ribbons for the bookmarks nearest the open spread.
pub fn ribbons(
    bookmarks: &[(u32, String)],
    left: Option<u32>,
    right: Option<u32>,
    page_count: u32,
) -> Vec<Ribbon> {
    let here = left.or(right).unwrap_or(0) as i64;
    let mut marks: Vec<u32> = bookmarks.iter().map(|(p, _)| *p).collect();
    marks.sort_by_key(|p| ((*p as i64 - here).abs(), *p));
    marks.truncate(3);
    marks.sort_unstable();
    let total = page_count.max(1) as f32;
    marks
        .iter()
        .enumerate()
        .map(|(i, &p)| {
            let place = if Some(p) == left {
                RibbonPlace::OnLeft
            } else if Some(p) == right {
                RibbonPlace::OnRight
            } else if (p as i64) < here {
                // Deeper into the left block the further back the page is.
                let behind = here as f32;
                RibbonPlace::InLeft(1.0 - p as f32 / behind.max(1.0))
            } else {
                let ahead = (total - here as f32).max(1.0);
                RibbonPlace::InRight((p as f32 - here as f32) / ahead)
            };
            Ribbon {
                color: Vec3::from(RIBBON_COLORS[i % RIBBON_COLORS.len()]),
                place,
            }
        })
        .collect()
}

/// A recent book as a spine on the shelf.
pub fn shelf_book(title: &str, page_count: u32, cover_rgb: Option<u32>) -> ShelfBook {
    let hash = title
        .bytes()
        .fold(7u32, |h, b| h.wrapping_mul(31).wrapping_add(b as u32));
    ShelfBook {
        color: cover_rgb.map_or_else(|| classic_cloth(title), from_rgb),
        thickness: (page_count as f32 / 700.0).clamp(0.0, 1.0),
        height: (hash % 100) as f32 / 100.0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cover_opens_and_follows_the_hand() {
        let mut c = Cover::closed(12);
        assert!(!c.is_open());
        c.open();
        for _ in 0..200 {
            c.update(1.0 / 60.0);
        }
        assert!(c.is_open());
        c.drag_to(0.0, 1.0);
        assert!((c.angle - PI / 2.0).abs() < 1e-4);
        c.drag_to(1.0, 1.0);
        assert!((c.angle - PI).abs() < 1e-4);
        c.drag_to(-0.2, 1.0);
        c.release();
        assert_eq!(c.target, 0.0);
        c.drag_to(0.95, 1.0);
        c.release();
        assert_eq!(c.target, PI);
    }

    #[test]
    fn colours_round_trip_and_cloth_is_stable() {
        let c = Vec3::new(0.3, 0.1, 0.05);
        assert!((from_rgb(to_rgb(c)) - c).length() < 0.01);
        assert_eq!(classic_cloth("Moby Dick"), classic_cloth("Moby Dick"));
        assert!(wear(0) == 0.0 && wear(36_000) > 0.5 && wear(10_000_000) <= 1.0);
    }

    #[test]
    fn ribbons_sit_where_the_bookmarks_are() {
        let b = |p: u32| (p, String::new());
        let r = ribbons(&[b(4), b(40), b(5), b(90)], Some(4), Some(5), 100);
        let places: Vec<_> = r.iter().map(|r| r.place).collect();
        assert_eq!(places[0], RibbonPlace::OnLeft);
        assert_eq!(places[1], RibbonPlace::OnRight);
        assert!(matches!(places[2], RibbonPlace::InRight(d) if d > 0.3 && d < 0.5));
        let r = ribbons(&[b(1)], Some(50), Some(51), 100);
        assert!(matches!(r[0].place, RibbonPlace::InLeft(d) if d > 0.9));
    }
}
