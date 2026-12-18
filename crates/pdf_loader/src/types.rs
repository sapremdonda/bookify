use std::path::PathBuf;

/// Identifies one *opening* of a document. Bumped every time a file is opened so that
/// late results from a previously open book can be recognised and dropped.
pub type DocId = u64;

/// Discrete render resolutions. Rendering at a handful of fixed heights (instead of the
/// exact on-screen size) keeps the cache hit-rate high while zooming.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ResolutionTier(pub u8);

impl ResolutionTier {
    /// Target page heights in pixels for each tier.
    pub const HEIGHTS: [u32; 6] = [768, 1280, 1792, 2560, 3584, 4608];
    pub const LOWEST: Self = Self(0);

    pub fn max() -> Self {
        Self(Self::HEIGHTS.len() as u8 - 1)
    }

    pub fn height_px(self) -> u32 {
        Self::HEIGHTS[self.0 as usize]
    }

    /// Smallest tier whose height is ≥ `px`, clamped so it never exceeds `max_px`
    /// (normally the GPU's `max_texture_dimension_2d`).
    pub fn for_height(px: f32, max_px: u32) -> Self {
        let mut best = Self::LOWEST;
        for (i, &h) in Self::HEIGHTS.iter().enumerate() {
            if h > max_px {
                break;
            }
            best = Self(i as u8);
            if h as f32 >= px {
                break;
            }
        }
        best
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct PageKey {
    pub page: u32,
    pub tier: ResolutionTier,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RenderRequest {
    pub key: PageKey,
    /// Lower = sooner. Convention used by the app: 0 visible spread, 1 page being
    /// turned to, 2.. neighbouring spreads by distance.
    pub priority: u8,
}

/// A rendered page with its full mip chain (level 0 first), RGBA8 sRGB, tightly packed.
#[derive(Debug)]
pub struct PageImage {
    pub doc: DocId,
    pub key: PageKey,
    pub width: u32,
    pub height: u32,
    pub mips: Vec<Vec<u8>>,
}

impl PageImage {
    pub fn byte_size(&self) -> usize {
        self.mips.iter().map(Vec::len).sum()
    }

    pub fn mip_size(&self, level: usize) -> (u32, u32) {
        ((self.width >> level).max(1), (self.height >> level).max(1))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct TocEntry {
    pub title: String,
    pub page: Option<u32>,
    pub depth: u32,
}

#[derive(Debug, Clone)]
pub struct DocumentInfo {
    pub doc: DocId,
    pub path: PathBuf,
    pub title: String,
    pub page_count: u32,
    /// Page sizes in PDF points (1/72 inch), `(width, height)`.
    pub page_sizes: Vec<(f32, f32)>,
    pub outline: Vec<TocEntry>,
}

impl DocumentInfo {
    /// Width / height of a page (falls back to US-Letter if unknown).
    pub fn aspect(&self, page: u32) -> f32 {
        self.page_sizes
            .get(page as usize)
            .filter(|(w, h)| *w > 0.0 && *h > 0.0)
            .map(|(w, h)| w / h)
            .unwrap_or(8.5 / 11.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tier_selection() {
        assert_eq!(ResolutionTier::for_height(10.0, 8192), ResolutionTier(0));
        assert_eq!(ResolutionTier::for_height(769.0, 8192), ResolutionTier(1));
        assert_eq!(ResolutionTier::for_height(1e9, 8192), ResolutionTier::max());
        // Clamped by GPU limit.
        assert_eq!(ResolutionTier::for_height(4000.0, 2048), ResolutionTier(2));
    }
}
