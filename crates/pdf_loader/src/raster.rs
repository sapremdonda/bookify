use std::path::Path;

use crate::types::{DocId, DocumentInfo};

#[derive(Debug, thiserror::Error)]
pub enum RasterError {
    #[error("PDF library unavailable: {0}")]
    Library(String),
    #[error("could not open document: {0}")]
    Open(String),
    #[error("could not render page {page}: {msg}")]
    Render { page: u32, msg: String },
    #[error("no document is open")]
    NoDocument,
}

/// A single rendered page at level 0, RGBA8, tightly packed rows.
pub struct RasterImage {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

/// A PDF backend. Lives on (and is only ever touched by) the engine's raster thread,
/// so it does not need to be `Send`.
pub trait Rasterizer {
    fn open(&mut self, doc: DocId, path: &Path) -> Result<DocumentInfo, RasterError>;
    fn close(&mut self);
    /// Render `page` so that its height is `height_px` (width follows the aspect ratio).
    fn render(&mut self, page: u32, height_px: u32) -> Result<RasterImage, RasterError>;
    /// Text with character positions (empty for image-only pages and formats without text).
    fn page_text(&mut self, page: u32) -> Result<crate::PageText, RasterError> {
        Ok(crate::PageText {
            page,
            chars: Vec::new(),
        })
    }
}

/// Builds the rasterizer *on the raster thread* (PDFium handles must not cross threads).
pub type RasterizerFactory =
    Box<dyn FnOnce() -> Result<Box<dyn Rasterizer>, RasterError> + Send + 'static>;
