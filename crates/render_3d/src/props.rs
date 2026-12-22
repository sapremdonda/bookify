//! The book as a physical object: a front cover on a hinge (so a closed book can be
//! opened), cover art, ribbon bookmarks, and recent books standing on the shelf.

use glam::{Vec2, Vec3};

use crate::geometry::{BookGeometry, Mesh, Vertex};
use crate::room::RoomLayout;

const HINGE: f32 = 0.012;

/// Rotate a point of the front cover (as it lies open, left of the spine) about the
/// spine by `angle` (0 open … π closed over the right-hand pages). The hinge sits
/// halfway up the right-hand block, so the closed cover lands on top of it.
fn hinge(p: Vec3, angle: f32, pivot_z: f32) -> Vec3 {
    let (s, c) = angle.sin_cos();
    let (dx, dz) = (p.x, p.z - pivot_z);
    Vec3::new(dx * c + dz * s, p.y, pivot_z - dx * s + dz * c)
}

fn hinge_dir(n: Vec3, angle: f32) -> Vec3 {
    let (s, c) = angle.sin_cos();
    Vec3::new(n.x * c + n.z * s, n.y, -n.x * s + n.z * c)
}

fn pivot_z(geom: &BookGeometry) -> f32 {
    geom.right_top() * 0.5
}

/// The back cover and spine, which never move.
pub fn build_back_cover(geom: &BookGeometry, mesh: &mut Mesh) {
    mesh.clear();
    let ext = geom.cover_half_extents();
    let t = geom.cover_thickness;
    mesh.cuboid(Vec3::new(HINGE, -ext.y, -t), Vec3::new(ext.x, ext.y, 0.0));
    mesh.cuboid(
        Vec3::new(-HINGE * 1.6, -ext.y, -t - 0.004),
        Vec3::new(HINGE * 1.6, ext.y, -0.002),
    );
}

/// The front cover board at `angle`, the cover art printed on its outside, and the
/// endpaper pasted on its inside (drawn while the cover is lifted).
pub fn build_front_cover(
    geom: &BookGeometry,
    angle: f32,
    board: &mut Mesh,
    art: &mut Mesh,
    endpaper: &mut Mesh,
) {
    board.clear();
    art.clear();
    endpaper.clear();
    let ext = geom.cover_half_extents();
    let t = geom.cover_thickness;
    let pz = pivot_z(geom);
    // When the cover is up, its board also needs a little lift so it never sinks into
    // the left block while it swings.
    board.cuboid(Vec3::new(-ext.x, -ext.y, -t), Vec3::new(-HINGE, ext.y, 0.0));
    for v in &mut board.vertices {
        let p = hinge(Vec3::from(v.pos), angle, pz);
        v.pos = p.into();
        v.normal = hinge_dir(Vec3::from(v.normal), angle).into();
    }
    // Art: inset on the outside face (z = -t while open; facing up once closed).
    let inset = Vec2::new(ext.x * 0.08, ext.y * 0.06);
    let (x0, x1) = (-ext.x + inset.x, -HINGE - inset.x * 0.6);
    let (y0, y1) = (-ext.y + inset.y, ext.y - inset.y);
    let z = -t - 0.0006;
    let n = hinge_dir(Vec3::NEG_Z, angle);
    // u = 0 by the spine, 1 at the fore-edge; v = 0 at the top, as on a page.
    let corners = [
        (Vec3::new(x1, y1, z), Vec2::new(0.0, 0.0)),
        (Vec3::new(x0, y1, z), Vec2::new(1.0, 0.0)),
        (Vec3::new(x0, y0, z), Vec2::new(1.0, 1.0)),
        (Vec3::new(x1, y0, z), Vec2::new(0.0, 1.0)),
    ];
    let base = art.vertices.len() as u32;
    for (p, uv) in corners {
        art.vertices
            .push(Vertex::colored(hinge(p, angle, pz), n, uv, Vec3::ONE));
    }
    art.indices
        .extend_from_slice(&[base, base + 2, base + 1, base, base + 3, base + 2]);

    // Endpaper on the inside face (z = 0 while open), the same size as a page.
    let (ex0, ex1) = (-geom.page_w, -HINGE * 0.5);
    let (ey0, ey1) = (-geom.page_h * 0.5, geom.page_h * 0.5);
    let z = 0.0008;
    let n = hinge_dir(Vec3::Z, angle);
    let corners = [
        (Vec3::new(ex0, ey1, z), Vec2::new(0.0, 0.0)),
        (Vec3::new(ex1, ey1, z), Vec2::new(1.0, 0.0)),
        (Vec3::new(ex1, ey0, z), Vec2::new(1.0, 1.0)),
        (Vec3::new(ex0, ey0, z), Vec2::new(0.0, 1.0)),
    ];
    for (p, uv) in corners {
        endpaper
            .vertices
            .push(Vertex::colored(hinge(p, angle, pz), n, uv, Vec3::ONE));
    }
    endpaper.indices.extend_from_slice(&[0, 1, 2, 0, 2, 3]);
}

/// Where a ribbon bookmark lies.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum RibbonPlace {
    /// Across the open left / right page.
    OnLeft,
    OnRight,
    /// Between pages inside the left / right block, `depth` 0 (top) … 1 (bottom).
    InLeft(f32),
    InRight(f32),
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Ribbon {
    pub color: Vec3,
    pub place: RibbonPlace,
}

/// Ribbon bookmarks: satin strips that run down the page (or out from between the
/// pages) and hang over the bottom edge onto the desk.
pub fn build_ribbons(geom: &BookGeometry, desk_z: f32, ribbons: &[Ribbon], mesh: &mut Mesh) {
    mesh.clear();
    let h = geom.page_h * 0.5;
    let width = 0.032;
    for (i, r) in ribbons.iter().enumerate() {
        let side = match r.place {
            RibbonPlace::OnLeft | RibbonPlace::InLeft(_) => -1.0,
            _ => 1.0,
        };
        let x = side * geom.page_w * (0.2 + 0.09 * i as f32);
        let d = x.abs();
        let top = if side < 0.0 {
            geom.left_top()
        } else {
            geom.right_top()
        };
        let surface = geom.surface_z(top, d) + 0.0012 + i as f32 * 0.0004;
        let tail_z = desk_z + 0.0015 + i as f32 * 0.0004;
        let mut path: Vec<Vec3> = Vec::new();
        let exit_z = match r.place {
            RibbonPlace::OnLeft | RibbonPlace::OnRight => {
                path.push(Vec3::new(x, h + 0.005, surface));
                path.push(Vec3::new(x, -h, surface));
                surface
            }
            RibbonPlace::InLeft(depth) | RibbonPlace::InRight(depth) => {
                let z = (surface * (1.0 - depth.clamp(0.05, 0.95))).max(0.002);
                path.push(Vec3::new(x, -h + 0.02, z));
                z
            }
        };
        // Over the edge in a soft curve, then flat on the desk, slightly askew.
        let drop = exit_z - tail_z;
        for k in 1..=6 {
            let a = k as f32 / 6.0 * std::f32::consts::FRAC_PI_2;
            path.push(Vec3::new(
                x,
                -h - 0.012 - a.sin() * (0.012 + drop * 0.35),
                tail_z + drop * a.cos(),
            ));
        }
        let skew = 0.03 * (i as f32 - 1.0);
        path.push(Vec3::new(x + skew, -h - 0.26 - 0.03 * i as f32, tail_z));
        mesh.with_tint(r.color);
        strip(mesh, &path, width);
    }
    mesh.with_tint(Vec3::ONE);
}

fn strip(mesh: &mut Mesh, path: &[Vec3], width: f32) {
    let half = Vec3::X * width * 0.5;
    for w in path.windows(2) {
        let (a, b) = (w[0], w[1]);
        let dir = (b - a).normalize_or_zero();
        let n = dir.cross(Vec3::X).normalize_or(Vec3::Z);
        let n = if n.z < 0.0 { -n } else { n };
        // Swallow-tail cut at the very end.
        mesh.quad(a - half, a + half, b + half, b - half, n);
    }
}

/// A recent book standing on the shelf.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShelfBook {
    pub color: Vec3,
    /// Spine width (book thickness), 0..1 of the maximum.
    pub thickness: f32,
    /// Height, 0..1 of the shelf pitch.
    pub height: f32,
}

/// Boxes (min, max) of the recent books, left to right on their shelf.
pub fn shelf_boxes(room: &RoomLayout, books: &[ShelfBook]) -> Vec<(Vec3, Vec3)> {
    if !room.has_shelf() {
        return Vec::new();
    }
    let s = room.recent_shelf();
    let mut y = s.y_start;
    let mut out = Vec::new();
    for b in books {
        let w = 0.14 + 0.3 * b.thickness.clamp(0.0, 1.0);
        if y + w > s.y_end {
            break;
        }
        let height = s.pitch * (0.62 + 0.28 * b.height.clamp(0.0, 1.0));
        out.push((
            Vec3::new(s.x_front - s.depth, y, s.z),
            Vec3::new(s.x_front, y + w, s.z + height),
        ));
        y += w + 0.015;
    }
    out
}

pub fn build_shelf(room: &RoomLayout, books: &[ShelfBook], mesh: &mut Mesh) {
    mesh.clear();
    for (b, (min, max)) in books.iter().zip(shelf_boxes(room, books)) {
        mesh.with_tint(b.color);
        mesh.cuboid(min, max);
        // A pale title band across the spine.
        mesh.with_tint(b.color * 0.35 + Vec3::splat(0.55));
        let band_z = min.z + (max.z - min.z) * 0.68;
        mesh.cuboid(
            Vec3::new(max.x - 0.004, min.y + 0.02, band_z),
            Vec3::new(max.x + 0.002, max.y - 0.02, band_z + 0.12),
        );
    }
    mesh.with_tint(Vec3::ONE);
}

/// Ray–box hit distance.
pub fn ray_box(origin: Vec3, dir: Vec3, min: Vec3, max: Vec3) -> Option<f32> {
    let inv = dir.recip();
    let t0 = (min - origin) * inv;
    let t1 = (max - origin) * inv;
    let tmin = t0.min(t1).max_element();
    let tmax = t0.max(t1).min_element();
    (tmax >= tmin.max(0.0)).then_some(tmin.max(0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn closed_cover_lies_on_the_right_block() {
        let g = BookGeometry::new(0.75, 300, 0.0);
        let (mut board, mut art, mut end) = (Mesh::default(), Mesh::default(), Mesh::default());
        build_front_cover(&g, std::f32::consts::PI, &mut board, &mut art, &mut end);
        // The endpaper faces down onto the pages when closed.
        assert!(end.vertices.iter().all(|v| v.normal[2] < -0.99));
        let min_z = board
            .vertices
            .iter()
            .map(|v| v.pos[2])
            .fold(f32::MAX, f32::min);
        let min_x = board
            .vertices
            .iter()
            .map(|v| v.pos[0])
            .fold(f32::MAX, f32::min);
        assert!(
            (min_z - g.right_top()).abs() < 1e-4,
            "{min_z} vs {}",
            g.right_top()
        );
        assert!(min_x > 0.0);
        // Art faces up when closed.
        assert!(art.vertices.iter().all(|v| v.normal[2] > 0.99));
        assert!(art.vertices.iter().all(|v| v.pos[2] > min_z));
        // Open: flat on the left, art facing down.
        build_front_cover(&g, 0.0, &mut board, &mut art, &mut end);
        assert!(board
            .vertices
            .iter()
            .all(|v| v.pos[0] <= 0.0 && v.pos[2] <= 0.0));
        assert!(art.vertices.iter().all(|v| v.normal[2] < -0.99));
    }

    #[test]
    fn ribbons_reach_the_desk() {
        let g = BookGeometry::new(0.75, 300, 0.5);
        let mut m = Mesh::default();
        let desk = -0.02;
        build_ribbons(
            &g,
            desk,
            &[
                Ribbon {
                    color: Vec3::X,
                    place: RibbonPlace::OnRight,
                },
                Ribbon {
                    color: Vec3::Y,
                    place: RibbonPlace::InLeft(0.5),
                },
            ],
            &mut m,
        );
        assert!(!m.vertices.is_empty());
        let lowest = m.vertices.iter().map(|v| v.pos[2]).fold(f32::MAX, f32::min);
        assert!((lowest - desk).abs() < 0.01);
        assert!(m.vertices.iter().any(|v| v.pos[1] < -g.page_h * 0.5 - 0.2));
    }

    #[test]
    fn shelf_books_fit_and_can_be_picked() {
        let room = RoomLayout::new(&BookGeometry::new(0.75, 60, 0.5));
        let books = vec![
            ShelfBook {
                color: Vec3::X,
                thickness: 0.5,
                height: 0.5,
            };
            40
        ];
        let boxes = shelf_boxes(&room, &books);
        assert!(
            !boxes.is_empty() && boxes.len() < 40,
            "the shelf has room for some"
        );
        let s = room.recent_shelf();
        assert!(boxes
            .iter()
            .all(|(min, max)| min.y >= s.y_start && max.y <= s.y_end));
        let (min, max) = boxes[0];
        let target = (min + max) * 0.5;
        let origin = target + Vec3::new(3.0, 0.0, 0.0);
        assert!(ray_box(origin, (target - origin).normalize(), min, max).is_some());
        assert!(ray_box(origin, Vec3::X, min, max).is_none());
    }
}
