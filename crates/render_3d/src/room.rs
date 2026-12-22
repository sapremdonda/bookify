//! The study bedroom around the desk.
//!
//! Units: the book page is 1 unit tall (≈ 25 cm), so **1 unit = 25 cm**. The desk top
//! is the book plane (z ≈ 0); the floor is 75 cm below it. The window is in the wall
//! straight ahead of the reader (+Y), so the sun, sky and weather are seen over the book.
//!
//! ```text
//!            +Y  window wall
//!   ┌──────────[  window  ]────────────┐
//!   │ shelf     [   desk  ]   lamp      │
//!   │ ▤▤▤        (book)                 │
//!   │ ▤▤▤        chair         ┌──────┐ │
//!   │            rug           │ bed  │ │
//!   │                          └──────┘ │
//!   └────────────────[door]─────────────┘  −Y
//! ```

use glam::{Vec2, Vec3};

use crate::geometry::{BookGeometry, Mesh};

/// Shader material ids for room surfaces (see `shaders/book.wgsl`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RoomMaterial {
    /// Desk top: wood with the book's contact shadow.
    Desk = 3,
    Plaster = 4,
    Floor = 5,
    Wood = 6,
    Fabric = 7,
    /// The window glass: renders the outdoor sky and weather.
    Window = 8,
    /// Glows with the desk lamp's brightness.
    LampGlow = 9,
    /// Glows with the ceiling light's brightness.
    CeilingGlow = 10,
    /// Painted metal / plastic.
    Metal = 11,
}

impl RoomMaterial {
    pub const ALL: [RoomMaterial; 9] = [
        Self::Desk,
        Self::Plaster,
        Self::Floor,
        Self::Wood,
        Self::Fabric,
        Self::Window,
        Self::LampGlow,
        Self::CeilingGlow,
        Self::Metal,
    ];

    pub fn id(self) -> f32 {
        self as u32 as f32
    }
}

/// Window opening in the +Y wall, as seen from inside.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WindowRect {
    pub x0: f32,
    pub x1: f32,
    pub z0: f32,
    pub z1: f32,
    /// Y of the glass plane.
    pub y: f32,
}

const SHELF_Y0: f32 = -8.0;
const SHELF_TOP: f32 = 8.2;
const SHELVES: usize = 5;
/// Shelf (counted from the bottom) where recent books stand, and how much of it.
const RECENT_SHELF: usize = 3;
const RECENT_SHELF_LEN: f32 = 2.7;

/// Where recent books stand: spines face +x at `x_front`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ShelfArea {
    pub x_front: f32,
    pub depth: f32,
    pub y_start: f32,
    pub y_end: f32,
    /// Top of the shelf board.
    pub z: f32,
    pub pitch: f32,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoomLayout {
    pub desk_z: f32,
    pub floor_z: f32,
    pub ceiling_z: f32,
    /// Inner wall planes.
    pub x_min: f32,
    pub x_max: f32,
    pub y_min: f32,
    pub y_max: f32,
    pub window: WindowRect,
    /// Desk lamp bulb position and the direction its shade points.
    pub lamp_pos: Vec3,
    pub lamp_dir: Vec3,
    pub ceiling_light: Vec3,
    /// Reader's eye when sitting in the chair (look-around camera).
    pub head: Vec3,
}

const WALL: f32 = 0.35;

/// One mesh per material while building.
#[derive(Default)]
struct Parts {
    desk: Mesh,
    plaster: Mesh,
    floor: Mesh,
    wood: Mesh,
    fabric: Mesh,
    window: Mesh,
    lamp_glow: Mesh,
    ceiling_glow: Mesh,
    metal: Mesh,
}

impl RoomLayout {
    pub fn new(geom: &BookGeometry) -> Self {
        let desk_z = -geom.cover_thickness - 0.0045;
        let floor_z = desk_z - 3.0;
        let y_max = 1.35;
        let lamp_pos = Vec3::new(-1.35, 0.55, desk_z + 1.72);
        Self {
            desk_z,
            floor_z,
            ceiling_z: floor_z + 10.4,
            x_min: -6.5,
            x_max: 8.5,
            y_min: -12.0,
            y_max,
            window: WindowRect {
                x0: -2.4,
                x1: 2.4,
                z0: desk_z + 0.9,
                z1: desk_z + 5.5,
                y: y_max + WALL * 0.5,
            },
            lamp_pos,
            lamp_dir: (Vec3::new(0.15, -0.15, desk_z) - lamp_pos).normalize(),
            ceiling_light: Vec3::new(1.0, -5.0, floor_z + 10.25),
            head: Vec3::new(0.0, -2.9, desk_z + 2.25),
        }
    }

    pub fn inner_min(&self) -> Vec3 {
        Vec3::new(self.x_min, self.y_min, self.floor_z)
    }

    pub fn inner_max(&self) -> Vec3 {
        Vec3::new(self.x_max, self.y_max, self.ceiling_z)
    }

    /// Build all room meshes, one per material.
    pub fn build(&self) -> Vec<(RoomMaterial, Mesh)> {
        let mut p = Parts::default();
        self.shell(&mut p.plaster, &mut p.floor);
        self.window_parts(&mut p);
        self.desk(&mut p.desk, &mut p.wood);
        self.lamp(&mut p);
        self.ceiling_fixture(&mut p);
        self.chair(&mut p.wood, &mut p.fabric);
        self.bed(&mut p.wood, &mut p.fabric);
        self.bookshelf(&mut p.wood, &mut p.fabric);
        self.extras(&mut p);
        let out = vec![
            (RoomMaterial::Desk, p.desk),
            (RoomMaterial::Plaster, p.plaster),
            (RoomMaterial::Floor, p.floor),
            (RoomMaterial::Wood, p.wood),
            (RoomMaterial::Fabric, p.fabric),
            (RoomMaterial::Window, p.window),
            (RoomMaterial::LampGlow, p.lamp_glow),
            (RoomMaterial::CeilingGlow, p.ceiling_glow),
            (RoomMaterial::Metal, p.metal),
        ];
        out.into_iter()
            .filter(|(_, m)| !m.indices.is_empty())
            .collect()
    }

    fn shell(&self, plaster: &mut Mesh, floor: &mut Mesh) {
        let (x0, x1, y0, y1, f, c) = (
            self.x_min,
            self.x_max,
            self.y_min,
            self.y_max,
            self.floor_z,
            self.ceiling_z,
        );
        let w = &self.window;
        // Floor (separate material: planks) and ceiling.
        floor.cuboid(
            Vec3::new(x0 - WALL, y0 - WALL, f - 0.3),
            Vec3::new(x1 + WALL, y1 + WALL, f),
        );
        plaster.with_tint(Vec3::new(1.04, 1.04, 1.02));
        plaster.cuboid(
            Vec3::new(x0 - WALL, y0 - WALL, c),
            Vec3::new(x1 + WALL, y1 + WALL, c + 0.3),
        );
        plaster.with_tint(Vec3::ONE);
        // Side and front walls.
        plaster.cuboid(
            Vec3::new(x0 - WALL, y0 - WALL, f),
            Vec3::new(x0, y1 + WALL, c),
        );
        plaster.cuboid(
            Vec3::new(x1, y0 - WALL, f),
            Vec3::new(x1 + WALL, y1 + WALL, c),
        );
        plaster.cuboid(Vec3::new(x0, y0 - WALL, f), Vec3::new(x1, y0, c));
        // Window wall, built around the opening.
        let (wy0, wy1) = (y1, y1 + WALL);
        plaster.cuboid(Vec3::new(x0, wy0, f), Vec3::new(w.x0, wy1, c));
        plaster.cuboid(Vec3::new(w.x1, wy0, f), Vec3::new(x1, wy1, c));
        plaster.cuboid(Vec3::new(w.x0, wy0, f), Vec3::new(w.x1, wy1, w.z0));
        plaster.cuboid(Vec3::new(w.x0, wy0, w.z1), Vec3::new(w.x1, wy1, c));
        // Skirting boards.
        plaster.with_tint(Vec3::splat(0.93));
        let sk = 0.45;
        plaster.cuboid(Vec3::new(x0, y0, f), Vec3::new(x0 + 0.06, y1, f + sk));
        plaster.cuboid(Vec3::new(x1 - 0.06, y0, f), Vec3::new(x1, y1, f + sk));
        plaster.cuboid(Vec3::new(x0, y0, f), Vec3::new(x1, y0 + 0.06, f + sk));
        plaster.cuboid(Vec3::new(x0, y1 - 0.06, f), Vec3::new(x1, y1, f + sk));
        plaster.with_tint(Vec3::ONE);
    }

    fn window_parts(&self, p: &mut Parts) {
        let w = &self.window;
        let (wy0, wy1) = (self.y_max, self.y_max + WALL);
        // Glass: one quad facing into the room (−Y); the shader draws the outdoors on it.
        p.window.quad(
            Vec3::new(w.x1, w.y, w.z0),
            Vec3::new(w.x0, w.y, w.z0),
            Vec3::new(w.x0, w.y, w.z1),
            Vec3::new(w.x1, w.y, w.z1),
            -Vec3::Y,
        );
        // White painted frame: outer border, centre mullion and transom.
        let wood = &mut p.wood;
        wood.with_tint(Vec3::new(1.35, 1.33, 1.28));
        let t = 0.12;
        let (fy0, fy1) = (w.y - 0.08, w.y + 0.05);
        wood.cuboid(Vec3::new(w.x0, fy0, w.z0), Vec3::new(w.x0 + t, fy1, w.z1));
        wood.cuboid(Vec3::new(w.x1 - t, fy0, w.z0), Vec3::new(w.x1, fy1, w.z1));
        wood.cuboid(Vec3::new(w.x0, fy0, w.z0), Vec3::new(w.x1, fy1, w.z0 + t));
        wood.cuboid(Vec3::new(w.x0, fy0, w.z1 - t), Vec3::new(w.x1, fy1, w.z1));
        let mx = (w.x0 + w.x1) * 0.5;
        wood.cuboid(
            Vec3::new(mx - 0.05, fy0, w.z0),
            Vec3::new(mx + 0.05, fy1, w.z1),
        );
        let tz = w.z0 + (w.z1 - w.z0) * 0.68;
        wood.cuboid(
            Vec3::new(w.x0, fy0, tz - 0.05),
            Vec3::new(w.x1, fy1, tz + 0.05),
        );
        // Sill.
        wood.cuboid(
            Vec3::new(w.x0 - 0.2, wy0 - 0.25, w.z0 - 0.1),
            Vec3::new(w.x1 + 0.2, wy1, w.z0),
        );
        wood.with_tint(Vec3::ONE);
        // Curtains on a rod.
        let fabric = &mut p.fabric;
        fabric.with_tint(Vec3::new(0.78, 0.68, 0.5));
        let (cz0, cz1) = (w.z0 - 0.9, w.z1 + 0.55);
        for (a, b) in [(w.x0 - 1.1, w.x0 + 0.15), (w.x1 - 0.15, w.x1 + 1.1)] {
            // A few folds: alternating depth slabs.
            let n = 5;
            for k in 0..n {
                let xa = a + (b - a) * k as f32 / n as f32;
                let xb = a + (b - a) * (k + 1) as f32 / n as f32;
                let depth = if k % 2 == 0 { 0.16 } else { 0.08 };
                fabric.cuboid(
                    Vec3::new(xa, wy0 - 0.25 - depth, cz0),
                    Vec3::new(xb, wy0 - 0.25, cz1),
                );
            }
        }
        fabric.with_tint(Vec3::ONE);
        p.metal.with_tint(Vec3::new(0.25, 0.22, 0.2));
        p.metal.cuboid(
            Vec3::new(w.x0 - 1.4, wy0 - 0.36, cz1),
            Vec3::new(w.x1 + 1.4, wy0 - 0.3, cz1 + 0.07),
        );
        p.metal.with_tint(Vec3::ONE);
    }

    fn desk(&self, desk: &mut Mesh, wood: &mut Mesh) {
        let z = self.desk_z;
        let (x0, x1, y0, y1) = (-2.9, 2.9, -1.55, self.y_max - 0.02);
        desk.cuboid(Vec3::new(x0, y0, z - 0.14), Vec3::new(x1, y1, z));
        wood.with_tint(Vec3::new(0.62, 0.42, 0.27));
        for (lx, ly) in [
            (x0 + 0.1, y0 + 0.1),
            (x1 - 0.32, y0 + 0.1),
            (x0 + 0.1, y1 - 0.32),
            (x1 - 0.32, y1 - 0.32),
        ] {
            wood.cuboid(
                Vec3::new(lx, ly, self.floor_z),
                Vec3::new(lx + 0.22, ly + 0.22, z - 0.14),
            );
        }
        // Back panel and a drawer under the right side.
        wood.cuboid(
            Vec3::new(x0 + 0.1, y1 - 0.12, z - 1.2),
            Vec3::new(x1 - 0.1, y1 - 0.06, z - 0.14),
        );
        wood.with_tint(Vec3::new(0.58, 0.39, 0.25));
        wood.cuboid(
            Vec3::new(0.9, y0 + 0.05, z - 0.62),
            Vec3::new(x1 - 0.32, y0 + 2.2, z - 0.14),
        );
        wood.with_tint(Vec3::new(0.85, 0.8, 0.7));
        wood.cuboid(
            Vec3::new(1.55, y0 - 0.01, z - 0.42),
            Vec3::new(2.05, y0 + 0.05, z - 0.34),
        ); // handle
        wood.with_tint(Vec3::ONE);
    }

    /// Desk lamp: round base, upright post, arm reaching over the book, conical shade.
    fn lamp(&self, p: &mut Parts) {
        let z = self.desk_z;
        let m = &mut p.metal;
        m.with_tint(Vec3::new(0.16, 0.3, 0.28));
        let base = Vec3::new(-2.25, 0.8, z);
        m.cylinder(base, 0.42, 0.36, 0.1, 28, true);
        m.cylinder(base + Vec3::new(0.0, 0.0, 0.1), 0.06, 0.06, 1.95, 12, true);
        // Arm: a run of short cylinders from the post top to above the shade.
        let top = base + Vec3::new(0.0, 0.0, 2.05);
        let shade_top = self.lamp_pos + Vec3::new(0.0, 0.0, 0.32);
        for k in 0..12 {
            let t = k as f32 / 12.0;
            let c = top.lerp(shade_top, t);
            m.cylinder(c - Vec3::new(0.0, 0.0, 0.05), 0.05, 0.05, 0.1, 10, true);
        }
        // Shade: tilted slightly towards the book by being offset; outside metal, inside glows.
        let shade_base = self.lamp_pos - Vec3::new(0.0, 0.0, 0.08);
        m.cylinder(shade_base, 0.46, 0.16, 0.42, 32, false);
        m.cylinder(
            shade_base + Vec3::new(0.0, 0.0, 0.42),
            0.16,
            0.0,
            0.02,
            16,
            false,
        );
        m.with_tint(Vec3::ONE);
        // Inner surface of the shade + bulb glow when the lamp is on.
        p.lamp_glow.cylinder(
            shade_base + Vec3::new(0.0, 0.0, 0.01),
            0.44,
            0.15,
            0.4,
            32,
            false,
        );
        p.lamp_glow.cylinder(
            self.lamp_pos - Vec3::new(0.0, 0.0, 0.05),
            0.09,
            0.09,
            0.14,
            12,
            true,
        );
    }

    fn ceiling_fixture(&self, p: &mut Parts) {
        let c = self.ceiling_light;
        p.metal.with_tint(Vec3::splat(0.9));
        p.metal.cylinder(
            Vec3::new(c.x, c.y, self.ceiling_z - 0.08),
            0.75,
            0.75,
            0.08,
            32,
            false,
        );
        p.metal.with_tint(Vec3::ONE);
        p.ceiling_glow.cylinder(
            Vec3::new(c.x, c.y, self.ceiling_z - 0.22),
            0.7,
            0.72,
            0.14,
            32,
            true,
        );
    }

    fn chair(&self, wood: &mut Mesh, fabric: &mut Mesh) {
        let f = self.floor_z;
        let (cx, cy) = (0.0, -3.1);
        let seat = f + 1.85;
        wood.with_tint(Vec3::new(0.45, 0.3, 0.2));
        for (dx, dy) in [(-0.85, -0.8), (0.65, -0.8), (-0.85, 0.6), (0.65, 0.6)] {
            wood.cuboid(
                Vec3::new(cx + dx, cy + dy, f),
                Vec3::new(cx + dx + 0.2, cy + dy + 0.2, seat),
            );
        }
        wood.cuboid(
            Vec3::new(cx - 0.95, cy - 0.9, seat),
            Vec3::new(cx + 0.95, cy + 0.9, seat + 0.12),
        );
        // Backrest posts + rail (behind the reader).
        wood.cuboid(
            Vec3::new(cx - 0.85, cy - 0.85, seat),
            Vec3::new(cx - 0.65, cy - 0.65, seat + 2.2),
        );
        wood.cuboid(
            Vec3::new(cx + 0.65, cy - 0.85, seat),
            Vec3::new(cx + 0.85, cy - 0.65, seat + 2.2),
        );
        wood.cuboid(
            Vec3::new(cx - 0.85, cy - 0.85, seat + 1.5),
            Vec3::new(cx + 0.85, cy - 0.68, seat + 2.25),
        );
        wood.with_tint(Vec3::ONE);
        fabric.with_tint(Vec3::new(0.32, 0.42, 0.36));
        fabric.cuboid(
            Vec3::new(cx - 0.85, cy - 0.8, seat + 0.12),
            Vec3::new(cx + 0.85, cy + 0.82, seat + 0.24),
        );
        fabric.with_tint(Vec3::ONE);
    }

    fn bed(&self, wood: &mut Mesh, fabric: &mut Mesh) {
        let f = self.floor_z;
        let (x0, x1, y0, y1) = (4.4, self.x_max, -11.2, -2.6);
        wood.with_tint(Vec3::new(0.5, 0.34, 0.22));
        wood.cuboid(Vec3::new(x0, y0, f + 0.4), Vec3::new(x1, y1, f + 1.2));
        for (lx, ly) in [
            (x0, y0),
            (x1 - 0.3, y0),
            (x0, y1 - 0.3),
            (x1 - 0.3, y1 - 0.3),
        ] {
            wood.cuboid(Vec3::new(lx, ly, f), Vec3::new(lx + 0.3, ly + 0.3, f + 0.4));
        }
        wood.cuboid(Vec3::new(x0, y1 - 0.25, f), Vec3::new(x1, y1, f + 4.0)); // headboard
        wood.with_tint(Vec3::ONE);
        // Mattress, duvet, pillows.
        fabric.with_tint(Vec3::new(0.9, 0.9, 0.88));
        fabric.cuboid(
            Vec3::new(x0 + 0.05, y0 + 0.05, f + 1.2),
            Vec3::new(x1 - 0.05, y1 - 0.25, f + 2.0),
        );
        fabric.with_tint(Vec3::new(0.27, 0.36, 0.55));
        fabric.cuboid(
            Vec3::new(x0 - 0.08, y0 - 0.08, f + 1.1),
            Vec3::new(x1, y1 - 2.2, f + 2.12),
        );
        fabric.with_tint(Vec3::new(0.92, 0.9, 0.84));
        fabric.cuboid(
            Vec3::new(x0 + 0.35, y1 - 1.9, f + 2.0),
            Vec3::new(x0 + 1.95, y1 - 0.4, f + 2.5),
        );
        fabric.cuboid(
            Vec3::new(x0 + 2.15, y1 - 1.9, f + 2.0),
            Vec3::new(x1 - 0.3, y1 - 0.4, f + 2.5),
        );
        // Rug beside the bed, under the chair.
        fabric.with_tint(Vec3::new(0.55, 0.22, 0.18));
        fabric.cuboid(Vec3::new(-3.6, -7.5, f), Vec3::new(3.6, -1.7, f + 0.04));
        fabric.with_tint(Vec3::new(0.82, 0.72, 0.52));
        fabric.cuboid(
            Vec3::new(-3.2, -7.1, f + 0.04),
            Vec3::new(3.2, -2.1, f + 0.05),
        );
        fabric.with_tint(Vec3::ONE);
    }

    /// The stretch of shelf kept free for the reader's recent books.
    pub fn recent_shelf(&self) -> ShelfArea {
        let f = self.floor_z;
        let (y0, pitch) = (SHELF_Y0, (SHELF_TOP - 0.3) / SHELVES as f32);
        ShelfArea {
            x_front: self.x_min + 0.1 + 0.95,
            depth: 0.9,
            y_start: y0 + 0.16,
            y_end: y0 + RECENT_SHELF_LEN,
            z: f + 0.15 + RECENT_SHELF as f32 * pitch,
            pitch,
        }
    }

    fn bookshelf(&self, wood: &mut Mesh, books: &mut Mesh) {
        let f = self.floor_z;
        let (x0, x1, y0, y1) = (self.x_min, self.x_min + 1.3, SHELF_Y0, -3.2);
        let top = f + SHELF_TOP;
        wood.with_tint(Vec3::new(0.7, 0.52, 0.36));
        wood.cuboid(Vec3::new(x0, y0, f), Vec3::new(x1, y0 + 0.12, top));
        wood.cuboid(Vec3::new(x0, y1 - 0.12, f), Vec3::new(x1, y1, top));
        wood.cuboid(Vec3::new(x0, y0, f), Vec3::new(x0 + 0.08, y1, top));
        let shelves = SHELVES;
        let pitch = (top - f - 0.3) / shelves as f32;
        let mut seed = 17u32;
        let mut rnd = || {
            seed ^= seed << 13;
            seed ^= seed >> 17;
            seed ^= seed << 5;
            (seed % 10_000) as f32 / 10_000.0
        };
        for k in 0..=shelves {
            let z = f + 0.15 + k as f32 * pitch;
            wood.cuboid(
                Vec3::new(x0, y0 + 0.12, z - 0.08),
                Vec3::new(x1, y1 - 0.12, z),
            );
            if k == shelves {
                break;
            }
            // Books along the shelf: random widths, heights, colours, a few leaning.
            // One shelf keeps room at its start for the reader's own recent books.
            let mut y = if k == RECENT_SHELF {
                y0 + RECENT_SHELF_LEN + 0.1
            } else {
                y0 + 0.16
            };
            while y < y1 - 0.5 {
                let w = 0.12 + rnd() * 0.16;
                let h = pitch * (0.55 + rnd() * 0.3);
                let depth = 0.75 + rnd() * 0.35;
                let palette = [
                    Vec3::new(0.55, 0.12, 0.1),
                    Vec3::new(0.12, 0.25, 0.45),
                    Vec3::new(0.18, 0.38, 0.22),
                    Vec3::new(0.75, 0.6, 0.3),
                    Vec3::new(0.3, 0.2, 0.35),
                    Vec3::new(0.85, 0.82, 0.75),
                    Vec3::new(0.15, 0.15, 0.17),
                ];
                books.with_tint(palette[(rnd() * palette.len() as f32) as usize % palette.len()]);
                books.cuboid(
                    Vec3::new(x0 + 0.1, y, z),
                    Vec3::new(x0 + 0.1 + depth, y + w, z + h),
                );
                y += w + 0.01;
                if rnd() < 0.08 {
                    y += 0.35; // gap
                }
            }
        }
        wood.with_tint(Vec3::ONE);
        books.with_tint(Vec3::ONE);
    }

    /// Small props: mug, stack of books and a pencil pot on the desk, plant on the sill, door.
    fn extras(&self, p: &mut Parts) {
        let z = self.desk_z;
        p.metal.with_tint(Vec3::new(0.85, 0.83, 0.78));
        p.metal
            .cylinder(Vec3::new(1.95, -0.55, z), 0.2, 0.2, 0.42, 24, true); // mug
        p.metal.with_tint(Vec3::new(0.2, 0.22, 0.25));
        p.metal
            .cylinder(Vec3::new(2.35, 0.65, z), 0.17, 0.17, 0.5, 18, true); // pencil pot
        p.metal.with_tint(Vec3::new(0.62, 0.38, 0.25));
        p.metal.cylinder(
            Vec3::new(1.6, self.y_max + 0.05, self.window.z0),
            0.24,
            0.3,
            0.45,
            18,
            true,
        ); // plant pot
        p.metal.with_tint(Vec3::ONE);
        // Pencils.
        p.wood.with_tint(Vec3::new(1.2, 0.95, 0.3));
        for (dx, dy) in [(-0.05, 0.0), (0.05, 0.04), (0.0, -0.06)] {
            p.wood.cuboid(
                Vec3::new(2.35 + dx, 0.65 + dy, z + 0.3),
                Vec3::new(2.38 + dx, 0.68 + dy, z + 0.85),
            );
        }
        // Plant leaves.
        p.wood.with_tint(Vec3::new(0.25, 0.55, 0.22));
        for k in 0..7 {
            let a = k as f32 * 0.9;
            let c = Vec3::new(
                1.6 + a.cos() * 0.12,
                self.y_max + 0.05 + a.sin() * 0.08,
                self.window.z0 + 0.45,
            );
            p.wood.cuboid(
                c + Vec3::new(-0.05, -0.05, 0.0),
                c + Vec3::new(0.05 + a.cos() * 0.1, 0.05, 0.4 + (k % 3) as f32 * 0.18),
            );
        }
        // Stack of closed books at the back-right of the desk.
        let mut zz = z;
        for (i, col) in [
            Vec3::new(0.2, 0.3, 0.5),
            Vec3::new(0.6, 0.15, 0.12),
            Vec3::new(0.85, 0.8, 0.65),
        ]
        .iter()
        .enumerate()
        {
            let h = 0.14 + i as f32 * 0.02;
            p.fabric.with_tint(*col);
            let off = i as f32 * 0.06;
            p.fabric.cuboid(
                Vec3::new(1.45 + off, 0.35 - off, zz),
                Vec3::new(2.15 + off, 1.15 - off, zz + h),
            );
            zz += h;
        }
        p.fabric.with_tint(Vec3::ONE);
        // Door in the front wall.
        p.wood.with_tint(Vec3::new(0.6, 0.45, 0.32));
        let f = self.floor_z;
        p.wood.cuboid(
            Vec3::new(1.5, self.y_min, f),
            Vec3::new(5.0, self.y_min + 0.08, f + 8.2),
        );
        p.metal.with_tint(Vec3::new(0.75, 0.68, 0.45));
        p.metal.cuboid(
            Vec3::new(4.4, self.y_min + 0.08, f + 4.0),
            Vec3::new(4.75, self.y_min + 0.2, f + 4.12),
        );
        p.metal.with_tint(Vec3::ONE);
        p.wood.with_tint(Vec3::ONE);
    }
}

impl WindowRect {
    pub fn center(&self) -> Vec2 {
        Vec2::new((self.x0 + self.x1) * 0.5, (self.z0 + self.z1) * 0.5)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn room_contains_desk_book_and_head() {
        let r = RoomLayout::new(&BookGeometry::new(0.75, 100, 0.5));
        let (min, max) = (r.inner_min(), r.inner_max());
        for p in [Vec3::ZERO, r.head, r.lamp_pos, r.ceiling_light] {
            assert!(p.cmpge(min).all() && p.cmple(max).all(), "{p} outside room");
        }
        assert!(r.window.z0 > r.desk_z && r.window.z1 < r.ceiling_z);
        assert!(r.lamp_dir.z < -0.5, "lamp points down");
    }

    #[test]
    fn builds_all_materials_with_valid_meshes() {
        let r = RoomLayout::new(&BookGeometry::new(0.75, 100, 0.5));
        let parts = r.build();
        assert_eq!(parts.len(), RoomMaterial::ALL.len());
        for (m, mesh) in &parts {
            assert!(!mesh.indices.is_empty(), "{m:?}");
            assert!(mesh
                .indices
                .iter()
                .all(|&i| (i as usize) < mesh.vertices.len()));
            assert!(mesh.vertices.iter().all(|v| v
                .pos
                .iter()
                .chain(&v.normal)
                .all(|f| f.is_finite())));
        }
    }
}
