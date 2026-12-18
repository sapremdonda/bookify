//! Smoothed orbit-style camera looking down at the book (pan + zoom, gentle tilt).

use glam::{Mat4, Vec2, Vec3, Vec4Swizzles};

#[derive(Debug, Clone)]
pub struct Camera {
    /// Point on the book plane the camera looks at.
    target: Vec3,
    distance: f32,
    goal_target: Vec3,
    goal_distance: f32,
    /// Tilt away from straight-down, radians (camera sits towards −Y, "in front of" the book).
    pub pitch: f32,
    pub fov_y: f32,
    viewport: Vec2,
    pub min_distance: f32,
    pub max_distance: f32,
    home_distance: f32,
}

impl Camera {
    pub fn new(viewport: Vec2) -> Self {
        let mut c = Self {
            target: Vec3::ZERO,
            distance: 2.6,
            goal_target: Vec3::ZERO,
            goal_distance: 2.6,
            pitch: 0.30,
            fov_y: 35f32.to_radians(),
            viewport,
            min_distance: 0.25,
            max_distance: 8.0,
            home_distance: 2.6,
        };
        c.snap();
        c
    }

    pub fn set_viewport(&mut self, size: Vec2) {
        self.viewport = size.max(Vec2::ONE);
    }

    pub fn viewport(&self) -> Vec2 {
        self.viewport
    }

    /// Frame an open book of half-extents `half` (x, y) so it fills the window.
    pub fn frame_book(&mut self, half: Vec2) {
        let aspect = self.viewport.x / self.viewport.y;
        let tan = (self.fov_y * 0.5).tan();
        let fit_h = half.y / tan;
        let fit_w = half.x / (tan * aspect);
        self.home_distance = (fit_h.max(fit_w) * 1.2).clamp(self.min_distance, self.max_distance);
        self.reset();
    }

    /// Return to the framed "home" view (animated).
    pub fn reset(&mut self) {
        self.goal_target = Vec3::ZERO;
        self.goal_distance = self.home_distance;
    }

    /// Jump to the goal immediately (no smoothing).
    pub fn snap(&mut self) {
        self.target = self.goal_target;
        self.distance = self.goal_distance;
    }

    pub fn is_settled(&self) -> bool {
        (self.target - self.goal_target).length() < 1e-4
            && (self.distance - self.goal_distance).abs() < 1e-4
    }

    pub fn update(&mut self, dt: f32) {
        let k = 1.0 - (-dt * 12.0).exp();
        self.target += (self.goal_target - self.target) * k;
        // Interpolate zoom in log space so zooming feels uniform.
        let ld = self.distance.ln() + (self.goal_distance.ln() - self.distance.ln()) * k;
        self.distance = ld.exp();
    }

    pub fn eye(&self) -> Vec3 {
        self.target + Vec3::new(0.0, -self.pitch.sin(), self.pitch.cos()) * self.distance
    }

    pub fn view(&self) -> Mat4 {
        glam::camera::rh::view::look_at_mat4(self.eye(), self.target, Vec3::Y)
    }

    pub fn proj(&self) -> Mat4 {
        let aspect = self.viewport.x / self.viewport.y;
        // wgpu clip space: right-handed, Y-up, depth in [0, 1] (the "directx" convention).
        glam::camera::rh::proj::directx::perspective(self.fov_y, aspect, 0.02, 60.0)
    }

    pub fn view_proj(&self) -> Mat4 {
        self.proj() * self.view()
    }

    /// World-space ray through a window pixel.
    pub fn ray(&self, px: Vec2) -> (Vec3, Vec3) {
        let ndc = Vec2::new(
            px.x / self.viewport.x * 2.0 - 1.0,
            1.0 - px.y / self.viewport.y * 2.0,
        );
        let inv = self.view_proj().inverse();
        let near = inv * ndc.extend(0.0).extend(1.0);
        let far = inv * ndc.extend(1.0).extend(1.0);
        let (near, far) = (near.xyz() / near.w, far.xyz() / far.w);
        (near, (far - near).normalize())
    }

    /// Where a window pixel hits the plane `z = plane_z` (the book plane is z ≈ 0).
    pub fn pick_plane(&self, px: Vec2, plane_z: f32) -> Option<Vec2> {
        let (o, d) = self.ray(px);
        if d.z.abs() < 1e-6 {
            return None;
        }
        let t = (plane_z - o.z) / d.z;
        (t > 0.0).then(|| (o + d * t).truncate())
    }

    /// Pan by a pixel delta (content follows the cursor).
    pub fn pan_pixels(&mut self, delta: Vec2) {
        let world_per_px = 2.0 * self.goal_distance * (self.fov_y * 0.5).tan() / self.viewport.y;
        let d = Vec2::new(-delta.x, delta.y) * world_per_px;
        self.goal_target += Vec3::new(d.x, d.y / self.pitch.cos(), 0.0);
        self.goal_target = self.goal_target.clamp(Vec3::splat(-3.0), Vec3::splat(3.0));
    }

    /// Multiply the distance by `factor` (<1 zooms in), keeping the point under `cursor` fixed.
    pub fn zoom_at(&mut self, factor: f32, cursor: Vec2) {
        let new_dist = (self.goal_distance * factor).clamp(self.min_distance, self.max_distance);
        let real = new_dist / self.goal_distance;
        if let Some(p) = self.pick_plane(cursor, 0.0) {
            let anchor = p.extend(0.0);
            self.goal_target = anchor + (self.goal_target - anchor) * real;
        }
        self.goal_distance = new_dist;
    }

    /// How many pixels tall a page of height `page_h` currently appears (used to pick
    /// the PDF render resolution).
    pub fn page_height_px(&self, page_h: f32) -> f32 {
        page_h / (2.0 * self.distance * (self.fov_y * 0.5).tan()) * self.viewport.y
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn centre_pixel_hits_target() {
        let c = Camera::new(Vec2::new(1280.0, 800.0));
        let p = c.pick_plane(Vec2::new(640.0, 400.0), 0.0).unwrap();
        assert!(p.length() < 1e-3, "{p}");
    }

    #[test]
    fn zoom_keeps_cursor_point_fixed() {
        let mut c = Camera::new(Vec2::new(1000.0, 800.0));
        let cursor = Vec2::new(800.0, 300.0);
        let before = c.pick_plane(cursor, 0.0).unwrap();
        c.zoom_at(0.5, cursor);
        c.snap();
        let after = c.pick_plane(cursor, 0.0).unwrap();
        assert!(before.distance(after) < 1e-3, "{before} vs {after}");
    }
}
