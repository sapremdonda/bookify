//! Headless renderer check: draws the book offscreen at several page-turn poses and
//! writes PPM images. Handy for tuning the curl/lighting without clicking around, and
//! runs on CI machines with a software Vulkan driver (lavapipe / WARP).
//!
//! ```text
//! cargo run -p render_3d --example snapshot -- <out_dir>
//! ```

use std::path::PathBuf;

use glam::{Vec2, Vec3};
use pdf_loader::{build_mip_chain, DemoRasterizer, PageImage, PageKey, Rasterizer, ResolutionTier};
use render_3d::{
    BookGeometry, BookRenderer, BookScene, Camera, CameraMode, CurlParams, EnvSettings,
    Environment, MarkKind, PageMark, PageSlot, Ribbon, RibbonPlace, RoomLayout, ShelfBook, TurnDir,
    TurningSheet, Weather,
};

const W: u32 = 1280;
const H: u32 = 800;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

fn main() {
    let out = PathBuf::from(
        std::env::args()
            .nth(1)
            .unwrap_or_else(|| "snapshots".into()),
    );
    std::fs::create_dir_all(&out).unwrap();

    let instance =
        wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle_from_env());
    let adapter =
        pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("no GPU adapter (install a Vulkan driver, e.g. mesa lavapipe)");
    println!("adapter: {:?}", adapter.get_info().name);
    let (device, queue) =
        pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();

    let mut renderer = BookRenderer::new(&device, &queue, FORMAT, 4, 256 << 20);

    // Feed a few demo pages through the same upload path the app uses.
    let mut raster = DemoRasterizer::new(40);
    raster.open(1, "demo.pdf".as_ref()).unwrap();
    for page in 0..6 {
        let img = raster.render(page, ResolutionTier(1).height_px()).unwrap();
        let page_img = PageImage {
            doc: 1,
            key: PageKey {
                page,
                tier: ResolutionTier(1),
            },
            width: img.width,
            height: img.height,
            mips: build_mip_chain(img.rgba, img.width, img.height),
        };
        renderer.upload_page(&device, &queue, &page_img);
    }

    let geom = BookGeometry::new(DemoRasterizer::ASPECT, 40, 0.3);
    let room = RoomLayout::new(&geom);
    let mut camera = Camera::new(Vec2::new(W as f32, H as f32));
    camera.set_bounds(room.inner_min(), room.inner_max());
    camera.set_head(room.head);
    camera.frame_book(geom.cover_half_extents());
    camera.snap();

    let target = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("snapshot"),
        size: wgpu::Extent3d {
            width: W,
            height: H,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let view = target.create_view(&Default::default());
    let readback = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: (W * H * 4) as u64,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });

    let turning = |theta| {
        Some(CurlParams {
            theta,
            dir: TurnDir::Forward,
            lift: 0.4,
            grab_v: 0.2,
        })
    };
    #[derive(Clone, Copy)]
    enum Pose {
        Read,
        Orbit(f32, f32, f32),
        Look(f32, f32),
    }
    type Shot = (
        &'static str,
        f32,
        Weather,
        bool,
        bool,
        Pose,
        Option<CurlParams>,
    );
    // (name, hour, weather, lamp, ceiling, camera pose, turning page)
    let shots: Vec<Shot> = vec![
        (
            "01_read_afternoon",
            15.0,
            Weather::Clear,
            true,
            false,
            Pose::Read,
            None,
        ),
        (
            "02_turn_night_lamp",
            23.0,
            Weather::Clear,
            true,
            false,
            Pose::Read,
            turning(1.0),
        ),
        (
            "03_orbit_desk_window",
            10.0,
            Weather::Clear,
            false,
            false,
            Pose::Orbit(0.0, 1.25, 7.0),
            None,
        ),
        (
            "04_look_window_sunset",
            17.4,
            Weather::Clear,
            true,
            false,
            Pose::Look(0.0, 0.05),
            None,
        ),
        (
            "05_look_window_rain",
            14.0,
            Weather::Rain,
            true,
            false,
            Pose::Look(0.0, 0.1),
            None,
        ),
        (
            "06_look_window_snow_night",
            21.5,
            Weather::Snow,
            true,
            false,
            Pose::Look(0.15, 0.1),
            None,
        ),
        (
            "07_look_room_ceiling_light",
            20.0,
            Weather::Cloudy,
            true,
            true,
            Pose::Look(2.6, -0.25),
            None,
        ),
        (
            "08_look_shelf_morning",
            8.0,
            Weather::Clear,
            false,
            false,
            Pose::Look(-2.0, -0.15),
            None,
        ),
        (
            "09_storm_flash",
            21.0,
            Weather::Storm,
            true,
            false,
            Pose::Look(0.0, 0.1),
            None,
        ),
        (
            "13_autumn_window",
            16.0,
            Weather::Cloudy,
            true,
            false,
            Pose::Look(0.0, 0.05),
            None,
        ),
        (
            "14_winter_window_night_rain",
            19.5,
            Weather::Rain,
            true,
            false,
            Pose::Look(0.0, 0.05),
            None,
        ),
        (
            "15_winter_snow_noon",
            12.0,
            Weather::Snow,
            true,
            false,
            Pose::Look(0.0, 0.05),
            None,
        ),
        (
            "t_library_window",
            21.0,
            Weather::Clear,
            true,
            true,
            Pose::Look(0.0, 0.05),
            None,
        ),
        (
            "t_library_room",
            21.0,
            Weather::Clear,
            true,
            true,
            Pose::Look(2.4, -0.2),
            None,
        ),
        (
            "t_cafe_window",
            20.0,
            Weather::Rain,
            true,
            true,
            Pose::Look(0.0, 0.05),
            None,
        ),
        (
            "t_cafe_room",
            20.0,
            Weather::Rain,
            true,
            true,
            Pose::Look(2.4, -0.2),
            None,
        ),
        (
            "t_cabin_window",
            19.0,
            Weather::Snow,
            true,
            true,
            Pose::Look(0.0, 0.05),
            None,
        ),
        (
            "t_cabin_room",
            19.0,
            Weather::Snow,
            true,
            true,
            Pose::Look(2.4, -0.2),
            None,
        ),
        (
            "t_train_window",
            13.0,
            Weather::Clear,
            true,
            true,
            Pose::Look(0.0, 0.05),
            None,
        ),
        (
            "t_train_room",
            13.0,
            Weather::Clear,
            true,
            true,
            Pose::Look(2.4, -0.2),
            None,
        ),
        (
            "11_closed_book",
            15.0,
            Weather::Clear,
            true,
            false,
            Pose::Orbit(0.0, 0.9, 3.2),
            None,
        ),
        (
            "12_cover_opening",
            15.0,
            Weather::Clear,
            true,
            false,
            Pose::Orbit(0.5, 0.6, 3.6),
            None,
        ),
        (
            "10_orbit_side_noon",
            12.5,
            Weather::Cloudy,
            true,
            false,
            Pose::Orbit(-1.1, 1.0, 6.0),
            None,
        ),
    ];

    // Sample marks on page 2 (the right page in the reading shots) and page 1.
    let mut marks = std::collections::HashMap::new();
    marks.insert(
        2u32,
        vec![
            PageMark {
                rect: [0.12, 0.245, 0.88, 0.262],
                color: [1.0, 0.9, 0.35],
                kind: MarkKind::Highlight,
            },
            PageMark {
                rect: [0.12, 0.267, 0.6, 0.284],
                color: [1.0, 0.9, 0.35],
                kind: MarkKind::Highlight,
            },
            PageMark {
                rect: [0.3, 0.42, 0.45, 0.437],
                color: [1.0, 0.62, 0.25],
                kind: MarkKind::Search,
            },
            PageMark {
                rect: [0.12, 0.55, 0.7, 0.57],
                color: [0.45, 0.65, 1.0],
                kind: MarkKind::Selection,
            },
            PageMark {
                rect: [0.66, 0.03, 0.9, 0.17],
                color: [1.0, 0.93, 0.55],
                kind: MarkKind::Sticky,
            },
        ],
    );
    marks.insert(
        1u32,
        vec![PageMark {
            rect: [0.12, 0.3, 0.88, 0.317],
            color: [0.6, 1.0, 0.6],
            kind: MarkKind::Highlight,
        }],
    );
    let ribbons = [
        Ribbon {
            color: Vec3::new(0.55, 0.05, 0.06),
            place: RibbonPlace::OnRight,
        },
        Ribbon {
            color: Vec3::new(0.06, 0.16, 0.45),
            place: RibbonPlace::InLeft(0.4),
        },
        Ribbon {
            color: Vec3::new(0.08, 0.32, 0.12),
            place: RibbonPlace::InRight(0.6),
        },
    ];
    let shelf: Vec<ShelfBook> = (0..9)
        .map(|i| ShelfBook {
            color: [
                Vec3::new(0.62, 0.1, 0.08),
                Vec3::new(0.9, 0.85, 0.7),
                Vec3::new(0.1, 0.2, 0.5),
            ][i % 3],
            thickness: (i as f32 * 0.37) % 1.0,
            height: (i as f32 * 0.61) % 1.0,
        })
        .collect();
    for (name, hour, weather, lamp_on, ceiling_on, pose, curl) in shots {
        let cover_angle = if name.contains("closed") {
            std::f32::consts::PI
        } else if name.contains("opening") {
            2.0
        } else {
            0.0
        };
        let closed = cover_angle > 0.0;
        let theme = render_3d::room::RoomTheme::ALL
            .into_iter()
            .find(|t| name.contains(t.key()))
            .filter(|_| name.starts_with("t_"))
            .unwrap_or_default();
        let theme_room = room.with_theme(theme);
        camera.set_bounds(theme_room.inner_min(), theme_room.inner_max());
        let settings = EnvSettings {
            follow_clock: false,
            hour,
            weather,
            lamp_on,
            ceiling_on,
            season: if name.contains("autumn") {
                render_3d::SeasonSetting::Autumn
            } else if name.contains("winter") {
                render_3d::SeasonSetting::Winter
            } else {
                render_3d::SeasonSetting::Summer
            },
            ..Default::default()
        };
        let mut env = Environment::new(settings, hour);
        for _ in 0..30 {
            env.update(1.0 / 30.0);
        }
        let mut params = *env.params();
        params.time = 12.3;
        if weather == Weather::Storm {
            params.flash = 0.8;
        }
        camera.reset();
        match pose {
            Pose::Read => {}
            Pose::Orbit(yaw, pitch, dist) => {
                camera.rotate_pixels(Vec2::new(-yaw / 0.005, (pitch - 0.30) / 0.004));
                camera.zoom_at(dist / 2.0, Vec2::new(W as f32 / 2.0, H as f32 / 2.0));
            }
            Pose::Look(yaw, pitch) => {
                camera.set_mode(CameraMode::LookAround);
                camera.set_look(yaw, pitch);
            }
        }
        camera.snap();
        let scene = BookScene {
            marks: &marks,
            camera: &camera,
            env: &params,
            room: &theme_room,
            geometry: if closed {
                BookGeometry::new(DemoRasterizer::ASPECT, 40, 0.0)
            } else {
                geom
            },
            cover_angle,
            cover_color: closed.then(|| Vec3::new(0.12, 0.22, 0.4)),
            cover_art: Some(1),
            wear: if name.starts_with("01") || closed {
                0.8
            } else {
                0.0
            },
            ribbons: if closed { &[] } else { &ribbons },
            shelf: &shelf,
            cat: Some(0.0),
            steam: 1.0,
            left: if closed {
                PageSlot::Endpaper
            } else {
                PageSlot::Page(1)
            },
            right: if curl.is_some() {
                PageSlot::Page(4)
            } else {
                PageSlot::Page(2)
            },
            turning: curl.map(|curl| TurningSheet {
                front: PageSlot::Page(2),
                back: PageSlot::Page(3),
                curl,
            }),
        };
        let mut encoder = device.create_command_encoder(&Default::default());
        renderer.render(&device, &queue, &mut encoder, &view, (W, H), &scene);
        encoder.copy_texture_to_buffer(
            target.as_image_copy(),
            wgpu::TexelCopyBufferInfo {
                buffer: &readback,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(W * 4),
                    rows_per_image: Some(H),
                },
            },
            wgpu::Extent3d {
                width: W,
                height: H,
                depth_or_array_layers: 1,
            },
        );
        queue.submit([encoder.finish()]);
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, |r| r.expect("map"));
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        {
            let data = readback.slice(..).get_mapped_range().expect("mapped range");
            let mut ppm = format!("P6\n{W} {H}\n255\n").into_bytes();
            ppm.extend(data.chunks(4).flat_map(|p| [p[0], p[1], p[2]]));
            let path = out.join(format!("{name}.ppm"));
            std::fs::write(&path, ppm).unwrap();
            println!("wrote {}", path.display());
        }
        readback.unmap();
    }
}
