//! Display preferences (graphics quality, liquid glass, accessibility) and the window's
//! last size/position, persisted in the library's settings table.

use book_state::Library;
use render_3d::{GlassMode, QualityLevel, QualitySetting};

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Prefs {
    pub quality: QualitySetting,
    /// 0 Off, 1 Auto (follows quality), 2 Always full.
    pub glass: usize,
    pub ui_scale: f32,
    pub high_contrast: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Self {
            quality: QualitySetting::Auto,
            glass: 1,
            ui_scale: 1.0,
            high_contrast: false,
        }
    }
}

impl Prefs {
    pub fn load(lib: &Library) -> Self {
        let d = Self::default();
        let get = |k: &str| lib.setting(k).ok().flatten();
        Self {
            quality: get("gfx.quality").map_or(d.quality, |v| QualitySetting::from_key(&v)),
            glass: get("ui.glass")
                .and_then(|v| v.parse().ok())
                .filter(|v| *v <= 2)
                .unwrap_or(d.glass),
            ui_scale: get("ui.scale")
                .and_then(|v| v.parse().ok())
                .map_or(d.ui_scale, |v: f32| v.clamp(0.8, 2.0)),
            high_contrast: get("ui.contrast").is_some_and(|v| v == "1"),
        }
    }

    pub fn save(&self, lib: &Library) {
        let pairs = [
            ("gfx.quality", self.quality.key().to_string()),
            ("ui.glass", self.glass.to_string()),
            ("ui.scale", format!("{:.2}", self.ui_scale)),
            (
                "ui.contrast",
                if self.high_contrast { "1" } else { "0" }.to_string(),
            ),
        ];
        for (k, v) in pairs {
            if let Err(e) = lib.set_setting(k, &v) {
                log::warn!("saving {k} failed: {e}");
            }
        }
    }

    /// The glass actually drawn for a quality level.
    pub fn glass_mode(&self, level: QualityLevel) -> GlassMode {
        if self.high_contrast {
            return GlassMode::Off;
        }
        match (self.glass, level) {
            (0, _) => GlassMode::Off,
            (2, _) => GlassMode::Liquid,
            (_, QualityLevel::Low) => GlassMode::Tint,
            (_, QualityLevel::Medium) => GlassMode::Blur,
            (_, QualityLevel::High) => GlassMode::Liquid,
        }
    }

    /// Index for the HUD's quality buttons (0 Auto, 1 Low, 2 Medium, 3 High).
    pub fn quality_index(&self) -> usize {
        match self.quality {
            QualitySetting::Auto => 0,
            QualitySetting::Fixed(l) => {
                1 + QualityLevel::ALL.iter().position(|x| *x == l).unwrap_or(1)
            }
        }
    }

    pub fn set_quality_index(&mut self, i: usize) {
        self.quality = match i {
            1..=3 => QualitySetting::Fixed(QualityLevel::ALL[i - 1]),
            _ => QualitySetting::Auto,
        };
    }
}

/// A monitor's position and size, in physical pixels.
pub type MonitorRect = ((i32, i32), (u32, u32));

/// Last window placement, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowPlacement {
    pub x: i32,
    pub y: i32,
    pub width: u32,
    pub height: u32,
    pub maximized: bool,
}

impl WindowPlacement {
    pub fn load(lib: &Library) -> Option<Self> {
        let v = lib.setting("window.placement").ok().flatten()?;
        let p: Vec<&str> = v.split(',').collect();
        if p.len() != 5 {
            return None;
        }
        Some(Self {
            x: p[0].parse().ok()?,
            y: p[1].parse().ok()?,
            width: p[2].parse().ok()?,
            height: p[3].parse().ok()?,
            maximized: p[4] == "1",
        })
    }

    pub fn save(&self, lib: &Library) {
        let v = format!(
            "{},{},{},{},{}",
            self.x,
            self.y,
            self.width,
            self.height,
            if self.maximized { 1 } else { 0 }
        );
        let _ = lib.set_setting("window.placement", &v);
    }

    /// Whether at least half of the window would be on one of the given monitors
    /// (position, size) — otherwise (monitor unplugged, resolution changed) ignore it.
    pub fn fits_on(&self, monitors: &[MonitorRect]) -> bool {
        let (x0, y0, x1, y1) = (
            self.x,
            self.y,
            self.x + self.width as i32,
            self.y + self.height as i32,
        );
        let area = (self.width as i64 * self.height as i64).max(1);
        monitors.iter().any(|((mx, my), (mw, mh))| {
            let ix = (x1.min(mx + *mw as i32) - x0.max(*mx)).max(0) as i64;
            let iy = (y1.min(my + *mh as i32) - y0.max(*my)).max(0) as i64;
            ix * iy * 2 >= area
                && self.width >= 320
                && self.height >= 240
                && self.width <= *mw
                && self.height <= *mh
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefs_roundtrip_and_glass_mapping() {
        let lib = Library::open_in_memory().unwrap();
        assert_eq!(Prefs::load(&lib), Prefs::default());
        let mut p = Prefs::default();
        p.set_quality_index(1);
        p.glass = 2;
        p.ui_scale = 1.5;
        p.save(&lib);
        let q = Prefs::load(&lib);
        assert_eq!(q, p);
        assert_eq!(q.quality_index(), 1);
        assert_eq!(q.glass_mode(QualityLevel::Low), GlassMode::Liquid);
        let auto = Prefs::default();
        assert_eq!(auto.glass_mode(QualityLevel::Low), GlassMode::Tint);
        assert_eq!(auto.glass_mode(QualityLevel::High), GlassMode::Liquid);
        assert_eq!(
            Prefs {
                high_contrast: true,
                ..auto
            }
            .glass_mode(QualityLevel::High),
            GlassMode::Off
        );
    }

    #[test]
    fn placement_roundtrip_and_fit() {
        let lib = Library::open_in_memory().unwrap();
        let p = WindowPlacement {
            x: 100,
            y: 50,
            width: 1200,
            height: 800,
            maximized: false,
        };
        p.save(&lib);
        assert_eq!(WindowPlacement::load(&lib), Some(p));
        let monitor = [((0, 0), (1920, 1080))];
        assert!(p.fits_on(&monitor));
        // Monitor it was on is gone / now smaller.
        assert!(!WindowPlacement { x: 2500, ..p }.fits_on(&monitor));
        assert!(!p.fits_on(&[((0, 0), (1024, 768))]));
    }
}
