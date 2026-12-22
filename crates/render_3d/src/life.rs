//! Signs of life in the room: a cat asleep on the windowsill and steam from the mug.

use std::f32::consts::{PI, TAU};

use glam::{Vec2, Vec3};

use crate::geometry::{Mesh, Vertex};
use crate::room::RoomLayout;

/// An ellipsoid (a squashed sphere) made of `rings × segments` quads.
pub fn ellipsoid(mesh: &mut Mesh, centre: Vec3, radii: Vec3, rings: u32, segments: u32) {
    let base = mesh.vertices.len() as u32;
    for i in 0..=rings {
        let v = i as f32 / rings as f32;
        let phi = v * PI - PI / 2.0;
        for j in 0..=segments {
            let u = j as f32 / segments as f32;
            let theta = u * TAU;
            let unit = Vec3::new(phi.cos() * theta.cos(), phi.cos() * theta.sin(), phi.sin());
            let p = centre + unit * radii;
            let n = (unit / radii).normalize_or(Vec3::Z);
            mesh.vertices
                .push(Vertex::colored(p, n, Vec2::new(u, v), mesh.tint));
        }
    }
    let row = segments + 1;
    for i in 0..rings {
        for j in 0..segments {
            let a = base + i * row + j;
            let b = a + row;
            mesh.indices
                .extend_from_slice(&[a, a + 1, b + 1, a, b + 1, b]);
        }
    }
}

/// Where the cat sleeps: the left end of the windowsill.
pub fn cat_spot(room: &RoomLayout) -> Vec3 {
    Vec3::new(-1.35, room.y_max - 0.05, room.window.z0)
}

/// Box around the cat, for clicking it.
pub fn cat_bounds(room: &RoomLayout) -> (Vec3, Vec3) {
    let c = cat_spot(room);
    (
        c - Vec3::new(0.6, 0.45, 0.0),
        c + Vec3::new(0.6, 0.45, 0.55),
    )
}

/// The mug on the desk: centre of its rim.
pub fn mug_top(room: &RoomLayout) -> Vec3 {
    Vec3::new(1.95, -0.55, room.desk_z + 0.42)
}

pub fn mug_bounds(room: &RoomLayout) -> (Vec3, Vec3) {
    let t = mug_top(room);
    (
        t - Vec3::new(0.26, 0.26, 0.44),
        t + Vec3::new(0.26, 0.26, 0.05),
    )
}

/// A ginger cat curled up asleep. `t` (seconds) drives breathing, the odd ear twitch
/// and slow tail movements; `purr` (0..1) makes it breathe a little faster.
pub fn build_cat(room: &RoomLayout, t: f32, purr: f32, mesh: &mut Mesh) {
    mesh.clear();
    let at = cat_spot(room);
    let fur = Vec3::new(0.62, 0.32, 0.12);
    let pale = Vec3::new(0.9, 0.82, 0.7);
    let breath = (t * (1.5 + purr * 0.9)).sin() * 0.5 + 0.5;
    let rise = 1.0 + 0.045 * breath;

    // Body: a loaf curled into a ring.
    mesh.with_tint(fur);
    ellipsoid(
        mesh,
        at + Vec3::new(0.0, 0.0, 0.17 * rise),
        Vec3::new(0.42, 0.3, 0.18 * rise),
        10,
        18,
    );
    // Haunch.
    ellipsoid(
        mesh,
        at + Vec3::new(-0.2, 0.06, 0.2 * rise),
        Vec3::new(0.22, 0.22, 0.17 * rise),
        8,
        14,
    );
    // Head tucked in at the front, resting on the paws.
    let head = at + Vec3::new(0.32, -0.14, 0.17);
    ellipsoid(mesh, head, Vec3::new(0.15, 0.14, 0.12), 9, 14);
    mesh.with_tint(pale);
    ellipsoid(
        mesh,
        head + Vec3::new(0.08, -0.08, -0.04),
        Vec3::new(0.07, 0.06, 0.05),
        6,
        10,
    );
    // Paws.
    for dx in [0.18, 0.3] {
        ellipsoid(
            mesh,
            at + Vec3::new(dx, -0.24, 0.04),
            Vec3::new(0.06, 0.05, 0.04),
            5,
            8,
        );
    }
    // Ears, one twitching every few seconds.
    mesh.with_tint(fur * 0.85);
    let twitch = ((t * 0.23).fract() < 0.03) as u32 as f32 * (t * 40.0).sin() * 0.2;
    for (k, side) in [-1.0f32, 1.0].into_iter().enumerate() {
        let tilt = if k == 0 { twitch } else { 0.0 };
        let base = head + Vec3::new(-0.02 + side * 0.07, side * 0.04, 0.09);
        mesh.cylinder(
            base + Vec3::new(tilt * 0.05, 0.0, 0.0),
            0.045,
            0.0,
            0.08,
            6,
            false,
        );
    }
    // Tail wrapped around the front, its tip lifting now and then.
    mesh.with_tint(fur * 0.9);
    let tip_lift = ((t * 0.31).sin() * 0.5 + 0.5).powi(6) * 0.09;
    for i in 0..28 {
        let s = i as f32 / 27.0;
        let a = -PI * 0.15 - s * PI * 0.95;
        let r = Vec2::new(0.44, 0.33);
        let p = at
            + Vec3::new(
                a.cos() * r.x,
                a.sin() * r.y,
                0.05 + s * s * (0.03 + tip_lift + 0.01 * (t * 2.0 + s * 4.0).sin()),
            );
        let w = 0.06 - s * 0.02;
        ellipsoid(mesh, p, Vec3::splat(w), 4, 7);
    }
    mesh.with_tint(Vec3::ONE);
}

/// Three crossed, upright quads above the mug for the steam shader (uv.y goes up).
/// `vertex colour.r` gives each sheet a different phase.
pub fn build_steam(room: &RoomLayout, mesh: &mut Mesh) {
    mesh.clear();
    let top = mug_top(room);
    let (w, h) = (0.28, 0.9);
    for k in 0..3 {
        let a = k as f32 * PI / 3.0;
        let dir = Vec3::new(a.cos(), a.sin(), 0.0) * w;
        let n = Vec3::new(-a.sin(), a.cos(), 0.0);
        let base = mesh.vertices.len() as u32;
        let phase = Vec3::splat(k as f32 / 3.0);
        for (p, uv) in [
            (top - dir, Vec2::new(0.0, 0.0)),
            (top + dir, Vec2::new(1.0, 0.0)),
            (top + dir + Vec3::Z * h, Vec2::new(1.0, 1.0)),
            (top - dir + Vec3::Z * h, Vec2::new(0.0, 1.0)),
        ] {
            mesh.vertices.push(Vertex::colored(p, n, uv, phase));
        }
        mesh.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::BookGeometry;

    #[test]
    fn cat_sits_on_the_sill_and_breathes() {
        let room = RoomLayout::new(&BookGeometry::new(0.75, 60, 0.5));
        let mut a = Mesh::default();
        let mut b = Mesh::default();
        build_cat(&room, 0.0, 0.0, &mut a);
        build_cat(&room, 1.0, 0.0, &mut b);
        assert!(!a.vertices.is_empty());
        let (lo, hi) = cat_bounds(&room);
        for v in &a.vertices {
            let p = Vec3::from(v.pos);
            assert!(
                p.cmpge(lo - Vec3::splat(0.05)).all() && p.cmple(hi).all(),
                "{p}"
            );
        }
        let top = |m: &Mesh| m.vertices.iter().map(|v| v.pos[2]).fold(f32::MIN, f32::max);
        assert!((top(&a) - top(&b)).abs() > 1e-4, "breathing moves the body");
        let mut s = Mesh::default();
        build_steam(&room, &mut s);
        assert_eq!(s.indices.len(), 18);
    }
}
