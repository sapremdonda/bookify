//! Compositor: the 3D scene renders into an off-screen image, which is then drawn to the
//! window (scaled when the render scale is below 100 %), followed by the liquid-glass
//! panels behind the HUD.
//!
//! The glass blur is a dual-Kawase pyramid computed at low resolution (¼ at Medium,
//! ½ at High), so it costs a few small full-screen passes; at Low there is no blur at
//! all. When no glass panel is visible, the pyramid is skipped.

use bytemuck::{Pod, Zeroable};
use wgpu::util::DeviceExt;

/// How the HUD panels look.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum GlassMode {
    /// Plain solid panels (glass disabled).
    Off,
    /// Translucent tint over the sharp scene, no blur (cheapest).
    Tint,
    /// Frosted glass: blurred background.
    Blur,
    /// Frosted glass with liquid refraction at the rim.
    #[default]
    Liquid,
}

impl GlassMode {
    fn shader_mode(self) -> f32 {
        match self {
            GlassMode::Off => 0.0,
            GlassMode::Tint => 1.0,
            GlassMode::Blur => 2.0,
            GlassMode::Liquid => 3.0,
        }
    }

    /// Blur pyramid depth: (levels down, levels up). More levels = wider, cheaper-per-pixel blur.
    fn pyramid(self) -> Option<(usize, usize)> {
        match self {
            GlassMode::Off | GlassMode::Tint => None,
            GlassMode::Blur => Some((4, 2)), // ends at ¼ resolution
            GlassMode::Liquid => Some((4, 3)), // ends at ½ resolution
        }
    }
}

/// One glass panel, in physical pixels.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GlassPanel {
    pub rect: [f32; 4],
    pub radius: f32,
    pub dark: bool,
    /// 0..1, for fading panels in/out.
    pub opacity: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Instance {
    rect: [f32; 4],
    params: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BlurUniform {
    texel: [f32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GlassUniform {
    screen: [f32; 4],
}

struct Level {
    view: wgpu::TextureView,
    size: (u32, u32),
}

struct Targets {
    scene: Level,
    /// Downsampled levels ½, ¼, ⅛, 1/16 (as many as created), then reused for upsampling.
    down: Vec<Level>,
    up: Vec<Level>,
    window: (u32, u32),
}

pub struct Compositor {
    format: wgpu::TextureFormat,
    sampler: wgpu::Sampler,
    blit_layout: wgpu::BindGroupLayout,
    blit: wgpu::RenderPipeline,
    down: wgpu::RenderPipeline,
    up: wgpu::RenderPipeline,
    glass_layout: wgpu::BindGroupLayout,
    glass: wgpu::RenderPipeline,
    glass_uniform: wgpu::Buffer,
    instances: wgpu::Buffer,
    instance_cap: usize,
    targets: Option<Targets>,
    /// One uniform per blur pass (texel sizes differ per level).
    blur_uniforms: Vec<wgpu::Buffer>,
}

fn target(
    device: &wgpu::Device,
    format: wgpu::TextureFormat,
    size: (u32, u32),
    label: &str,
) -> Level {
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size.0.max(1),
            height: size.1.max(1),
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
        view_formats: &[],
    });
    Level {
        view: tex.create_view(&Default::default()),
        size: (size.0.max(1), size.1.max(1)),
    }
}

impl Compositor {
    pub fn new(device: &wgpu::Device, format: wgpu::TextureFormat) -> Self {
        let post = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("post.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/post.wgsl").into()),
        });
        let glass_shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("glass.wgsl"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/glass.wgsl").into()),
        });
        let tex_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let sampler_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
            count: None,
        };
        let uniform_entry = |binding, vis| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: vis,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let blit_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("post"),
            entries: &[
                tex_entry(0),
                sampler_entry(1),
                uniform_entry(2, wgpu::ShaderStages::FRAGMENT),
            ],
        });
        let glass_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("glass"),
            entries: &[
                uniform_entry(0, wgpu::ShaderStages::VERTEX_FRAGMENT),
                tex_entry(1),
                tex_entry(2),
                sampler_entry(3),
            ],
        });
        let fullscreen = |entry: &str, blend: Option<wgpu::BlendState>| {
            let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
                label: Some("post"),
                bind_group_layouts: &[Some(&blit_layout)],
                immediate_size: 0,
            });
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(entry),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &post,
                    entry_point: Some("vs_fullscreen"),
                    compilation_options: Default::default(),
                    buffers: &[],
                },
                primitive: Default::default(),
                depth_stencil: None,
                multisample: Default::default(),
                fragment: Some(wgpu::FragmentState {
                    module: &post,
                    entry_point: Some(entry),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let blit = fullscreen("fs_blit", None);
        let down = fullscreen("fs_down", None);
        let up = fullscreen("fs_up", None);

        let glass_pl = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("glass"),
            bind_group_layouts: &[Some(&glass_layout)],
            immediate_size: 0,
        });
        let glass = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("glass"),
            layout: Some(&glass_pl),
            vertex: wgpu::VertexState {
                module: &glass_shader,
                entry_point: Some("vs_panel"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Instance>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x4, 1 => Float32x4],
                })],
            },
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &glass_shader,
                entry_point: Some("fs_panel"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });

        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("post"),
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            ..Default::default()
        });
        let glass_uniform = device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("glass globals"),
            contents: bytemuck::bytes_of(&GlassUniform::zeroed()),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        });
        let instance_cap = 16;
        let instances = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("glass panels"),
            size: (instance_cap * size_of::<Instance>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            format,
            sampler,
            blit_layout,
            blit,
            down,
            up,
            glass_layout,
            glass,
            glass_uniform,
            instances,
            instance_cap,
            targets: None,
            blur_uniforms: Vec::new(),
        }
    }

    /// The image the 3D scene should render into this frame, and its size (the window
    /// size times `render_scale`).
    pub fn scene_target(
        &mut self,
        device: &wgpu::Device,
        window: (u32, u32),
        render_scale: f32,
    ) -> (&wgpu::TextureView, (u32, u32)) {
        let scale = render_scale.clamp(0.25, 1.0);
        let size = (
            ((window.0 as f32) * scale).round().max(1.0) as u32,
            ((window.1 as f32) * scale).round().max(1.0) as u32,
        );
        if self
            .targets
            .as_ref()
            .is_none_or(|t| t.scene.size != size || t.window != window)
        {
            let scene = target(device, self.format, size, "scene");
            // Pyramid: ½, ¼, ⅛, 1/16 of the *window* size.
            let mut down = Vec::new();
            let mut s = window;
            for i in 0..4 {
                s = ((s.0 / 2).max(1), (s.1 / 2).max(1));
                down.push(target(device, self.format, s, &format!("blur down {i}")));
            }
            let up = (0..3)
                .map(|i| {
                    target(
                        device,
                        self.format,
                        down[2 - i].size,
                        &format!("blur up {i}"),
                    )
                })
                .collect();
            self.targets = Some(Targets {
                scene,
                down,
                up,
                window,
            });
            self.blur_uniforms = (0..8)
                .map(|_| {
                    device.create_buffer(&wgpu::BufferDescriptor {
                        label: Some("blur params"),
                        size: size_of::<BlurUniform>() as u64,
                        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
                        mapped_at_creation: false,
                    })
                })
                .collect();
        }
        let t = self.targets.as_ref().expect("targets");
        (&t.scene.view, t.scene.size)
    }

    fn bind(
        &self,
        device: &wgpu::Device,
        src: &wgpu::TextureView,
        uniform: &wgpu::Buffer,
    ) -> wgpu::BindGroup {
        device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("post"),
            layout: &self.blit_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: wgpu::BindingResource::TextureView(src),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: uniform.as_entire_binding(),
                },
            ],
        })
    }

    fn pass(
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        bind: &wgpu::BindGroup,
        dst: &wgpu::TextureView,
        load: wgpu::LoadOp<wgpu::Color>,
    ) {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("post"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: dst,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, bind, &[]);
        pass.draw(0..3, 0..1);
    }

    /// Draw the scene to `output` and the glass panels over it. `scale` is UI pixels per
    /// point (for rim widths). Call after rendering the scene and before the UI.
    #[allow(clippy::too_many_arguments)]
    pub fn finish(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        output: &wgpu::TextureView,
        panels: &[GlassPanel],
        mode: GlassMode,
        scale: f32,
    ) {
        let Some(t) = &self.targets else { return };
        let window = t.window;
        let clear = wgpu::LoadOp::Clear(wgpu::Color::BLACK);

        // 1. Scene → window.
        let blit_bind = self.bind(device, &t.scene.view, &self.blur_uniforms[0]);
        Self::pass(encoder, &self.blit, &blit_bind, output, clear);

        let panels: Vec<&GlassPanel> = panels.iter().filter(|p| p.opacity > 0.01).collect();
        if mode == GlassMode::Off || panels.is_empty() {
            return;
        }

        // 2. Blur pyramid (skipped in Tint mode).
        let blurred: &wgpu::TextureView = match mode.pyramid() {
            None => &t.scene.view,
            Some((downs, ups)) => {
                let mut src: (&wgpu::TextureView, (u32, u32)) = (&t.scene.view, t.scene.size);
                let mut u = 0;
                for level in t.down.iter().take(downs) {
                    let half = [0.5 / src.1 .0 as f32, 0.5 / src.1 .1 as f32, 1.0, 0.0];
                    queue.write_buffer(
                        &self.blur_uniforms[u],
                        0,
                        bytemuck::bytes_of(&BlurUniform { texel: half }),
                    );
                    let b = self.bind(device, src.0, &self.blur_uniforms[u]);
                    Self::pass(encoder, &self.down, &b, &level.view, clear);
                    src = (&level.view, level.size);
                    u += 1;
                }
                // Up: from the smallest level back towards ½ resolution.
                let first_up = 3 - (downs - 1).min(3);
                for level in t.up.iter().skip(first_up).take(ups) {
                    let half = [0.5 / src.1 .0 as f32, 0.5 / src.1 .1 as f32, 1.0, 0.0];
                    queue.write_buffer(
                        &self.blur_uniforms[u],
                        0,
                        bytemuck::bytes_of(&BlurUniform { texel: half }),
                    );
                    let b = self.bind(device, src.0, &self.blur_uniforms[u]);
                    Self::pass(encoder, &self.up, &b, &level.view, clear);
                    src = (&level.view, level.size);
                    u += 1;
                }
                src.0
            }
        };

        // 3. Glass panels.
        let inst: Vec<Instance> = panels
            .iter()
            .map(|p| Instance {
                rect: p.rect,
                params: [p.radius, if p.dark { 1.0 } else { 0.0 }, p.opacity, 0.0],
            })
            .collect();
        if inst.len() > self.instance_cap {
            self.instance_cap = inst.len().next_power_of_two();
            self.instances = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("glass panels"),
                size: (self.instance_cap * size_of::<Instance>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        queue.write_buffer(&self.instances, 0, bytemuck::cast_slice(&inst));
        let g = GlassUniform {
            screen: [window.0 as f32, window.1 as f32, mode.shader_mode(), scale],
        };
        queue.write_buffer(&self.glass_uniform, 0, bytemuck::bytes_of(&g));
        let bind = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("glass"),
            layout: &self.glass_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.glass_uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(blurred),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&t.scene.view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&self.sampler),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("glass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: output,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.glass);
        pass.set_bind_group(0, &bind, &[]);
        pass.set_vertex_buffer(0, self.instances.slice(..));
        pass.draw(0..6, 0..inst.len() as u32);
    }
}
