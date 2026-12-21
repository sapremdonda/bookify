//! Graphics quality: what each level costs and an automatic governor that steps down on
//! slow machines.
//!
//! | Level  | MSAA | Render scale | Shader detail | Glass        | Frame cap |
//! |--------|------|--------------|---------------|--------------|-----------|
//! | Low    | off  | 75 %         | basic         | tinted, no blur | 30 fps |
//! | Medium | 4×   | 100 %        | normal        | blurred      | vsync     |
//! | High   | 4×   | 100 %        | full          | blurred + refraction | vsync |
//!
//! "Auto" picks a starting level from the GPU type (discrete → High, integrated →
//! Medium, software renderer → Low) and drops one level if frames stay slow. It never
//! steps up on its own: with vsync on, spare headroom can't be measured, so climbing
//! would oscillate.

use std::time::Duration;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Default)]
pub enum QualityLevel {
    Low,
    #[default]
    Medium,
    High,
}

impl QualityLevel {
    pub const ALL: [QualityLevel; 3] = [Self::Low, Self::Medium, Self::High];

    pub fn label(self) -> &'static str {
        match self {
            Self::Low => "Low",
            Self::Medium => "Medium",
            Self::High => "High",
        }
    }

    pub fn lower(self) -> Option<Self> {
        match self {
            Self::High => Some(Self::Medium),
            Self::Medium => Some(Self::Low),
            Self::Low => None,
        }
    }

    pub fn msaa(self) -> u32 {
        if self == Self::Low {
            1
        } else {
            4
        }
    }

    /// Fraction of the window resolution the 3D scene renders at.
    pub fn render_scale(self) -> f32 {
        if self == Self::Low {
            0.75
        } else {
            1.0
        }
    }

    /// 0 basic, 1 normal, 2 full: controls the shader's noise octaves, rain/snow layers,
    /// paper fibre and raindrops on the glass.
    pub fn shader_detail(self) -> f32 {
        match self {
            Self::Low => 0.0,
            Self::Medium => 1.0,
            Self::High => 2.0,
        }
    }

    /// Minimum time between frames while animating (`None` = as fast as vsync allows).
    pub fn frame_interval(self) -> Option<Duration> {
        (self == Self::Low).then(|| Duration::from_micros(33_333))
    }
}

/// The user's choice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum QualitySetting {
    #[default]
    Auto,
    Fixed(QualityLevel),
}

impl QualitySetting {
    pub fn key(self) -> &'static str {
        match self {
            Self::Auto => "auto",
            Self::Fixed(QualityLevel::Low) => "low",
            Self::Fixed(QualityLevel::Medium) => "medium",
            Self::Fixed(QualityLevel::High) => "high",
        }
    }

    pub fn from_key(s: &str) -> Self {
        match s {
            "low" => Self::Fixed(QualityLevel::Low),
            "medium" => Self::Fixed(QualityLevel::Medium),
            "high" => Self::Fixed(QualityLevel::High),
            _ => Self::Auto,
        }
    }
}

/// The GPU class, for picking Auto's starting level.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum GpuClass {
    Discrete,
    Integrated,
    Software,
    Unknown,
}

impl GpuClass {
    pub fn starting_level(self) -> QualityLevel {
        match self {
            Self::Discrete => QualityLevel::High,
            Self::Integrated | Self::Unknown => QualityLevel::Medium,
            Self::Software => QualityLevel::Low,
        }
    }
}

/// Picks the effective level and steps down when frames are consistently slow.
#[derive(Debug, Clone)]
pub struct QualityGovernor {
    setting: QualitySetting,
    auto_level: QualityLevel,
    /// Exponential average of frame time while animating, seconds.
    avg: f32,
    slow_for: f32,
}

impl QualityGovernor {
    /// Frames slower than this (on average) count as "slow" (≈ 33 fps).
    const SLOW: f32 = 0.030;
    /// How long frames must stay slow before stepping down.
    const PATIENCE: f32 = 3.0;

    pub fn new(setting: QualitySetting, gpu: GpuClass) -> Self {
        Self {
            setting,
            auto_level: gpu.starting_level(),
            avg: 1.0 / 60.0,
            slow_for: 0.0,
        }
    }

    pub fn setting(&self) -> QualitySetting {
        self.setting
    }

    pub fn set_setting(&mut self, s: QualitySetting) {
        self.setting = s;
        self.slow_for = 0.0;
    }

    pub fn level(&self) -> QualityLevel {
        match self.setting {
            QualitySetting::Auto => self.auto_level,
            QualitySetting::Fixed(l) => l,
        }
    }

    /// Feed the time between two consecutive frames rendered back-to-back (i.e. while
    /// something animates; idle gaps must not be passed in). Returns `Some(level)` when
    /// Auto just stepped down.
    pub fn record_frame(&mut self, dt: f32) -> Option<QualityLevel> {
        self.avg += (dt.min(0.25) - self.avg) * 0.05;
        if self.setting != QualitySetting::Auto {
            return None;
        }
        // At Low the 30 fps cap makes frames "slow" on purpose; nothing lower to go to.
        if self.avg > Self::SLOW && self.auto_level != QualityLevel::Low {
            self.slow_for += dt;
            if self.slow_for > Self::PATIENCE {
                self.slow_for = 0.0;
                self.avg = 1.0 / 60.0;
                self.auto_level = self.auto_level.lower()?;
                return Some(self.auto_level);
            }
        } else {
            self.slow_for = (self.slow_for - dt).max(0.0);
        }
        None
    }

    pub fn average_frame_ms(&self) -> f32 {
        self.avg * 1000.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn auto_starts_from_gpu_class_and_steps_down_when_slow() {
        let mut g = QualityGovernor::new(QualitySetting::Auto, GpuClass::Discrete);
        assert_eq!(g.level(), QualityLevel::High);
        // Fast frames: stays.
        for _ in 0..600 {
            assert_eq!(g.record_frame(1.0 / 60.0), None);
        }
        // Consistently slow: steps down once after a few seconds, then again.
        let mut drops = Vec::new();
        for _ in 0..600 {
            drops.extend(g.record_frame(0.05));
        }
        assert_eq!(drops, vec![QualityLevel::Medium, QualityLevel::Low]);
        assert_eq!(g.level(), QualityLevel::Low);
    }

    #[test]
    fn fixed_levels_are_never_changed() {
        let mut g = QualityGovernor::new(
            QualitySetting::Fixed(QualityLevel::High),
            GpuClass::Software,
        );
        for _ in 0..1000 {
            assert_eq!(g.record_frame(0.2), None);
        }
        assert_eq!(g.level(), QualityLevel::High);
    }

    #[test]
    fn brief_hitches_do_not_downgrade() {
        let mut g = QualityGovernor::new(QualitySetting::Auto, GpuClass::Integrated);
        for i in 0..2000 {
            let dt = if i % 100 == 0 { 0.3 } else { 1.0 / 60.0 };
            assert_eq!(g.record_frame(dt), None);
        }
    }

    #[test]
    fn keys_roundtrip() {
        for s in [
            QualitySetting::Auto,
            QualitySetting::Fixed(QualityLevel::Low),
            QualitySetting::Fixed(QualityLevel::High),
        ] {
            assert_eq!(QualitySetting::from_key(s.key()), s);
        }
    }
}
