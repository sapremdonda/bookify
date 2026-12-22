//! wgpu pipeline + per-frame drawing of the book scene.

use std::f32::consts::PI;

use bytemuck::{Pod, Zeroable};
use glam::{Vec3, Vec4};
use pdf_loader::PageImage;
use wgpu::util::DeviceExt;

use crate::camera::Camera;
use crate::environment::{v4, EnvParams};
use crate::geometry::{
    build_block_walls, build_page_surface, build_turning_page, BookGeometry, CurlParams, Footprint,
    Mesh, Side, Vertex,
};
use crate::life::{build_cat, build_steam};
use crate::props::{
    build_back_cover, build_front_cover, build_ribbons, build_shelf, Ribbon, ShelfBook,
};
use crate::room::{RoomLayout, RoomMaterial};
use crate::texture_cache::{TextureCache, PAGE_FORMAT};

pub const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;

/// What should appear on a page surface.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PageSlot {
    /// A PDF page (shows plain paper until its texture arrives).
    Page(u32),
    /// Blank paper.
    Blank,
    /// Inside of the cover (coloured endpaper).
    Endpaper,
}

impl PageSlot {
    pub fn from_page(page: Option<u32>) -> Self {
        page.map_or(PageSlot::Endpaper, PageSlot::Page)
    }
}

#[derive(Debug, Clone, Copy)]
pub struct TurningSheet {
    pub front: PageSlot,
    pub back: PageSlot,
    pub curl: CurlParams,
}

/// Everything the renderer needs for one frame.
pub struct BookScene<'a> {
    pub camera: &'a Camera,
    pub env: &'a EnvParams,
    pub room: &'a RoomLayout,
    pub geometry: BookGeometry,
    pub left: PageSlot,
    pub right: PageSlot,
    pub turning: Option<TurningSheet>,
    /// Marks to draw on each PDF page (highlights, search hits, selection, sticky notes).
    pub marks: &'a std::collections::HashMap<u32, Vec<PageMark>>,
    /// Front cover: 0 lying open … π closed over the right-hand pages.
    pub cover_angle: f32,
    /// Cover cloth colour (else the environment's default).
    pub cover_color: Option<Vec3>,
    /// Page printed on the front cover (the book's first page).
    pub cover_art: Option<u32>,
    /// 0 new … 1 well-read: scuffed cover corners, yellowed page edges.
    pub wear: f32,
    pub ribbons: &'a [Ribbon],
    /// Recent books on the shelf.
    pub shelf: &'a [ShelfBook],
    /// The cat on the windowsill (purring 0..1), if it's in the room.
    pub cat: Option<f32>,
    /// How hot the tea in the mug is, 0..1 (steam).
    pub steam: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Globals {
    view_proj: [[f32; 4]; 4],
    camera_pos: [f32; 4],
    sun_dir: [f32; 4],
    sun_color: [f32; 4],
    sky_zenith: [f32; 4],
    sky_horizon: [f32; 4],
    weather: [f32; 4],
    ambient: [f32; 4],
    window_light: [f32; 4],
    window_rect: [f32; 4],
    window_misc: [f32; 4],
    lamp_pos: [f32; 4],
    lamp_color: [f32; 4],
    lamp_dir: [f32; 4],
    ceil_pos: [f32; 4],
    ceil_color: [f32; 4],
    paper_tint: [f32; 4],
    shadow_rows: [f32; 4],
    shadow_params: [f32; 4],
    book_extent: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct ObjectUniform {
    color: [f32; 4],
    params: [f32; 4],
    /// x: marks on the front face, y: marks on the back face (after the front ones).
    counts: [f32; 4],
    marks: [[f32; 4]; MAX_MARKS],
    mark_colors: [[f32; 4]; MAX_MARKS],
}

/// Most marks (highlights, search hits, sticky notes…) drawn on one page object.
pub const MAX_MARKS: usize = 64;

/// Something drawn on a page: a highlight, a search match, the live selection or a
/// sticky note. `rect` is in page coordinates (0..1, y from the top).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageMark {
    pub rect: [f32; 4],
    pub color: [f32; 3],
    pub kind: MarkKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MarkKind {
    /// Highlighter ink (multiplied into the paper).
    Highlight = 0,
    /// A search match.
    Search = 1,
    /// Text being selected right now.
    Selection = 2,
    /// A sticky note stuck on the page.
    Sticky = 3,
}

const MAT_PAPER: f32 = 0.0;
const MAT_COVER: f32 = 1.0;
const MAT_EDGES: f32 = 2.0;

/// A vertex/index buffer pair that grows on demand and is rewritten when geometry changes.
struct DynamicMesh {
    label: &'static str,
    vbuf: wgpu::Buffer,
    ibuf: wgpu::Buffer,
    v_cap: usize,
    i_cap: usize,
    index_count: u32,
}

impl DynamicMesh {
    fn new(device: &wgpu::Device, label: &'static str) -> Self {
        let (v_cap, i_cap) = (64, 96);
        Self {
            label,
            vbuf: Self::buffer(
                device,
                label,
                v_cap * size_of::<Vertex>(),
                wgpu::BufferUsages::VERTEX,
            ),
            ibuf: Self::buffer(device, label, i_cap * 4, wgpu::BufferUsages::INDEX),
            v_cap,
            i_cap,
            index_count: 0,
        }
    }

    fn buffer(
        device: &wgpu::Device,
        label: &str,
        size: usize,
        usage: wgpu::BufferUsages,
    ) -> wgpu::Buffer {
        device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: size as u64,
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }

    fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, mesh: &Mesh) {
        if mesh.vertices.len() > self.v_cap {
            self.v_cap = mesh.vertices.len().next_power_of_two();
            self.vbuf = Self::buffer(
                device,
                self.label,
                self.v_cap * size_of::<Vertex>(),
                wgpu::BufferUsages::VERTEX,
            );
        }
        if mesh.indices.len() > self.i_cap {
            self.i_cap = mesh.indices.len().next_power_of_two();
            self.ibuf = Self::buffer(
                device,
                self.label,
                self.i_cap * 4,
                wgpu::BufferUsages::INDEX,
            );
        }
        queue.write_buffer(&self.vbuf, 0, bytemuck::cast_slice(&mesh.vertices));
        queue.write_buffer(&self.ibuf, 0, bytemuck::cast_slice(&mesh.indices));
        self.index_count = mesh.indices.len() as u32;
    }

    fn draw<'a>(&'a self, pass: &mut wgpu::RenderPass<'a>) {
        if self.index_count == 0 {
            return;
        }
        pass.set_vertex_buffer(0, self.vbuf.slice(..));
        pass.set_index_buffer(self.ibuf.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(0..self.index_count, 0, 0..1);
    }
}

struct DrawObject {
    buffer: wgpu::Buffer,
    bind_group: wgpu::BindGroup,
}

impl DrawObject {
    fn new(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, label: &str) -> Self {
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: size_of::<ObjectUniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some(label),
            layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: buffer.as_entire_binding(),
            }],
        });
        Self { buffer, bind_group }
    }

    fn set(&self, queue: &wgpu::Queue, color: glam::Vec3, params: Vec4) {
        self.set_marks(queue, color, params, &[], &[]);
    }

    fn set_marks(
        &self,
        queue: &wgpu::Queue,
        color: glam::Vec3,
        params: Vec4,
        front: &[PageMark],
        back: &[PageMark],
    ) {
        let mut u = ObjectUniform {
            color: color.extend(1.0).into(),
            params: params.into(),
            counts: [0.0; 4],
            marks: [[0.0; 4]; MAX_MARKS],
            mark_colors: [[0.0; 4]; MAX_MARKS],
        };
        let nf = front.len().min(MAX_MARKS);
        let nb = back.len().min(MAX_MARKS - nf);
        for (i, m) in front[..nf].iter().chain(&back[..nb]).enumerate() {
            u.marks[i] = m.rect;
            u.mark_colors[i] = [m.color[0], m.color[1], m.color[2], m.kind as u32 as f32];
        }
        u.counts = [nf as f32, nb as f32, 0.0, 0.0];
        queue.write_buffer(&self.buffer, 0, bytemuck::bytes_of(&u));
    }
}

struct Targets {
    depth: wgpu::TextureView,
    msaa: Option<wgpu::TextureView>,
    size: (u32, u32),
    samples: u32,
}

pub struct BookRenderer {
    /// (MSAA samples, pipeline) for each supported level.
    pipelines: Vec<(u32, wgpu::RenderPipeline)>,
    /// Blended effect pipelines (steam), per MSAA level.
    fx_pipelines: Vec<(u32, wgpu::RenderPipeline)>,
    globals_buf: wgpu::Buffer,
    globals_bg: wgpu::BindGroup,
    textures: TextureCache,
    blank_bg: wgpu::BindGroup,
    endpaper_bg: wgpu::BindGroup,

    obj_cover: DrawObject,
    obj_edges: DrawObject,
    obj_left: DrawObject,
    obj_right: DrawObject,
    obj_turning: DrawObject,
    obj_front: DrawObject,
    obj_art: DrawObject,
    obj_ribbons: DrawObject,
    obj_shelf: DrawObject,
    obj_cat: DrawObject,
    obj_steam: DrawObject,

    mesh_cover: DynamicMesh,
    mesh_walls: DynamicMesh,
    mesh_left: DynamicMesh,
    mesh_right: DynamicMesh,
    mesh_turning: DynamicMesh,
    mesh_front: DynamicMesh,
    mesh_art: DynamicMesh,
    mesh_endpaper: DynamicMesh,
    /// An empty mesh, for props that are hidden this frame.
    mesh_art_none: DynamicMesh,
    mesh_ribbons: DynamicMesh,
    mesh_shelf: DynamicMesh,
    mesh_cat: DynamicMesh,
    mesh_steam: DynamicMesh,
    steam_room: Option<RoomLayout>,
    /// What the dynamic prop meshes were last built from.
    front_key: Option<(BookGeometry, u32)>,
    ribbons_key: Option<(BookGeometry, Vec<Ribbon>)>,
    shelf_key: Option<(RoomLayout, Vec<ShelfBook>)>,
    turning_visible: bool,
    /// Room surfaces, one draw per material (built once).
    room: Vec<(RoomMaterial, DrawObject, DynamicMesh)>,
    room_layout: Option<RoomLayout>,

    static_geometry: Option<BookGeometry>,
    scratch: Mesh,
    surface_format: wgpu::TextureFormat,
    sample_count: u32,
    detail: f32,
    targets: Option<Targets>,
}

fn solid_texture(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    rgba: [u8; 4],
    label: &str,
) -> wgpu::BindGroup {
    let texture = device.create_texture_with_data(
        queue,
        &wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: 1,
                height: 1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: PAGE_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        },
        wgpu::util::TextureDataOrder::LayerMajor,
        &rgba,
    );
    let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(label),
        layout,
        entries: &[wgpu::BindGroupEntry {
            binding: 0,
            resource: wgpu::BindingResource::TextureView(&view),
        }],
    })
}

impl BookRenderer {
    /// `sample_count` is the MSAA level (1 or 4 are universally supported).
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        surface_format: wgpu::TextureFormat,
        sample_count: u32,
        texture_budget_bytes: usize,
    ) -> Self {
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("book.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/book.wgsl").into()),
        });

        let uniform_entry = |binding, visibility| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("globals"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });
        let object_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("object"),
            entries: &[uniform_entry(0, wgpu::ShaderStages::FRAGMENT)],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("page texture"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });

        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("book"),
            bind_group_layouts: &[
                Some(&globals_layout),
                Some(&object_layout),
                Some(&texture_layout),
                Some(&texture_layout),
            ],
            immediate_size: 0,
        });

        // One pipeline per MSAA level we may switch to (quality settings change it live).
        let make = |samples: u32,
                    fs: &'static str,
                    blend: Option<wgpu::BlendState>,
                    depth_write: bool| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some(fs),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x3, 1 => Float32x3, 2 => Float32x2, 3 => Float32x4],
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleList,
                front_face: wgpu::FrontFace::Ccw,
                // Pages are two-sided; the shader picks front/back texture via `front_facing`.
                cull_mode: None,
                ..Default::default()
            },
            depth_stencil: Some(wgpu::DepthStencilState {
                format: DEPTH_FORMAT,
                depth_write_enabled: Some(depth_write),
                depth_compare: Some(wgpu::CompareFunction::Less),
                stencil: Default::default(),
                bias: Default::default(),
            }),
            multisample: wgpu::MultisampleState { count: samples, ..Default::default() },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some(fs),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: surface_format,
                    blend,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        })
        };
        let make_pipeline = |samples: u32| make(samples, "fs_main", None, true);
        // See-through effects (steam): blended, and they don't hide what's behind.
        let make_fx = |samples: u32| {
            make(
                samples,
                "fs_steam",
                Some(wgpu::BlendState::ALPHA_BLENDING),
                false,
            )
        };
        let mut pipelines = vec![(1, make_pipeline(1))];
        let mut fx_pipelines = vec![(1, make_fx(1))];
        if sample_count > 1 {
            pipelines.push((sample_count, make_pipeline(sample_count)));
            fx_pipelines.push((sample_count, make_fx(sample_count)));
        }

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("page sampler"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            // Pages are seen at grazing angles mid-turn; anisotropic filtering keeps text crisp.
            anisotropy_clamp: 16,
            ..Default::default()
        });
        let globals_buf = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("globals"),
            contents: bytemuck::bytes_of(&Globals::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let globals_bg = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("globals"),
            layout: &globals_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: globals_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
            ],
        });

        let blank_bg = solid_texture(
            device,
            queue,
            &texture_layout,
            [255, 255, 255, 255],
            "blank paper",
        );
        let endpaper_bg = solid_texture(
            device,
            queue,
            &texture_layout,
            [120, 128, 112, 255],
            "endpaper",
        );

        let obj = |label| DrawObject::new(device, &object_layout, label);
        let mesh = |label| DynamicMesh::new(device, label);
        Self {
            pipelines,
            fx_pipelines,
            globals_buf,
            globals_bg,
            textures: TextureCache::new(texture_layout, texture_budget_bytes),
            blank_bg,
            endpaper_bg,
            obj_cover: obj("cover"),
            obj_edges: obj("edges"),
            obj_left: obj("left page"),
            obj_right: obj("right page"),
            obj_turning: obj("turning page"),
            obj_front: obj("front cover"),
            obj_art: obj("cover art"),
            obj_ribbons: obj("ribbons"),
            obj_shelf: obj("shelf books"),
            obj_cat: obj("cat"),
            obj_steam: obj("steam"),
            mesh_cover: mesh("cover"),
            mesh_walls: mesh("walls"),
            mesh_left: mesh("left page"),
            mesh_right: mesh("right page"),
            mesh_turning: mesh("turning page"),
            mesh_front: mesh("front cover"),
            mesh_art: mesh("cover art"),
            mesh_endpaper: mesh("endpaper"),
            mesh_art_none: mesh("nothing"),
            mesh_ribbons: mesh("ribbons"),
            mesh_shelf: mesh("shelf books"),
            mesh_cat: mesh("cat"),
            mesh_steam: mesh("steam"),
            steam_room: None,
            front_key: None,
            ribbons_key: None,
            shelf_key: None,
            turning_visible: false,
            room: RoomMaterial::ALL
                .iter()
                .map(|m| {
                    (
                        *m,
                        DrawObject::new(device, &object_layout, "room"),
                        DynamicMesh::new(device, "room"),
                    )
                })
                .collect(),
            room_layout: None,
            static_geometry: None,
            scratch: Mesh::default(),
            surface_format,
            sample_count,
            detail: 2.0,
            targets: None,
        }
    }

    /// Switch anti-aliasing (1 = off). Falls back to off if the level isn't supported.
    pub fn set_msaa(&mut self, samples: u32) {
        self.sample_count = if self.pipelines.iter().any(|(n, _)| *n == samples) {
            samples
        } else {
            1
        };
    }

    /// Shader detail 0..2 (see `QualityLevel::shader_detail`).
    pub fn set_detail(&mut self, detail: f32) {
        self.detail = detail;
    }

    pub fn textures(&self) -> &TextureCache {
        &self.textures
    }

    pub fn upload_page(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        img: &PageImage,
    ) -> bool {
        self.textures.upload(device, queue, img)
    }

    /// Drop all page textures (call when another book is opened).
    pub fn clear_pages(&mut self) {
        self.textures.clear();
    }

    fn ensure_targets(&mut self, device: &wgpu::Device, size: (u32, u32)) {
        if self
            .targets
            .as_ref()
            .is_some_and(|t| t.size == size && t.samples == self.sample_count)
        {
            return;
        }
        let tex = |label, format, samples| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: size.0,
                        height: size.1,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: samples,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                    view_formats: &[],
                })
                .create_view(&wgpu::TextureViewDescriptor::default())
        };
        self.targets = Some(Targets {
            depth: tex("depth", DEPTH_FORMAT, self.sample_count),
            msaa: (self.sample_count > 1)
                .then(|| tex("msaa color", self.surface_format, self.sample_count)),
            size,
            samples: self.sample_count,
        });
    }

    fn rebuild_static(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        geom: &BookGeometry,
        room: &RoomLayout,
    ) {
        if self.room_layout.as_ref() != Some(room) {
            let parts = room.build();
            for (mat, _, mesh) in &mut self.room {
                let built = parts.iter().find(|(m, _)| m == mat).map(|(_, mesh)| mesh);
                mesh.upload(device, queue, built.unwrap_or(&Mesh::default()));
            }
            self.room_layout = Some(*room);
        }
        if self.static_geometry.as_ref() == Some(geom) {
            return;
        }
        let m = &mut self.scratch;
        build_back_cover(geom, m);
        self.mesh_cover.upload(device, queue, m);
        build_block_walls(geom, m);
        self.mesh_walls.upload(device, queue, m);
        build_page_surface(geom, Side::Left, m);
        self.mesh_left.upload(device, queue, m);
        build_page_surface(geom, Side::Right, m);
        self.mesh_right.upload(device, queue, m);
        self.static_geometry = Some(*geom);
    }

    fn write_globals(
        &self,
        queue: &wgpu::Queue,
        scene: &BookScene<'_>,
        footprint: Option<(Footprint, f32)>,
    ) {
        let e = scene.env;
        let r = scene.room;
        let g = &scene.geometry;
        let eye = scene.camera.eye();
        let (shadow_rows, shadow_params) = match footprint {
            Some((fp, theta)) => {
                // No shadow when the sheet is flat on either side; strongest mid-turn.
                let strength =
                    0.5 * smoothstep(0.0, 0.25, theta) * smoothstep(0.0, 0.25, PI - theta);
                let softness = 0.03 + 0.25 * fp.max_height;
                // Shift the footprint away from the dominant light (the desk lamp, top-left).
                let away = (Vec3::ZERO - r.lamp_pos).truncate().normalize_or_zero();
                let shift = away.x * fp.max_height * 0.25;
                let rr = fp.rows;
                (
                    [rr[0] + shift, rr[1] + shift, rr[2] + shift, rr[3] + shift],
                    [strength, softness, g.page_h, g.page_w],
                )
            }
            None => ([0.0; 4], [0.0, 0.1, g.page_h, g.page_w]),
        };
        let ext = g.cover_half_extents();
        let w = &r.window;
        let globals = Globals {
            view_proj: scene.camera.view_proj().to_cols_array_2d(),
            camera_pos: v4(eye, e.time),
            sun_dir: v4(e.sun_dir, e.night),
            sun_color: v4(e.sun_color, e.flash),
            sky_zenith: v4(e.sky_zenith, e.cloud),
            sky_horizon: v4(e.sky_horizon, e.fog),
            weather: [e.rain, e.snow, e.season, e.ground_snow],
            ambient: v4(e.ambient, 0.55),
            window_light: v4(e.window_light, r.theme.id()),
            window_rect: [w.x0, w.x1, w.z0, w.z1],
            window_misc: [w.y, exposure(e, r), self.detail, e.dark_ink],
            lamp_pos: v4(r.lamp_pos, e.lamp),
            lamp_color: v4(e.lamp_color, 4.5),
            lamp_dir: v4(r.lamp_dir, 0.55),
            ceil_pos: v4(r.ceiling_light, e.ceiling),
            ceil_color: v4(e.ceiling_color, 9.0),
            paper_tint: v4(e.paper_tint, e.contrast),
            shadow_rows,
            shadow_params,
            book_extent: [
                ext.x,
                ext.y,
                r.floor_z,
                (scene.cover_angle / PI).clamp(0.0, 1.0),
            ],
        };
        queue.write_buffer(&self.globals_buf, 0, bytemuck::bytes_of(&globals));
    }

    /// Update buffers and record the 3D pass into `encoder`, rendering to `target`
    /// (the swap-chain view). The pass clears the target; draw UI afterwards.
    pub fn render(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::TextureView,
        target_size: (u32, u32),
        scene: &BookScene<'_>,
    ) {
        self.ensure_targets(device, target_size);
        self.rebuild_static(device, queue, &scene.geometry, scene.room);

        let footprint = scene.turning.map(|t| {
            let fp = build_turning_page(&scene.geometry, &t.curl, &mut self.scratch);
            self.mesh_turning.upload(device, queue, &self.scratch);
            (fp, t.curl.theta)
        });
        self.turning_visible = footprint.is_some();
        self.write_globals(queue, scene, footprint);
        self.update_props(device, queue, scene);

        let e = scene.env;
        let paper = Vec4::new(MAT_PAPER, 1.0, 0.97, 0.0);
        for (mat, obj, _) in &self.room {
            let color = if *mat == RoomMaterial::Desk {
                e.desk_color
            } else {
                Vec3::ONE
            };
            obj.set(queue, color, Vec4::new(mat.id(), 0.0, 1.0, 0.0));
        }
        let wear = scene.wear.clamp(0.0, 1.0);
        let cover_color = scene.cover_color.unwrap_or(e.cover_color);
        let cover_params = Vec4::new(MAT_COVER, 0.0, 1.0, wear);
        self.obj_cover.set(queue, cover_color, cover_params);
        self.obj_front.set(queue, cover_color, cover_params);
        // Art: paper material, drawn as printed (no paper tint, ink mode or marks).
        self.obj_art
            .set(queue, Vec3::ONE, Vec4::new(MAT_PAPER, 0.0, 1.0, 1.0));
        self.obj_ribbons
            .set(queue, Vec3::ONE, Vec4::new(MAT_COVER, 0.0, 1.0, 0.0));
        self.obj_shelf
            .set(queue, Vec3::ONE, Vec4::new(MAT_COVER, 0.0, 1.0, 0.0));
        self.obj_cat
            .set(queue, Vec3::ONE, Vec4::new(MAT_COVER, 0.0, 1.0, 0.0));
        self.obj_steam.set(
            queue,
            Vec3::ONE,
            Vec4::new(MAT_PAPER, 0.0, 1.0, scene.steam.clamp(0.0, 1.0)),
        );
        // Page edges yellow a little with use.
        let edges = Vec3::new(0.93, 0.9, 0.83).lerp(Vec3::new(0.84, 0.76, 0.6), wear * 0.8);
        self.obj_edges
            .set(queue, edges, Vec4::new(MAT_EDGES, 0.0, 1.0, 0.0));
        let marks_for = |slot: PageSlot| -> &[PageMark] {
            match slot {
                PageSlot::Page(p) => scene.marks.get(&p).map_or(&[][..], |v| v.as_slice()),
                _ => &[],
            }
        };
        self.obj_left
            .set_marks(queue, glam::Vec3::ONE, paper, marks_for(scene.left), &[]);
        self.obj_right
            .set_marks(queue, glam::Vec3::ONE, paper, marks_for(scene.right), &[]);
        let (tf, tb) = scene.turning.map_or((&[][..], &[][..]), |t| {
            (marks_for(t.front), marks_for(t.back))
        });
        self.obj_turning.set_marks(
            queue,
            glam::Vec3::ONE,
            Vec4::new(MAT_PAPER, 0.0, 0.97, 0.0),
            tf,
            tb,
        );

        // Touch every texture we are about to bind so the LRU keeps them resident.
        let slots = [
            scene.cover_art.map(PageSlot::Page),
            Some(scene.left),
            Some(scene.right),
            scene.turning.map(|t| t.front),
            scene.turning.map(|t| t.back),
        ];
        for slot in slots.into_iter().flatten() {
            if let PageSlot::Page(p) = slot {
                self.textures.get(p);
            }
        }

        let targets = self.targets.as_ref().expect("targets");
        let bg = Vec3::ZERO;
        let (view, resolve) = match &targets.msaa {
            Some(msaa) => (msaa, Some(target)),
            None => (target, None),
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("book"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: resolve,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: bg.x as f64,
                        g: bg.y as f64,
                        b: bg.z as f64,
                        a: 1.0,
                    }),
                    // The MSAA buffer is only needed until it is resolved.
                    store: if resolve.is_some() {
                        wgpu::StoreOp::Discard
                    } else {
                        wgpu::StoreOp::Store
                    },
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &targets.depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        let pipeline = self
            .pipelines
            .iter()
            .find(|(n, _)| *n == self.sample_count)
            .map(|(_, p)| p)
            .unwrap_or(&self.pipelines[0].1);
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.globals_bg, &[]);

        let tex = |slot: PageSlot| -> &wgpu::BindGroup {
            match slot {
                PageSlot::Page(p) => self.textures_peek(p).unwrap_or(&self.blank_bg),
                PageSlot::Blank => &self.blank_bg,
                PageSlot::Endpaper => &self.endpaper_bg,
            }
        };

        pass.set_bind_group(2, &self.blank_bg, &[]);
        pass.set_bind_group(3, &self.blank_bg, &[]);
        for (_, obj, mesh) in &self.room {
            pass.set_bind_group(1, &obj.bind_group, &[]);
            mesh.draw(&mut pass);
        }

        let draws: [(
            &DrawObject,
            &DynamicMesh,
            &wgpu::BindGroup,
            &wgpu::BindGroup,
        ); 4] = [
            (
                &self.obj_cover,
                &self.mesh_cover,
                &self.blank_bg,
                &self.blank_bg,
            ),
            (
                &self.obj_edges,
                &self.mesh_walls,
                &self.blank_bg,
                &self.blank_bg,
            ),
            (
                &self.obj_left,
                &self.mesh_left,
                tex(scene.left),
                tex(scene.left),
            ),
            (
                &self.obj_right,
                &self.mesh_right,
                tex(scene.right),
                tex(scene.right),
            ),
        ];
        let lifted = scene.cover_angle > 0.001;
        for (obj, mesh, front, back) in draws {
            // While the cover is lifted its endpaper travels with it (drawn below).
            if lifted && std::ptr::eq(obj, &self.obj_left) {
                continue;
            }
            pass.set_bind_group(1, &obj.bind_group, &[]);
            pass.set_bind_group(2, front, &[]);
            pass.set_bind_group(3, back, &[]);
            mesh.draw(&mut pass);
        }
        let art = scene
            .cover_art
            .and_then(|p| self.textures_peek(p))
            .unwrap_or(&self.blank_bg);
        let endpaper_mesh = if lifted {
            &self.mesh_endpaper
        } else {
            &self.mesh_art_none
        };
        let props: [(&DrawObject, &DynamicMesh, &wgpu::BindGroup); 6] = [
            (&self.obj_cat, &self.mesh_cat, &self.blank_bg),
            (&self.obj_front, &self.mesh_front, &self.blank_bg),
            (&self.obj_art, endpaper_mesh, &self.endpaper_bg),
            (&self.obj_art, &self.mesh_art, art),
            (&self.obj_ribbons, &self.mesh_ribbons, &self.blank_bg),
            (&self.obj_shelf, &self.mesh_shelf, &self.blank_bg),
        ];
        for (obj, mesh, tex) in props {
            pass.set_bind_group(1, &obj.bind_group, &[]);
            pass.set_bind_group(2, tex, &[]);
            pass.set_bind_group(3, tex, &[]);
            mesh.draw(&mut pass);
        }
        if let (true, Some(t)) = (self.turning_visible, scene.turning) {
            pass.set_bind_group(1, &self.obj_turning.bind_group, &[]);
            pass.set_bind_group(2, tex(t.front), &[]);
            pass.set_bind_group(3, tex(t.back), &[]);
            self.mesh_turning.draw(&mut pass);
        }
        // See-through effects last, over everything solid (this switches pipeline, so
        // nothing opaque may be drawn after it).
        if scene.steam > 0.01 {
            let fx = self
                .fx_pipelines
                .iter()
                .find(|(n, _)| *n == self.sample_count)
                .map(|(_, p)| p)
                .unwrap_or(&self.fx_pipelines[0].1);
            pass.set_pipeline(fx);
            pass.set_bind_group(1, &self.obj_steam.bind_group, &[]);
            pass.set_bind_group(2, &self.blank_bg, &[]);
            pass.set_bind_group(3, &self.blank_bg, &[]);
            self.mesh_steam.draw(&mut pass);
        }
    }

    /// Rebuild the cover, ribbon and shelf meshes when what they show changes.
    fn update_props(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, scene: &BookScene<'_>) {
        // Quantise the angle so a resting cover is built once.
        let angle_q = (scene.cover_angle.clamp(0.0, std::f32::consts::PI) * 2000.0).round() as u32;
        let key = (scene.geometry, angle_q);
        if self.front_key != Some(key) {
            let (mut art, mut endpaper) = (Mesh::default(), Mesh::default());
            build_front_cover(
                &scene.geometry,
                angle_q as f32 / 2000.0,
                &mut self.scratch,
                &mut art,
                &mut endpaper,
            );
            self.mesh_front.upload(device, queue, &self.scratch);
            self.mesh_endpaper.upload(device, queue, &endpaper);
            if scene.cover_art.is_none() {
                art.clear();
            }
            self.mesh_art.upload(device, queue, &art);
            self.front_key = Some(key);
        }
        if self
            .ribbons_key
            .as_ref()
            .is_none_or(|(g, r)| *g != scene.geometry || r != scene.ribbons)
        {
            build_ribbons(
                &scene.geometry,
                scene.room.desk_z,
                scene.ribbons,
                &mut self.scratch,
            );
            self.mesh_ribbons.upload(device, queue, &self.scratch);
            self.ribbons_key = Some((scene.geometry, scene.ribbons.to_vec()));
        }
        match scene.cat {
            Some(purr) => {
                build_cat(scene.room, scene.env.time, purr, &mut self.scratch);
                self.mesh_cat.upload(device, queue, &self.scratch);
            }
            None => self.mesh_cat.upload(device, queue, &Mesh::default()),
        }
        if self.steam_room.as_ref() != Some(scene.room) {
            build_steam(scene.room, &mut self.scratch);
            self.mesh_steam.upload(device, queue, &self.scratch);
            self.steam_room = Some(*scene.room);
        }
        if self
            .shelf_key
            .as_ref()
            .is_none_or(|(r, b)| r != scene.room || b != scene.shelf)
        {
            build_shelf(scene.room, scene.shelf, &mut self.scratch);
            self.mesh_shelf.upload(device, queue, &self.scratch);
            self.shelf_key = Some((*scene.room, scene.shelf.to_vec()));
        }
    }

    fn textures_peek(&self, page: u32) -> Option<&wgpu::BindGroup> {
        self.textures.peek(page)
    }
}

/// Auto-exposure: estimate the light falling on the open book (mirroring the shader's
/// lighting at the book's centre) and partially adapt to it, like eyes do. Bright
/// daylight + lamp no longer washes the page out; at night the room stays dim but the
/// lamp-lit page is readable.
fn exposure(e: &EnvParams, r: &RoomLayout) -> f32 {
    let p = Vec3::ZERO;
    let lum = |c: Vec3| c.dot(Vec3::new(0.2126, 0.7152, 0.0722));
    let mut light = lum(e.ambient);
    // Sun/moon through the window (hard test at the book's centre).
    let w = &r.window;
    if e.sun_dir.y > 0.02 {
        let s = (w.y - p.y) / e.sun_dir.y;
        let hit = p + e.sun_dir * s;
        if hit.x > w.x0 && hit.x < w.x1 && hit.z > w.z0 && hit.z < w.z1 {
            light += lum(e.sun_color) * e.sun_dir.z.max(0.0);
        }
    }
    let wc = Vec3::new((w.x0 + w.x1) * 0.5, w.y, (w.z0 + w.z1) * 0.5);
    let to_w = wc - p;
    let d2 = to_w.length_squared();
    let lw = to_w.normalize();
    let area = (w.x1 - w.x0) * (w.z1 - w.z0);
    light += lum(e.window_light) * area * lw.y.max(0.0) * (lw.z * 0.5 + 0.5) / (3.0 + d2) * 1.6;
    let dl2 = r.lamp_pos.length_squared();
    light += lum(e.lamp_color) * e.lamp * 1.7 / (1.0 + dl2 / (4.5 * 4.5))
        * (r.lamp_pos.normalize().z).max(0.0);
    let dc2 = r.ceiling_light.length_squared();
    light += lum(e.ceiling_color) * e.ceiling * 3.0 / (1.0 + dc2 / 81.0)
        * r.ceiling_light.normalize().z.max(0.0);
    (0.95 / light.max(1e-3)).powf(0.7).clamp(0.45, 3.0)
}

fn smoothstep(e0: f32, e1: f32, x: f32) -> f32 {
    let t = ((x - e0) / (e1 - e0)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}
