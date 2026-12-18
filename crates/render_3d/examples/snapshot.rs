//! Headless renderer check: draws the book offscreen at several page-turn poses and
//! writes PPM images. Handy for tuning the curl/lighting without clicking around, and
//! runs on CI machines with a software Vulkan driver (lavapipe / WARP).
//!
//! ```text
//! cargo run -p render_3d --example snapshot -- <out_dir>
//! ```

use std::f32::consts::PI;
use std::path::PathBuf;

use glam::Vec2;
use pdf_loader::{build_mip_chain, DemoRasterizer, PageImage, PageKey, Rasterizer, ResolutionTier};
use render_3d::{
    BookGeometry, BookRenderer, BookScene, Camera, CurlParams, LightingMode, LightingParams,
    PageSlot, TurnDir, TurningSheet,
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
    let mut camera = Camera::new(Vec2::new(W as f32, H as f32));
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

    let shots: Vec<(&str, LightingMode, Option<CurlParams>)> = vec![
        ("01_open", LightingMode::WarmPaper, None),
        (
            "02_lift_corner",
            LightingMode::WarmPaper,
            Some(CurlParams {
                theta: 0.25,
                dir: TurnDir::Forward,
                lift: 1.0,
                grab_v: 0.0,
            }),
        ),
        (
            "03_drag_mid",
            LightingMode::WarmPaper,
            Some(CurlParams {
                theta: 0.9,
                dir: TurnDir::Forward,
                lift: 1.0,
                grab_v: 0.1,
            }),
        ),
        (
            "04_upright",
            LightingMode::WarmPaper,
            Some(CurlParams {
                theta: PI * 0.5,
                dir: TurnDir::Forward,
                lift: 0.0,
                grab_v: 0.3,
            }),
        ),
        (
            "05_landing",
            LightingMode::WarmPaper,
            Some(CurlParams {
                theta: 2.5,
                dir: TurnDir::Forward,
                lift: 0.0,
                grab_v: 0.3,
            }),
        ),
        (
            "06_backward",
            LightingMode::WarmPaper,
            Some(CurlParams {
                theta: 2.2,
                dir: TurnDir::Backward,
                lift: 1.0,
                grab_v: 0.9,
            }),
        ),
        (
            "07_night",
            LightingMode::Night,
            Some(CurlParams {
                theta: 1.1,
                dir: TurnDir::Forward,
                lift: 0.5,
                grab_v: 0.2,
            }),
        ),
    ];

    for (name, mode, curl) in shots {
        let lighting = LightingParams::preset(mode);
        let scene = BookScene {
            camera: &camera,
            lighting: &lighting,
            geometry: geom,
            left: PageSlot::Page(1),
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
