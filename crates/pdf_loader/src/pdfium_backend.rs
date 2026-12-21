//! PDFium backend via `pdfium-render` (dynamic linking: `pdfium.dll` is loaded at
//! runtime, so the crate builds without the binary present).
//!
//! Library search order (each directory is also searched in its `bin/` and `lib/`
//! sub-folders, matching the layout of the pdfium-binaries archives):
//! 1. the directory passed to [`PdfiumRasterizer::factory`] (from `--pdfium-dir`),
//! 2. the `BOOKIFY_PDFIUM_DIR` environment variable (`.cargo/config.toml` points it at
//!    `vendor/pdfium`, so `cargo run` works after `scripts/fetch-pdfium.ps1`),
//! 3. the directory containing `bookify.exe` (ship `pdfium.dll` next to the exe),
//! 4. the current working directory,
//! 5. the system library search path (`PATH` on Windows).

//!
//! TODO(native linking): to ship a single .exe, enable pdfium-render's `static` feature
//! and link a static PDFium build (`PDFIUM_STATIC_LIB_PATH=...`, plus the C++ runtime:
//! `libc++`/MSVC CRT). pdfium-binaries only publishes shared libraries for Windows, so this
//! means building PDFium with `is_component_build=false pdf_is_standalone=true` yourself.

use std::path::{Path, PathBuf};

use pdfium_render::prelude::*;

use crate::raster::{RasterError, RasterImage, Rasterizer, RasterizerFactory};
use crate::types::{DocId, DocumentInfo, TocEntry};

pub struct PdfiumRasterizer {
    // PDFium's bindings are a process-wide singleton in pdfium-render, and every
    // `PdfDocument` borrows the `Pdfium` it was loaded from. The raster thread lives
    // for the whole process, so we leak exactly one `Pdfium` to get a `'static` borrow
    // instead of building a self-referential struct.
    pdfium: &'static Pdfium,
    doc: Option<PdfDocument<'static>>,
}

fn candidate_dirs(explicit: Option<PathBuf>) -> Vec<PathBuf> {
    let mut dirs = Vec::new();
    dirs.extend(explicit);
    if let Ok(dir) = std::env::var("BOOKIFY_PDFIUM_DIR") {
        dirs.push(PathBuf::from(dir));
    }
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(Path::to_path_buf))
    {
        dirs.push(exe_dir);
    }
    dirs.push(PathBuf::from("."));
    dirs.into_iter()
        .flat_map(|d| [d.join("bin"), d.join("lib"), d])
        .collect()
}

fn bind(explicit_dir: Option<PathBuf>) -> Result<Box<dyn PdfiumLibraryBindings>, RasterError> {
    let mut errors = Vec::new();
    for dir in candidate_dirs(explicit_dir) {
        let lib = Pdfium::pdfium_platform_library_name_at_path(&dir);
        if !lib.exists() {
            continue;
        }
        match Pdfium::bind_to_library(&lib) {
            Ok(b) => {
                log::info!("loaded PDFium from {}", lib.display());
                return Ok(b);
            }
            Err(e) => errors.push(format!("{}: {e}", lib.display())),
        }
    }
    Pdfium::bind_to_system_library().map_err(|e| {
        errors.push(format!("system library: {e}"));
        RasterError::Library(format!(
            "could not load {:?}. Put pdfium.dll next to bookify.exe or set BOOKIFY_PDFIUM_DIR. Tried: {}",
            Pdfium::pdfium_platform_library_name(),
            errors.join("; ")
        ))
    })
}

impl PdfiumRasterizer {
    /// A factory to hand to [`crate::PdfEngine::start`]; binding happens on the raster thread.
    pub fn factory(library_dir: Option<PathBuf>) -> RasterizerFactory {
        Box::new(move || {
            let bindings = bind(library_dir)?;
            let pdfium: &'static Pdfium = Box::leak(Box::new(Pdfium::new(bindings)));
            Ok(Box::new(PdfiumRasterizer { pdfium, doc: None }) as Box<dyn Rasterizer>)
        })
    }

    fn outline(doc: &PdfDocument<'_>) -> Vec<TocEntry> {
        fn walk(b: PdfBookmark<'_>, depth: u32, out: &mut Vec<TocEntry>) {
            // Guard against pathological/cyclic outlines.
            if depth > 16 || out.len() > 10_000 {
                return;
            }
            let page = b
                .destination()
                .and_then(|d| d.page_index().ok())
                .or_else(|| {
                    b.action().and_then(|a| {
                        a.as_local_destination_action()
                            .and_then(|l| l.destination().ok())
                            .and_then(|d| d.page_index().ok())
                    })
                })
                .and_then(|i| u32::try_from(i).ok());
            out.push(TocEntry {
                title: b.title().unwrap_or_default().trim().to_owned(),
                page,
                depth,
            });
            walk_siblings(b.first_child(), depth + 1, out);
        }
        // Note: `PdfBookmark::iter_siblings` skips the bookmark it is called on, so we
        // follow the first-child / next-sibling chain explicitly.
        fn walk_siblings(mut cur: Option<PdfBookmark<'_>>, depth: u32, out: &mut Vec<TocEntry>) {
            while let Some(b) = cur {
                let next = b.next_sibling();
                walk(b, depth, out);
                cur = next;
            }
        }
        let mut out = Vec::new();
        walk_siblings(doc.bookmarks().root(), 0, &mut out);
        out
    }
}

impl Rasterizer for PdfiumRasterizer {
    fn page_text(&mut self, page: u32) -> Result<crate::PageText, RasterError> {
        let doc = self.doc.as_ref().ok_or(RasterError::NoDocument)?;
        let err = |e: PdfiumError| RasterError::Render {
            page,
            msg: e.to_string(),
        };
        let pdf_page = doc.pages().get(page as PdfPageIndex).map_err(err)?;
        let (w, h) = (
            pdf_page.width().value.max(1.0),
            pdf_page.height().value.max(1.0),
        );
        let text = pdf_page.text().map_err(err)?;
        let chars = text
            .chars()
            .iter()
            .filter_map(|ch| {
                let c = ch.unicode_char()?;
                // PDF space has its origin bottom-left; convert to 0..1 from the top-left.
                let rect = ch
                    .tight_bounds()
                    .map(|b| {
                        [
                            b.left().value / w,
                            1.0 - b.top().value / h,
                            b.right().value / w,
                            1.0 - b.bottom().value / h,
                        ]
                    })
                    .unwrap_or([0.0; 4]);
                Some(crate::TextChar::new(c, rect))
            })
            .collect();
        Ok(crate::PageText { page, chars })
    }

    fn open(&mut self, doc_id: DocId, path: &Path) -> Result<DocumentInfo, RasterError> {
        self.doc = None;
        // TODO: prompt for a password in the HUD and retry for encrypted PDFs.
        let doc = self
            .pdfium
            .load_pdf_from_file(path, None)
            .map_err(|e| RasterError::Open(e.to_string()))?;

        let page_sizes = doc
            .pages()
            .page_sizes()
            .map_err(|e| RasterError::Open(e.to_string()))?
            .into_iter()
            .map(|r| (r.width().value, r.height().value))
            .collect::<Vec<_>>();

        let title = doc
            .metadata()
            .get(PdfDocumentMetadataTagType::Title)
            .map(|t| t.value().trim().to_owned())
            .filter(|t| !t.is_empty())
            .unwrap_or_else(|| {
                path.file_stem()
                    .map(|s| s.to_string_lossy().into_owned())
                    .unwrap_or_default()
            });

        let info = DocumentInfo {
            doc: doc_id,
            path: path.to_path_buf(),
            title,
            page_count: doc.pages().len().max(0) as u32,
            page_sizes,
            outline: Self::outline(&doc),
        };
        self.doc = Some(doc);
        Ok(info)
    }

    fn close(&mut self) {
        self.doc = None;
    }

    fn render(&mut self, page: u32, height_px: u32) -> Result<RasterImage, RasterError> {
        let doc = self.doc.as_ref().ok_or(RasterError::NoDocument)?;
        let err = |e: PdfiumError| RasterError::Render {
            page,
            msg: e.to_string(),
        };
        let pdf_page = doc.pages().get(page as PdfPageIndex).map_err(err)?;

        let config = PdfRenderConfig::new()
            .set_target_height(height_px as Pixels)
            .set_maximum_width((height_px * 2) as Pixels) // very wide pages: cap the width
            .set_format(PdfBitmapFormat::BGRA)
            // Ask PDFium to emit RGBA byte order directly → no per-pixel swizzle.
            .set_reverse_byte_order(true)
            .set_clear_color(PdfColor::WHITE)
            .render_form_data(true)
            .render_annotations(true);

        let bitmap = pdf_page.render_with_config(&config).map_err(err)?;
        let (width, height) = (bitmap.width() as u32, bitmap.height() as u32);
        let mut rgba = bitmap.as_rgba_bytes();

        // PDFium rows can be padded; repack to tight rows if needed.
        let tight = (width * 4) as usize;
        if rgba.len() != tight * height as usize && height > 0 {
            let stride = rgba.len() / height as usize;
            let mut packed = Vec::with_capacity(tight * height as usize);
            for row in rgba.chunks(stride) {
                packed.extend_from_slice(&row[..tight]);
            }
            rgba = packed;
        }
        Ok(RasterImage {
            width,
            height,
            rgba,
        })
    }
}
