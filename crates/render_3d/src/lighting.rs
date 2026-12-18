//! Lighting presets: "warm paper" daylight and a dim "night reading" lamp.

use glam::{Vec3, Vec4};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum LightingMode {
    #[default]
    WarmPaper,
    Night,
}

impl LightingMode {
    pub fn toggled(self) -> Self {
        match self {
            Self::WarmPaper => Self::Night,
            Self::Night => Self::WarmPaper,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::WarmPaper => "Warm paper",
            Self::Night => "Night",
        }
    }
}

/// Values fed straight into the shader's `Globals`. Interpolated when switching modes.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LightingParams {
    /// Direction *towards* the key light.
    pub light_dir: Vec3,
    pub light_intensity: f32,
    pub light_color: Vec3,
    pub specular: f32,
    pub ambient: Vec3,
    pub gutter_ao: f32,
    /// Multiplied into the page images (warm cream by day, darker amber at night).
    pub paper_tint: Vec3,
    /// 1 = untouched page contrast; < 1 flattens black text towards the paper colour.
    pub contrast: f32,
    /// Reading-lamp point light: position + intensity.
    pub lamp: Vec4,
    pub lamp_color: Vec3,
    pub lamp_range: f32,
    pub background: Vec3,
    pub desk_color: Vec3,
    pub cover_color: Vec3,
}

impl LightingParams {
    pub fn preset(mode: LightingMode) -> Self {
        match mode {
            LightingMode::WarmPaper => Self {
                light_dir: Vec3::new(-0.35, 0.45, 1.0).normalize(),
                light_intensity: 0.85,
                light_color: Vec3::new(1.0, 0.96, 0.88),
                specular: 0.06,
                ambient: Vec3::new(0.34, 0.33, 0.31),
                gutter_ao: 0.55,
                paper_tint: Vec3::new(1.0, 0.975, 0.92),
                contrast: 1.0,
                lamp: Vec4::new(0.0, 0.0, 2.0, 0.0),
                lamp_color: Vec3::new(1.0, 0.8, 0.55),
                lamp_range: 1.8,
                background: Vec3::new(0.16, 0.13, 0.11),
                desk_color: Vec3::new(0.30, 0.19, 0.11),
                cover_color: Vec3::new(0.32, 0.07, 0.06),
            },
            LightingMode::Night => Self {
                light_dir: Vec3::new(-0.2, 0.3, 1.0).normalize(),
                light_intensity: 0.12,
                light_color: Vec3::new(0.55, 0.6, 0.8),
                specular: 0.02,
                ambient: Vec3::new(0.07, 0.065, 0.07),
                gutter_ao: 0.7,
                paper_tint: Vec3::new(0.92, 0.80, 0.62),
                contrast: 0.82,
                // Warm lamp above the top-left of the book.
                lamp: Vec4::new(-0.55, 0.9, 1.3, 1.15),
                lamp_color: Vec3::new(1.0, 0.72, 0.42),
                lamp_range: 1.9,
                background: Vec3::new(0.015, 0.013, 0.012),
                desk_color: Vec3::new(0.16, 0.10, 0.06),
                cover_color: Vec3::new(0.22, 0.05, 0.05),
            },
        }
    }

    pub fn lerp(&self, b: &Self, t: f32) -> Self {
        let l3 = |x: Vec3, y: Vec3| x.lerp(y, t);
        let l1 = |x: f32, y: f32| x + (y - x) * t;
        Self {
            light_dir: l3(self.light_dir, b.light_dir).normalize(),
            light_intensity: l1(self.light_intensity, b.light_intensity),
            light_color: l3(self.light_color, b.light_color),
            specular: l1(self.specular, b.specular),
            ambient: l3(self.ambient, b.ambient),
            gutter_ao: l1(self.gutter_ao, b.gutter_ao),
            paper_tint: l3(self.paper_tint, b.paper_tint),
            contrast: l1(self.contrast, b.contrast),
            lamp: self.lamp.lerp(b.lamp, t),
            lamp_color: l3(self.lamp_color, b.lamp_color),
            lamp_range: l1(self.lamp_range, b.lamp_range),
            background: l3(self.background, b.background),
            desk_color: l3(self.desk_color, b.desk_color),
            cover_color: l3(self.cover_color, b.cover_color),
        }
    }
}

/// Smoothly blends between presets when the mode changes.
#[derive(Debug, Clone)]
pub struct LightingState {
    mode: LightingMode,
    current: LightingParams,
}

impl LightingState {
    pub fn new(mode: LightingMode) -> Self {
        Self {
            mode,
            current: LightingParams::preset(mode),
        }
    }

    pub fn mode(&self) -> LightingMode {
        self.mode
    }

    pub fn set_mode(&mut self, mode: LightingMode) {
        self.mode = mode;
    }

    pub fn params(&self) -> &LightingParams {
        &self.current
    }

    /// Returns `true` while still transitioning (caller keeps redrawing).
    pub fn update(&mut self, dt: f32) -> bool {
        let goal = LightingParams::preset(self.mode);
        let k = 1.0 - (-dt * 5.0).exp();
        self.current = self.current.lerp(&goal, k);
        (self.current.light_intensity - goal.light_intensity).abs() > 1e-3
            || (self.current.lamp.w - goal.lamp.w).abs() > 1e-3
            || self.current.background.distance(goal.background) > 1e-3
    }
}
