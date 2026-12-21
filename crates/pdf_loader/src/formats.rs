//! Picks the right reader for each file: PDF (PDFium), EPUB or CBZ.

use std::path::Path;

use crate::cbz::CbzRasterizer;
use crate::epub::EpubRasterizer;
use crate::raster::{RasterError, RasterImage, Rasterizer, RasterizerFactory};
use crate::types::{DocId, DocumentInfo};

/// File types Bookify can open, by extension (lower case).
pub const SUPPORTED_EXTENSIONS: [&str; 3] = ["pdf", "epub", "cbz"];

pub fn is_supported(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| SUPPORTED_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Kind {
    Pdf,
    Epub,
    Cbz,
}

fn kind_of(path: &Path) -> Kind {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("epub") => Kind::Epub,
        Some("cbz") => Kind::Cbz,
        _ => Kind::Pdf,
    }
}

pub struct MultiRasterizer {
    /// The PDF backend, or why it could not start (EPUB and CBZ still work).
    pdf: Result<Box<dyn Rasterizer>, String>,
    epub: EpubRasterizer,
    cbz: CbzRasterizer,
    active: Option<Kind>,
}

impl MultiRasterizer {
    /// Wrap a PDF backend factory so the engine can open every supported format.
    pub fn factory(pdf: RasterizerFactory) -> RasterizerFactory {
        Box::new(move || {
            let pdf = pdf().map_err(|e| e.to_string());
            if let Err(e) = &pdf {
                log::warn!("PDF backend unavailable ({e}); EPUB and CBZ still work");
            }
            Ok(Box::new(MultiRasterizer {
                pdf,
                epub: EpubRasterizer::new(),
                cbz: CbzRasterizer::new(),
                active: None,
            }) as Box<dyn Rasterizer>)
        })
    }

    fn current(&mut self) -> Result<&mut dyn Rasterizer, RasterError> {
        match self.active {
            Some(Kind::Pdf) => match &mut self.pdf {
                Ok(p) => Ok(p.as_mut()),
                Err(e) => Err(RasterError::Library(e.clone())),
            },
            Some(Kind::Epub) => Ok(&mut self.epub),
            Some(Kind::Cbz) => Ok(&mut self.cbz),
            None => Err(RasterError::NoDocument),
        }
    }
}

impl Rasterizer for MultiRasterizer {
    fn open(&mut self, doc: DocId, path: &Path) -> Result<DocumentInfo, RasterError> {
        self.close();
        let kind = kind_of(path);
        self.active = Some(kind);
        let result = self.current()?.open(doc, path);
        if result.is_err() {
            self.active = None;
        }
        result
    }

    fn close(&mut self) {
        if let Ok(r) = self.current() {
            r.close();
        }
        self.active = None;
    }

    fn render(&mut self, page: u32, height_px: u32) -> Result<RasterImage, RasterError> {
        self.current()?.render(page, height_px)
    }

    fn page_text(&mut self, page: u32) -> Result<crate::PageText, RasterError> {
        self.current()?.page_text(page)
    }
}
