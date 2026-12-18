//! Smoothed camera with two modes:
//!
//! * **Reading**: orbits the book. Pan, cursor-anchored zoom, and right-drag to orbit
//!   (walk around the desk, tilt down to the page or up towards the window).
//! * **Look around**: sit in the chair and turn your head. The eye stays at the reader's
//!   head and right-drag (or the arrow keys in that mode) turns the view, so the whole
//!   room, window and weather can be seen.
//!
//! The eye and look-at point are smoothed independently, so switching modes glides.

use glam::{Mat4, Vec2, Vec3, Vec4Swizzles};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CameraMode {
    Reading,
    LookAround,
}

#[derive(Debug, Clone)]
pub struct Camera {
    mode: CameraMode,
    // Reading-mode goal.
    target: Vec3,
    distance: f32,
    /// Rotation around the vertical axis (0 = sitting in front of the book).
    yaw: f32,
    /// Tilt away from straight down (0 = top-down, π/2 = level with the desk).
    pitch: f32,
    // Look-around goal.
    head: Vec3,
    look_yaw: f32,
    /// Elevation of the gaze (0 = level, negative = down).
    look_pitch: f32,
    // Smoothed state.
    eye: Vec3,
    focus: Vec3,
    pub fov_y: f32,
    viewport: Vec2,
    pub min_distance: f32,
    pub max_distance: f32,
    home_distance: f32,
    bounds: Option<(Vec3, Vec3)>,
}

const HOME_PITCH: f32 = 0.30;
/// Vertical field of view (degrees): narrow for reading, natural for looking around.
const READ_FOV: f32 = 35.0;
const LOOK_FOV: f32 = 55.0;

impl Camera {
    pub fn new(viewport: Vec2) -> Self {
        let mut c = Self {
            mode: CameraMode::Reading,
            target: Vec3::ZERO,
            distance: 2.6,
            yaw: 0.0,
            pitch: HOME_PITCH,
            head: Vec3::new(0.0, -2.9, 2.25),
            look_yaw: 0.0,
            look_pitch: -0.25,
            eye: Vec3::ZERO,
            focus: Vec3::ZERO,
            fov_y: READ_FOV.to_radians(),
            viewport,
            min_distance: 0.25,
            max_distance: 9.0,
            home_distance: 2.6,
            bounds: None,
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

    pub fn mode(&self) -> CameraMode {
        self.mode
    }

    /// Keep the eye inside this box (the room's inner walls), with a small margin.
    pub fn set_bounds(&mut self, min: Vec3, max: Vec3) {
        self.bounds = Some((min + Vec3::splat(0.25), max - Vec3::splat(0.25)));
    }

    /// The reader's seated eye position for look-around mode.
    pub fn set_head(&mut self, head: Vec3) {
        self.head = head;
    }

    pub fn set_mode(&mut self, mode: CameraMode) {
        if mode == CameraMode::LookAround && self.mode != mode {
            // Sit back facing the same way as the reading view, looking over the desk
            // towards the window.
            self.look_yaw = self.yaw;
            self.look_pitch = -0.22;
            self.fov_y = LOOK_FOV.to_radians();
        } else if mode == CameraMode::Reading {
            self.fov_y = READ_FOV.to_radians();
        }
        self.mode = mode;
    }

    pub fn toggle_look_around(&mut self) {
        self.set_mode(match self.mode {
            CameraMode::Reading => CameraMode::LookAround,
            CameraMode::LookAround => CameraMode::Reading,
        });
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

    /// Back to the framed reading view (animated).
    pub fn reset(&mut self) {
        self.mode = CameraMode::Reading;
        self.fov_y = READ_FOV.to_radians();
        self.target = Vec3::ZERO;
        self.distance = self.home_distance;
        self.yaw = 0.0;
        self.pitch = HOME_PITCH;
    }

    fn goal(&self) -> (Vec3, Vec3) {
        match self.mode {
            CameraMode::Reading => {
                let (sy, cy) = self.yaw.sin_cos();
                let (sp, cp) = self.pitch.sin_cos();
                let offset = Vec3::new(sy * sp, -cy * sp, cp) * self.distance;
                (self.target + offset, self.target)
            }
            CameraMode::LookAround => {
                let (sy, cy) = self.look_yaw.sin_cos();
                let (sp, cp) = self.look_pitch.sin_cos();
                let dir = Vec3::new(sy * cp, cy * cp, sp);
                (self.head, self.head + dir)
            }
        }
    }

    fn clamp_eye(&self, eye: Vec3) -> Vec3 {
        match self.bounds {
            Some((min, max)) => eye.clamp(min, max),
            None => eye,
        }
    }

    /// Jump to the goal immediately (no smoothing).
    pub fn snap(&mut self) {
        let (eye, focus) = self.goal();
        self.eye = self.clamp_eye(eye);
        self.focus = focus;
    }

    pub fn is_settled(&self) -> bool {
        let (eye, focus) = self.goal();
        self.eye.distance(self.clamp_eye(eye)) < 1e-4 && self.focus.distance(focus) < 1e-4
    }

    pub fn update(&mut self, dt: f32) {
        let k = 1.0 - (-dt * 10.0).exp();
        let (eye, focus) = self.goal();
        self.eye = self.eye.lerp(self.clamp_eye(eye), k);
        self.focus = self.focus.lerp(focus, k);
    }

    pub fn eye(&self) -> Vec3 {
        self.eye
    }

    pub fn view(&self) -> Mat4 {
        let f = (self.focus - self.eye).normalize_or(-Vec3::Z);
        // Z is up, except when looking (almost) straight down, where the orbit's "forward"
        // direction keeps the book upright on screen.
        let up = if f.z.abs() > 0.995 {
            Vec3::new(-self.yaw.sin(), self.yaw.cos(), 0.0)
        } else {
            Vec3::Z
        };
        glam::camera::rh::view::look_at_mat4(self.eye, self.focus, up)
    }

    pub fn proj(&self) -> Mat4 {
        let aspect = self.viewport.x / self.viewport.y;
        // wgpu clip space: right-handed, Y-up, depth in [0, 1] (the "directx" convention).
        glam::camera::rh::proj::directx::perspective(self.fov_y, aspect, 0.02, 80.0)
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

    /// Pan by a pixel delta (content follows the cursor). Reading mode only.
    pub fn pan_pixels(&mut self, delta: Vec2) {
        if self.mode != CameraMode::Reading {
            return;
        }
        let world_per_px = 2.0 * self.distance * (self.fov_y * 0.5).tan() / self.viewport.y;
        let d = Vec2::new(-delta.x, delta.y) * world_per_px;
        let (sy, cy) = self.yaw.sin_cos();
        let right = Vec3::new(cy, sy, 0.0);
        let forward = Vec3::new(-sy, cy, 0.0);
        self.target += right * d.x + forward * (d.y / self.pitch.cos().max(0.3));
        self.target = self
            .target
            .clamp(Vec3::new(-3.0, -2.0, 0.0), Vec3::new(3.0, 1.5, 0.0));
    }

    /// Right-drag: orbit the book (reading) or turn the head (look around).
    pub fn rotate_pixels(&mut self, delta: Vec2) {
        match self.mode {
            CameraMode::Reading => {
                self.yaw -= delta.x * 0.005;
                self.pitch = (self.pitch + delta.y * 0.004).clamp(0.0, 1.45);
            }
            CameraMode::LookAround => {
                self.look_yaw -= delta.x * 0.004;
                self.look_pitch = (self.look_pitch - delta.y * 0.004).clamp(-1.3, 1.2);
            }
        }
    }

    /// Look-around gaze: `yaw` 0 faces the window (+Y), `pitch` 0 is level.
    pub fn set_look(&mut self, yaw: f32, pitch: f32) {
        self.look_yaw = yaw;
        self.look_pitch = pitch.clamp(-1.3, 1.2);
    }

    /// Turn the head by an angle (keyboard look-around).
    pub fn turn(&mut self, yaw: f32, pitch: f32) {
        self.look_yaw += yaw;
        self.look_pitch = (self.look_pitch + pitch).clamp(-1.3, 1.2);
    }

    /// Multiply the distance by `factor` (<1 zooms in), keeping the point under `cursor`
    /// fixed. In look-around mode this narrows / widens the field of view instead.
    pub fn zoom_at(&mut self, factor: f32, cursor: Vec2) {
        if self.mode == CameraMode::LookAround {
            self.fov_y = (self.fov_y * factor).clamp(15f32.to_radians(), 75f32.to_radians());
            return;
        }
        let new_dist = (self.distance * factor).clamp(self.min_distance, self.max_distance);
        let real = new_dist / self.distance;
        if let Some(p) = self.pick_plane(cursor, 0.0) {
            let anchor = p.extend(0.0);
            self.target = anchor + (self.target - anchor) * real;
            self.target.z = 0.0;
        }
        self.distance = new_dist;
    }

    /// How many pixels tall a page of height `page_h` currently appears (used to pick
    /// the PDF render resolution).
    pub fn page_height_px(&self, page_h: f32) -> f32 {
        let dist = self.eye.distance(Vec3::ZERO).max(0.05);
        page_h / (2.0 * dist * (self.fov_y * 0.5).tan()) * self.viewport.y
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

    #[test]
    fn orbit_keeps_book_centred_and_eye_in_bounds() {
        let mut c = Camera::new(Vec2::new(1000.0, 800.0));
        c.set_bounds(Vec3::new(-6.0, -11.0, -3.0), Vec3::new(8.0, 1.3, 7.0));
        c.rotate_pixels(Vec2::new(400.0, 200.0));
        c.zoom_at(3.0, Vec2::new(500.0, 400.0));
        c.snap();
        assert!(c.eye().y <= 1.05 && c.eye().z <= 6.75);
        let p = c.pick_plane(Vec2::new(500.0, 400.0), 0.0).unwrap();
        assert!(p.length() < 0.05, "{p}");
    }

    #[test]
    fn look_around_turns_the_view_from_the_head() {
        let mut c = Camera::new(Vec2::new(1000.0, 800.0));
        let head = Vec3::new(0.0, -2.9, 2.2);
        c.set_head(head);
        c.set_mode(CameraMode::LookAround);
        c.turn(std::f32::consts::PI, 1.0); // turn round and raise the gaze
        c.snap();
        assert!(c.eye().distance(head) < 1e-4);
        let (_, dir) = c.ray(Vec2::new(500.0, 400.0));
        assert!(dir.y < -0.5, "looking back into the room: {dir}");
    }
}
