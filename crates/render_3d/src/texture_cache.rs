//! GPU-resident page textures, evicted least-recently-used under a VRAM budget.

use lru::LruCache;
use pdf_loader::{PageImage, ResolutionTier};

pub const PAGE_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;

pub struct GpuPage {
    pub tier: ResolutionTier,
    pub bind_group: wgpu::BindGroup,
    texture: wgpu::Texture,
    bytes: usize,
}

/// TODO(tuning): derive the budget from the adapter (dedicated VRAM via DXGI on Windows)
/// and pin the on-screen pages so a burst of prefetch uploads can never evict them.
pub struct TextureCache {
    pages: LruCache<u32, GpuPage>,
    layout: wgpu::BindGroupLayout,
    bytes: usize,
    budget: usize,
}

impl TextureCache {
    pub fn new(layout: wgpu::BindGroupLayout, budget_bytes: usize) -> Self {
        Self {
            pages: LruCache::unbounded(),
            layout,
            bytes: 0,
            budget: budget_bytes,
        }
    }

    /// Best resolution currently resident for `page`.
    pub fn tier_of(&self, page: u32) -> Option<ResolutionTier> {
        self.pages.peek(&page).map(|p| p.tier)
    }

    /// Fetch (and mark as recently used) the bind group for `page`.
    pub fn get(&mut self, page: u32) -> Option<&wgpu::BindGroup> {
        self.pages.get(&page).map(|p| &p.bind_group)
    }

    /// Bind group for `page` without touching the LRU order.
    pub fn peek(&self, page: u32) -> Option<&wgpu::BindGroup> {
        self.pages.peek(&page).map(|p| &p.bind_group)
    }

    pub fn clear(&mut self) {
        for (_, p) in self.pages.iter() {
            p.texture.destroy();
        }
        self.pages.clear();
        self.bytes = 0;
    }

    pub fn stats(&self) -> (usize, usize) {
        (self.pages.len(), self.bytes)
    }

    /// Upload a rendered page with all its mip levels. A lower-resolution image never
    /// replaces a higher one already on the GPU. Returns `true` if something changed.
    pub fn upload(&mut self, device: &wgpu::Device, queue: &wgpu::Queue, img: &PageImage) -> bool {
        let page = img.key.page;
        if self.tier_of(page).is_some_and(|t| t >= img.key.tier) {
            return false;
        }
        let max = device.limits().max_texture_dimension_2d;
        if img.width > max || img.height > max {
            log::warn!(
                "page {page} ({}x{}) exceeds GPU limit {max}",
                img.width,
                img.height
            );
            return false;
        }
        let size = wgpu::Extent3d {
            width: img.width,
            height: img.height,
            depth_or_array_layers: 1,
        };
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("pdf page"),
            size,
            mip_level_count: img.mips.len() as u32,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: PAGE_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (level, data) in img.mips.iter().enumerate() {
            let (w, h) = img.mip_size(level);
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: level as u32,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                data,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4 * w),
                    rows_per_image: Some(h),
                },
                wgpu::Extent3d {
                    width: w,
                    height: h,
                    depth_or_array_layers: 1,
                },
            );
        }
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("pdf page bg"),
            layout: &self.layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::TextureView(&view),
            }],
        });
        let bytes = img.byte_size();
        if let Some(old) = self.pages.put(
            page,
            GpuPage {
                tier: img.key.tier,
                bind_group,
                texture,
                bytes,
            },
        ) {
            old.texture.destroy();
            self.bytes -= old.bytes;
        }
        self.bytes += bytes;
        while self.bytes > self.budget && self.pages.len() > 1 {
            if let Some((_, evicted)) = self.pages.pop_lru() {
                evicted.texture.destroy();
                self.bytes -= evicted.bytes;
            }
        }
        true
    }
}
