//! `pdf_loader` — turns PDF pages into GPU-ready RGBA bitmaps without blocking the UI.
//!
//! Pipeline:
//!
//! ```text
//!  app ──request(pages, tiers, priority)──▶ PdfEngine queue (stale work is replaced)
//!                                              │
//!                         dedicated raster thread (owns PDFium + the open document)
//!                                              │  RGBA at tier resolution
//!                                              ▼
//!                                rayon pool: build mip chain (box filter)
//!                                              │
//!                     PageCache (byte-budget LRU)  +  PdfEvent::PageReady ──▶ app
//! ```
//!
//! PDFium is not thread-safe (pdfium-render serialises every call behind a global lock
//! when the `thread_safe` feature is on), so running N rasterizer threads would just
//! contend on that lock. Instead one thread rasterizes back-to-back while the CPU-heavy
//! post-processing (mipmaps) fans out over rayon. A MuPDF backend could run one
//! rasterizer per thread with its own `fz_context`; the [`Rasterizer`] trait is the seam.

mod cache;
mod cbz;
mod demo_backend;
mod engine;
mod epub;
mod formats;
mod html;
mod mips;
#[cfg(feature = "pdfium")]
mod pdfium_backend;
mod raster;
mod text;
mod types;
pub mod typeset;

pub use cache::PageCache;
pub use cbz::CbzRasterizer;
pub use demo_backend::DemoRasterizer;
pub use engine::{EngineConfig, PdfEngine, PdfEvent};
pub use epub::EpubRasterizer;
pub use formats::{is_supported, MultiRasterizer, SUPPORTED_EXTENSIONS};
pub use mips::build_mip_chain;
#[cfg(feature = "pdfium")]
pub use pdfium_backend::PdfiumRasterizer;
pub use raster::{RasterError, RasterImage, Rasterizer, RasterizerFactory};
pub use text::{PageText, SearchHit, TextChar};
pub use types::{DocId, DocumentInfo, PageImage, PageKey, RenderRequest, ResolutionTier, TocEntry};
