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
        })
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }
        self.config.width = width;
        self.config.height = height;
        self.surface.configure(&self.device, &self.config);
    }

    pub fn size(&self) -> (u32, u32) {
        (self.config.width, self.config.height)
    }

    /// TODO: handle device loss (driver update / TDR on Windows) by recreating the
    /// device and re-uploading visible pages; today a lost surface is just reconfigured.
    pub fn acquire(&mut self) -> Frame {
        match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(t) => Frame::Ready(t),
            wgpu::CurrentSurfaceTexture::Suboptimal(t) => {
                // Use this frame, reconfigure for the next one.
                self.surface.configure(&self.device, &self.config);
                Frame::Ready(t)
            }
            wgpu::CurrentSurfaceTexture::Outdated | wgpu::CurrentSurfaceTexture::Lost => {
                self.surface.configure(&self.device, &self.config);
                Frame::Skip
            }
            wgpu::CurrentSurfaceTexture::Timeout
            | wgpu::CurrentSurfaceTexture::Occluded
            | wgpu::CurrentSurfaceTexture::Validation => Frame::Skip,
        }
    }
}
