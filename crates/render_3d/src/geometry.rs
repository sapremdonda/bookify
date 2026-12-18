//! CPU-side book geometry: static page surfaces, page-block walls, cover boards, desk,
//! and the deformable turning page.
//!
//! World space: the book lies in the XY plane, **+Z points out of the page towards
//! the reader**, the spine runs along Y at `x = 0`, the right page spans `x ∈ [0, W]`
//! and the left page `x ∈ [-W, 0]`. A page is 1.0 unit tall; `W = aspect`.
//!
//! # Page-curl model
//!
//! A turning page is a grid of `(u, v)` samples, `u ∈ [0,1]` from the spine to the free
//! edge, `v ∈ [0,1]` bottom to top. Each row is bent independently by integrating a
//! *tangent-angle field* along its arc length `s = u·W`:
//!
//! ```text
//! φ(s, v) = clamp(θ + dir · κ(v) · (s / W)^p, 0, π)
//! P(s, v) = spine + ∫₀ˢ (cos φ, 0, sin φ) ds          (in the XZ plane, y fixed per row)
//! ```
//!
//! * `θ` rotates the whole sheet about the spine (0 = flat on the right, π = flat on
//!   the left),
//! * `κ(v)` is the curl: how much further the free edge has turned than the spine; it
//!   is larger on the row the reader grabbed, so a corner drag leads with the corner,
//! * `dir` is +1 when turning forward (right → left) and −1 backward, so the free edge
//!   always *leads* the motion,
//! * integrating angles (instead of moving vertices directly) keeps every row exactly
//!   page-width long — the paper never stretches, whatever θ and κ are.
//!
//! The clamp to `[0, π]` makes the leading edge settle flat on the destination side
//! before the rest of the sheet, which is how a real page lands.
//!
//! TODO(shader polish): rows are bent independently, so strong corner drags shear the
//! sheet slightly across Y. A cone/cylinder deformation around a diagonal axis (Hong et
//! al., "Turning Pages of 3D Electronic Books") fixes that; it can also move to a vertex
//! shader that reads `CurlParams` from a uniform once the look is final.

use std::f32::consts::PI;

use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};

#[repr(C)]
#[derive(Debug, Clone, Copy, Pod, Zeroable, PartialEq)]
pub struct Vertex {
    pub pos: [f32; 3],
    pub normal: [f32; 3],
    pub uv: [f32; 2],
    /// Linear RGB tint multiplied into the material colour (white for most things).
    pub color: [f32; 4],
}

impl Vertex {
    pub fn new(pos: Vec3, normal: Vec3, uv: Vec2) -> Self {
        Self::colored(pos, normal, uv, Vec3::ONE)
    }

    pub fn colored(pos: Vec3, normal: Vec3, uv: Vec2, color: Vec3) -> Self {
        Self {
            pos: pos.into(),
            normal: normal.into(),
            uv: uv.into(),
            color: color.extend(1.0).into(),
        }
    }
}

#[derive(Debug, Clone)]
pub struct Mesh {
    pub vertices: Vec<Vertex>,
    pub indices: Vec<u32>,
    /// Colour given to vertices added by `quad` / `cuboid` / `cylinder`.
    pub tint: Vec3,
}

impl Default for Mesh {
    fn default() -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            tint: Vec3::ONE,
        }
    }
}

impl Mesh {
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
        self.tint = Vec3::ONE;
    }

    /// Set the colour for subsequently added shapes.
    pub fn with_tint(&mut self, tint: Vec3) -> &mut Self {
        self.tint = tint;
        self
    }

    /// Open cylinder / cone frustum around the Z axis at `center` (z = bottom), from
    /// `r0` at the bottom to `r1` at height `h`; optional caps. Normals point outward.
    pub fn cylinder(&mut self, center: Vec3, r0: f32, r1: f32, h: f32, segments: u32, caps: bool) {
        let base = self.vertices.len() as u32;
        let slope = (r0 - r1) / h.max(1e-6);
        for i in 0..=segments {
            let a = i as f32 / segments as f32 * std::f32::consts::TAU;
            let (c, sn) = (a.cos(), a.sin());
            let n = Vec3::new(c, sn, slope).normalize();
            let u = i as f32 / segments as f32;
            self.vertices.push(Vertex::colored(
                center + Vec3::new(c * r0, sn * r0, 0.0),
                n,
                Vec2::new(u, 0.0),
                self.tint,
            ));
            self.vertices.push(Vertex::colored(
                center + Vec3::new(c * r1, sn * r1, h),
                n,
                Vec2::new(u, 1.0),
                self.tint,
            ));
        }
        for i in 0..segments {
            let (a, b) = (base + 2 * i, base + 2 * i + 2);
            self.indices
                .extend_from_slice(&[a, b, b + 1, a, b + 1, a + 1]);
        }
        if caps {
            for (z, r, n) in [(0.0, r0, -Vec3::Z), (h, r1, Vec3::Z)] {
                let c0 = self.vertices.len() as u32;
                self.vertices.push(Vertex::colored(
                    center + Vec3::new(0.0, 0.0, z),
                    n,
                    Vec2::splat(0.5),
                    self.tint,
                ));
                for i in 0..=segments {
                    let a = i as f32 / segments as f32 * std::f32::consts::TAU;
                    let p = center + Vec3::new(a.cos() * r, a.sin() * r, z);
                    self.vertices.push(Vertex::colored(
                        p,
                        n,
                        Vec2::new(a.cos(), a.sin()) * 0.5 + 0.5,
                        self.tint,
                    ));
                }
                for i in 0..segments {
                    let (a, b) = (c0 + 1 + i, c0 + 2 + i);
                    if n.z > 0.0 {
                        self.indices.extend_from_slice(&[c0, a, b]);
                    } else {
                        self.indices.extend_from_slice(&[c0, b, a]);
                    }
                }
            }
        }
    }

    /// Append a quad `a b c d` (counter-clockwise seen from the normal side).
    pub fn quad(&mut self, a: Vec3, b: Vec3, c: Vec3, d: Vec3, n: Vec3) {
        let base = self.vertices.len() as u32;
        for (p, uv) in [(a, Vec2::ZERO), (b, Vec2::X), (c, Vec2::ONE), (d, Vec2::Y)] {
            self.vertices.push(Vertex::colored(p, n, uv, self.tint));
        }
        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// Axis-aligned box (all six faces, outward normals).
    pub fn cuboid(&mut self, min: Vec3, max: Vec3) {
        let (x0, y0, z0) = (min.x, min.y, min.z);
        let (x1, y1, z1) = (max.x, max.y, max.z);
        let v = Vec3::new;
        self.quad(
            v(x0, y0, z1),
            v(x1, y0, z1),
            v(x1, y1, z1),
            v(x0, y1, z1),
            Vec3::Z,
        );
        self.quad(
            v(x0, y1, z0),
            v(x1, y1, z0),
            v(x1, y0, z0),
            v(x0, y0, z0),
            -Vec3::Z,
        );
        self.quad(
            v(x0, y0, z0),
            v(x1, y0, z0),
            v(x1, y0, z1),
            v(x0, y0, z1),
            -Vec3::Y,
        );
        self.quad(
            v(x1, y1, z0),
            v(x0, y1, z0),
            v(x0, y1, z1),
            v(x1, y1, z1),
            Vec3::Y,
        );
        self.quad(
            v(x1, y0, z0),
            v(x1, y1, z0),
            v(x1, y1, z1),
            v(x1, y0, z1),
            Vec3::X,
        );
        self.quad(
            v(x0, y1, z0),
            v(x0, y0, z0),
            v(x0, y0, z1),
            v(x0, y1, z1),
            -Vec3::X,
        );
    }
}

/// Physical dimensions of the open book, in world units (page height = 1).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BookGeometry {
    /// Page width (= page aspect ratio, since height is 1).
    pub page_w: f32,
    pub page_h: f32,
    /// Total thickness of the paper block (both sides together).
    pub block_thickness: f32,
    /// Fraction of the block lying on the left (0 at the front, 1 at the back).
    pub left_fraction: f32,
    pub cover_thickness: f32,
    pub cover_overhang: f32,
    /// Width (in X) of the dip where pages bend into the binding.
    pub gutter_width: f32,
    /// Fraction of the local block height lost at the spine.
    pub gutter_depth: f32,
}

impl BookGeometry {
    pub fn new(page_aspect: f32, page_count: u32, left_fraction: f32) -> Self {
        // ~0.1 mm per sheet on a 25 cm page, clamped so tiny/huge books still look right.
        let sheets = (page_count as f32 / 2.0).max(1.0);
        Self {
            page_w: page_aspect.clamp(0.3, 2.5),
            page_h: 1.0,
            block_thickness: (sheets * 0.0004).clamp(0.006, 0.07),
            left_fraction: left_fraction.clamp(0.0, 1.0),
            cover_thickness: 0.014,
            cover_overhang: 0.018,
            gutter_width: 0.045,
            gutter_depth: 0.75,
        }
    }

    const MIN_STACK: f32 = 0.0015;

    pub fn left_top(&self) -> f32 {
        Self::MIN_STACK + self.block_thickness * self.left_fraction
    }

    pub fn right_top(&self) -> f32 {
        Self::MIN_STACK + self.block_thickness * (1.0 - self.left_fraction)
    }

    /// Height of the page surface at distance `d ≥ 0` from the spine on a stack whose
    /// flat top is at `top`.
    pub fn surface_z(&self, top: f32, d: f32) -> f32 {
        top * (1.0 - self.gutter_depth * (-d / self.gutter_width).exp())
    }

    /// Outer rectangle of the cover, for picking and the desk contact shadow.
    pub fn cover_half_extents(&self) -> Vec2 {
        Vec2::new(
            self.page_w + self.cover_overhang,
            self.page_h * 0.5 + self.cover_overhang,
        )
    }
}

/// Which way the sheet is being turned (decides which edge leads the curl).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnDir {
    /// Right → left (next page). θ goes 0 → π.
    Forward,
    /// Left → right (previous page). θ goes π → 0.
    Backward,
}

impl TurnDir {
    pub fn sign(self) -> f32 {
        match self {
            TurnDir::Forward => 1.0,
            TurnDir::Backward => -1.0,
        }
    }
}

/// Everything needed to pose the turning sheet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CurlParams {
    /// Rotation about the spine, 0 (flat right) ..= π (flat left).
    pub theta: f32,
    pub dir: TurnDir,
    /// 0..1: extra lift while the reader is holding the page (fades out on release).
    pub lift: f32,
    /// Row the page is held by, 0 = bottom edge, 1 = top edge.
    pub grab_v: f32,
}

impl CurlParams {
    /// Max extra angle (radians) of the free edge relative to the spine.
    pub const CURL: f32 = 1.35;
    /// Exponent of the curl profile; >1 concentrates bending towards the free edge.
    pub const PROFILE: f32 = 1.7;

    /// Curl amount κ for row `v`.
    pub fn kappa(&self, v: f32) -> f32 {
        let base = Self::CURL * (0.3 * self.lift + 0.8 * self.theta.sin());
        // How "cornery" the grab is: 0 when held mid-edge, 1 when held by a corner.
        let corner = ((self.grab_v - 0.5).abs() * 2.0).clamp(0.0, 1.0);
        let closeness = 1.0 - (v - self.grab_v).abs(); // 1 on the held row
        base * (1.0 + 0.55 * corner * (closeness - 0.5) * 2.0).max(0.2)
    }

    /// Tangent angle at normalised arc length `u` of row `v`.
    pub fn phi(&self, u: f32, v: f32) -> f32 {
        let k = self.kappa(v) * u.powf(Self::PROFILE);
        (self.theta + self.dir.sign() * k).clamp(0.0, PI)
    }
}

pub const TURN_SEGMENTS_U: usize = 48;
pub const TURN_SEGMENTS_V: usize = 24;

/// Integrate one row of the turning page; returns the (x, z) of each of the
/// `TURN_SEGMENTS_U + 1` samples relative to the spine.
fn integrate_row(params: &CurlParams, v: f32, width: f32, out: &mut [Vec2]) {
    let n = out.len() - 1;
    let ds = width / n as f32;
    let mut p = Vec2::ZERO;
    out[0] = p;
    for i in 0..n {
        // Midpoint rule: angle at the segment centre.
        let u_mid = (i as f32 + 0.5) / n as f32;
        let phi = params.phi(u_mid, v);
        p += Vec2::new(phi.cos(), phi.sin()) * ds;
        out[i + 1] = p;
    }
}

/// X position of the free edge on row `v` (used to make a dragged corner follow the
/// mouse exactly).
pub fn edge_x(params: &CurlParams, v: f32, width: f32) -> f32 {
    let mut row = [Vec2::ZERO; TURN_SEGMENTS_U + 1];
    integrate_row(params, v, width, &mut row);
    row[TURN_SEGMENTS_U].x
}

/// Find θ such that the held row's free edge sits at `target_x`. The edge X is
/// monotonically decreasing in θ, so bisection is robust and converges in ~20 steps.
pub fn solve_theta_for_edge(target_x: f32, params: CurlParams, width: f32) -> f32 {
    let (mut lo, mut hi) = (0.0f32, PI);
    let eval = |theta: f32| edge_x(&CurlParams { theta, ..params }, params.grab_v, width);
    if target_x >= eval(lo) {
        return lo;
    }
    if target_x <= eval(hi) {
        return hi;
    }
    for _ in 0..24 {
        let mid = 0.5 * (lo + hi);
        if eval(mid) > target_x {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    0.5 * (lo + hi)
}

/// Horizontal footprint of the turning sheet, used for the soft shadow it casts on the
/// pages underneath: `[bottom_min_x, bottom_max_x, top_min_x, top_max_x]` and the
/// sheet's highest point.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Footprint {
    pub rows: [f32; 4],
    pub max_height: f32,
}

/// Build the turning page mesh (positions, normals, uvs) into `mesh`.
///
/// `uv` is the *front* texture coordinate (u from spine, v from top as in the image);
/// the fragment shader mirrors u for the back face.
pub fn build_turning_page(geom: &BookGeometry, params: &CurlParams, mesh: &mut Mesh) -> Footprint {
    mesh.clear();
    let (nu, nv) = (TURN_SEGMENTS_U, TURN_SEGMENTS_V);
    let t = params.theta / PI;
    // The sheet's root moves from the right stack to the left stack as it turns.
    let base_z = geom.right_top() + (geom.left_top() - geom.right_top()) * t + 0.0012;
    // When (nearly) flat the sheet must follow the gutter dip of the stack under it.
    let flatness = params.theta.cos().powi(2);
    let side_top = if t < 0.5 {
        geom.right_top()
    } else {
        geom.left_top()
    };

    let mut row = [Vec2::ZERO; TURN_SEGMENTS_U + 1];
    let mut fp = Footprint {
        rows: [0.0; 4],
        max_height: 0.0,
    };
    for j in 0..=nv {
        let v = j as f32 / nv as f32;
        let y = (v - 0.5) * geom.page_h;
        integrate_row(params, v, geom.page_w, &mut row);
        let (mut min_x, mut max_x) = (0.0f32, 0.0f32);
        for (i, p) in row.iter().enumerate() {
            let d = p.x.abs();
            let dip = (side_top - geom.surface_z(side_top, d)) * flatness;
            let pos = Vec3::new(p.x, y, base_z + p.y - dip);
            min_x = min_x.min(p.x);
            max_x = max_x.max(p.x);
            fp.max_height = fp.max_height.max(p.y);
            let u = i as f32 / nu as f32;
            mesh.vertices
                .push(Vertex::new(pos, Vec3::Z, Vec2::new(u, 1.0 - v)));
        }
        if j == 0 {
            fp.rows[0] = min_x;
            fp.rows[1] = max_x;
        } else if j == nv {
            fp.rows[2] = min_x;
            fp.rows[3] = max_x;
        }
    }
    grid_indices(nu, nv, &mut mesh.indices);
    compute_grid_normals(nu, nv, &mut mesh.vertices);
    fp
}

fn grid_indices(nu: usize, nv: usize, out: &mut Vec<u32>) {
    let stride = (nu + 1) as u32;
    for j in 0..nv as u32 {
        for i in 0..nu as u32 {
            let a = j * stride + i;
            let b = a + 1;
            let c = a + stride + 1;
            let d = a + stride;
            // CCW when the sheet lies flat on the right, seen from +Z (front face).
            out.extend_from_slice(&[a, b, c, a, c, d]);
        }
    }
}

/// Central-difference normals on a regular grid (front side = +Z when flat right).
fn compute_grid_normals(nu: usize, nv: usize, verts: &mut [Vertex]) {
    let stride = nu + 1;
    let p = |verts: &[Vertex], i: usize, j: usize| Vec3::from(verts[j * stride + i].pos);
    let mut normals = vec![Vec3::Z; verts.len()];
    for j in 0..=nv {
        for i in 0..=nu {
            let du = p(verts, (i + 1).min(nu), j) - p(verts, i.saturating_sub(1), j);
            let dv = p(verts, i, (j + 1).min(nv)) - p(verts, i, j.saturating_sub(1));
            normals[j * stride + i] = du.cross(dv).normalize_or(Vec3::Z);
        }
    }
    for (v, n) in verts.iter_mut().zip(normals) {
        v.normal = n.into();
    }
}

/// Which static page surface to build.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Left,
    Right,
}

/// Top surface of one page stack (the visible page), following the gutter dip.
pub fn build_page_surface(geom: &BookGeometry, side: Side, mesh: &mut Mesh) {
    mesh.clear();
    const N: usize = 40;
    let (sign, top) = match side {
        Side::Left => (-1.0, geom.left_top()),
        Side::Right => (1.0, geom.right_top()),
    };
    let half_h = geom.page_h * 0.5;
    for i in 0..=N {
        // Denser sampling near the spine where the dip is.
        let s = (i as f32 / N as f32).powf(1.6);
        let d = s * geom.page_w;
        let z = geom.surface_z(top, d);
        let dz = geom.surface_z(top, d + 1e-3) - z;
        let normal = Vec3::new(-sign * dz, 0.0, 1e-3).normalize();
        // Image u: 0 at the page's left edge.
        let u = if sign > 0.0 { s } else { 1.0 - s };
        for (y, v) in [(-half_h, 1.0), (half_h, 0.0)] {
            mesh.vertices.push(Vertex::new(
                Vec3::new(sign * d, y, z),
                normal,
                Vec2::new(u, v),
            ));
        }
    }
    for i in 0..N as u32 {
        let (a, b, c, d) = (2 * i, 2 * i + 2, 2 * i + 3, 2 * i + 1);
        if sign > 0.0 {
            mesh.indices.extend_from_slice(&[a, b, c, a, c, d]);
        } else {
            mesh.indices.extend_from_slice(&[a, c, b, a, d, c]);
        }
    }
}

/// The visible paper edges of both stacks (fore-edge, head and tail).
pub fn build_block_walls(geom: &BookGeometry, mesh: &mut Mesh) {
    mesh.clear();
    const N: usize = 24;
    let half_h = geom.page_h * 0.5;
    for (sign, top) in [(-1.0f32, geom.left_top()), (1.0, geom.right_top())] {
        let x_edge = sign * geom.page_w;
        // Fore-edge.
        let ze = geom.surface_z(top, geom.page_w);
        let (a, b) = (
            Vec3::new(x_edge, -half_h, 0.0),
            Vec3::new(x_edge, half_h, 0.0),
        );
        let (c, d) = (
            Vec3::new(x_edge, half_h, ze),
            Vec3::new(x_edge, -half_h, ze),
        );
        if sign > 0.0 {
            mesh.quad(a, b, c, d, Vec3::X);
        } else {
            mesh.quad(b, a, d, c, -Vec3::X);
        }
        // Head (top, +Y) and tail (bottom, −Y) walls follow the surface profile.
        for (y, ny) in [(-half_h, -1.0f32), (half_h, 1.0)] {
            for i in 0..N {
                let d0 = geom.page_w * (i as f32 / N as f32).powf(1.6);
                let d1 = geom.page_w * ((i + 1) as f32 / N as f32).powf(1.6);
                let (z0, z1) = (geom.surface_z(top, d0), geom.surface_z(top, d1));
                let p = |d: f32, z: f32| Vec3::new(sign * d, y, z);
                let n = Vec3::new(0.0, ny, 0.0);
                if sign * ny < 0.0 {
                    mesh.quad(p(d0, 0.0), p(d1, 0.0), p(d1, z1), p(d0, z0), n);
                } else {
                    mesh.quad(p(d1, 0.0), p(d0, 0.0), p(d0, z0), p(d1, z1), n);
                }
            }
        }
    }
}

/// Hard-cover boards and spine, lying under the pages.
pub fn build_cover(geom: &BookGeometry, mesh: &mut Mesh) {
    mesh.clear();
    let ext = geom.cover_half_extents();
    let t = geom.cover_thickness;
    let hinge = 0.012;
    mesh.cuboid(Vec3::new(-ext.x, -ext.y, -t), Vec3::new(-hinge, ext.y, 0.0));
    mesh.cuboid(Vec3::new(hinge, -ext.y, -t), Vec3::new(ext.x, ext.y, 0.0));
    // Spine: slightly lower and wider so the gutter has something dark underneath.
    mesh.cuboid(
        Vec3::new(-hinge * 1.6, -ext.y, -t - 0.004),
        Vec3::new(hinge * 1.6, ext.y, -0.002),
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    fn geom() -> BookGeometry {
        BookGeometry::new(0.75, 200, 0.5)
    }

    fn params(theta: f32, dir: TurnDir) -> CurlParams {
        CurlParams {
            theta,
            dir,
            lift: 0.0,
            grab_v: 0.5,
        }
    }

    #[test]
    fn rows_preserve_page_width() {
        let g = geom();
        for &theta in &[0.0, 0.4, 1.2, 2.0, 3.0] {
            let p = CurlParams {
                lift: 1.0,
                grab_v: 0.1,
                ..params(theta, TurnDir::Forward)
            };
            let mut row = [Vec2::ZERO; TURN_SEGMENTS_U + 1];
            integrate_row(&p, 0.1, g.page_w, &mut row);
            let len: f32 = row.windows(2).map(|w| w[0].distance(w[1])).sum();
            assert!((len - g.page_w).abs() < 1e-4, "theta {theta}: {len}");
        }
    }

    #[test]
    fn endpoints_are_flat() {
        let g = geom();
        assert!((edge_x(&params(0.0, TurnDir::Forward), 0.5, g.page_w) - g.page_w).abs() < 1e-5);
        assert!((edge_x(&params(PI, TurnDir::Forward), 0.5, g.page_w) + g.page_w).abs() < 1e-5);
        // Held pages are lifted even at the start of a backward turn.
        let held = CurlParams {
            lift: 1.0,
            ..params(PI, TurnDir::Backward)
        };
        assert!((edge_x(&held, 0.5, g.page_w) + g.page_w).abs() > 0.01);
    }

    #[test]
    fn edge_leads_in_turn_direction() {
        let g = geom();
        let rigid = |t: f32| g.page_w * t.cos();
        let theta = 1.0;
        assert!(edge_x(&params(theta, TurnDir::Forward), 0.5, g.page_w) < rigid(theta));
        assert!(edge_x(&params(theta, TurnDir::Backward), 0.5, g.page_w) > rigid(theta));
    }

    #[test]
    fn solver_hits_target() {
        let g = geom();
        for &target in &[0.6, 0.2, -0.1, -0.5] {
            let p = CurlParams {
                lift: 1.0,
                grab_v: 0.0,
                ..params(0.0, TurnDir::Forward)
            };
            let theta = solve_theta_for_edge(target, p, g.page_w);
            let got = edge_x(&CurlParams { theta, ..p }, 0.0, g.page_w);
            assert!((got - target).abs() < 1e-3, "target {target} got {got}");
        }
    }

    #[test]
    fn corner_grab_makes_held_row_lead() {
        let g = geom();
        let p = CurlParams {
            theta: 0.8,
            dir: TurnDir::Forward,
            lift: 1.0,
            grab_v: 0.0,
        };
        assert!(edge_x(&p, 0.0, g.page_w) < edge_x(&p, 1.0, g.page_w));
    }

    #[test]
    fn turning_mesh_is_consistent() {
        let g = geom();
        let mut m = Mesh::default();
        let fp = build_turning_page(&g, &params(1.0, TurnDir::Forward), &mut m);
        assert_eq!(
            m.vertices.len(),
            (TURN_SEGMENTS_U + 1) * (TURN_SEGMENTS_V + 1)
        );
        assert_eq!(m.indices.len(), TURN_SEGMENTS_U * TURN_SEGMENTS_V * 6);
        assert!(m
            .vertices
            .iter()
            .all(|v| v.pos.iter().chain(&v.normal).all(|f| f.is_finite())));
        assert!(fp.max_height > 0.3);
        assert!(fp.rows[1] > 0.0 && fp.rows[0] <= 0.0);
    }

    #[test]
    fn surfaces_meet_the_spine_lower_than_the_stack_top() {
        let g = geom();
        assert!(g.surface_z(g.right_top(), 0.0) < g.right_top() * 0.5);
        assert!((g.surface_z(g.right_top(), g.page_w) - g.right_top()).abs() < 1e-4);
    }
}
