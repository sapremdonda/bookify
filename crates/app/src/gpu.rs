//! Window surface + device setup.

use std::sync::Arc;

use anyhow::{Context as _, Result};
use winit::window::Window;

pub struct Gpu {
    pub surface: wgpu::Surface<'static>,
    pub device: wgpu::Device,
    pub queue: wgpu::Queue,
    pub config: wgpu::SurfaceConfiguration,
    /// Format the 3D pass renders with (always sRGB, so shading happens in linear space).
    pub scene_format: wgpu::TextureFormat,
    pub msaa_samples: u32,
    pub adapter_info: wgpu::AdapterInfo,
    /// The surface must be reconfigured before the next frame. Never reconfigure while a
    /// frame from `get_current_texture` is still alive: wgpu treats that as a fatal error
    /// (it happened when the window came back from the background as "suboptimal").
    reconfigure: bool,
}

pub enum Frame {
    Ready(wgpu::SurfaceTexture),
    /// Minimised / occluded / timed out: skip this frame.
    Skip,
}

impl Gpu {
    pub fn new(instance: &wgpu::Instance, window: Arc<Window>) -> Result<Self> {
        let size = window.inner_size();
        let surface = instance
            .create_surface(window)
            .context("create wgpu surface")?;

        // A reader doesn't need the discrete GPU; integrated graphics keeps laptops cool.
        // Set WGPU_POWER_PREF=high to override.
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            power_preference:
                wgpu::PowerPreference::from_env().unwrap_or(wgpu::PowerPreference::LowPower),
            compatible_surface: Some(&surface),
            force_fallback_adapter: false,
            ..Default::default()
        }))
        .context("no compatible GPU adapter found (DX12 / Vulkan / GL)")?;
        let adapter_info = adapter.get_info();
        log::info!("GPU: {} ({:?})", adapter_info.name, adapter_info.backend);

        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor {
            label: Some("bookify"),
            required_features: wgpu::Features::empty(),
            // Ask for the adapter's real texture-size limit so very large pages can be uploaded.
            required_limits: wgpu::Limits::default().using_resolution(adapter.limits()),
            memory_hints: wgpu::MemoryHints::MemoryUsage,
            ..Default::default()
        }))
        .context("request GPU device")?;

        let caps = surface.get_capabilities(&adapter);
        let preferred = caps
            .formats
            .iter()
            .copied()
            .find(|f| f.is_srgb())
            .unwrap_or(caps.formats[0]);
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .context("surface is not supported by the adapter")?;
        config.present_mode = wgpu::PresentMode::AutoVsync;
        config.desired_maximum_frame_latency = 2;

        // The book shader wants an sRGB target (linear maths, hardware encode), while egui
        // blends in gamma space and wants a plain UNORM target. Where supported, configure
        // the swap-chain as UNORM and render the 3D pass through an sRGB *view* of it.
        let view_formats_ok = adapter
            .get_downlevel_capabilities()
            .flags
            .contains(wgpu::DownlevelFlags::SURFACE_VIEW_FORMATS);
        let unorm = preferred.remove_srgb_suffix();
        let scene_format = preferred.add_srgb_suffix();
        if view_formats_ok && caps.formats.contains(&unorm) && unorm != scene_format {
            config.format = unorm;
            config.view_formats = vec![scene_format];
        } else {
            config.format = preferred;
            config.view_formats.clear();
        }
        let format = scene_format;
        surface.configure(&device, &config);

        let flags = adapter.get_texture_format_features(format).flags;
        let msaa_samples = if flags.sample_count_supported(4) {
            4
        } else {
            1
        };
        // If the sRGB view isn't available, the swap-chain itself is what we render to.
        let scene_format = if config.view_formats.is_empty() {
            config.format
        } else {
            scene_format
        };

        Ok(Self {
            surface,
            device,
            queue,
            config,
            scene_format,
            msaa_samples,
            adapter_info,
            reconfigure: false,
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        // Applied at the start of the next frame, when no surface texture is held.
        self.reconfigure = true;
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// TODO: handle device loss (driver update / TDR on Windows) by recreating the
    /// device and re-uploading visible pages; today a lost surface is just reconfigured.
    pub fn acquire(&mut self) -> Frame {
        if std::mem::take(&mut self.reconfigure) {
            self.surface.configure(&self.device, &self.config);
        }
        match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) => Frame::Ready(t),
            wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                // Use this frame; reconfigure before the next one (not now: `t` is alive).
                self.reconfigure = true;
                Frame::Ready(t)
            }
            wgpu::CurrentSurfaceTexture::Outdated
            | wgpu::CurrentSurfaceTexture::Lost
            | wgpu::CurrentSurfaceTexture::Validation => {
                // No texture is held here, but reconfigure on the next attempt all the
                // same, so there is exactly one place that does it.
                self.reconfigure = true;
                Frame::Skip
            }
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => {
                Frame::Skip
            }
        }
    }
}
