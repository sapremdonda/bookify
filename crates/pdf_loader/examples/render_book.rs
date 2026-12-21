//! Open an EPUB or CBZ (or PDF, if PDFium is found) and write a few pages as PNG.
//!
//! cargo run -p pdf_loader --example render_book -- book.epub out_dir [page ...]

use std::path::PathBuf;

use pdf_loader::{MultiRasterizer, RasterError};

fn main() {
    let mut args = std::env::args().skip(1);
    let path = PathBuf::from(
        args.next()
            .expect("usage: render_book FILE OUT_DIR [PAGE...]"),
    );
    let out = PathBuf::from(args.next().unwrap_or_else(|| ".".into()));
    let pages: Vec<u32> = args.filter_map(|a| a.parse().ok()).collect();
    std::fs::create_dir_all(&out).expect("output dir");
    let factory = MultiRasterizer::factory(Box::new(|| {
        Err(RasterError::Library("PDF not needed here".into()))
    }));
    let mut r = factory().expect("rasterizer");
    let t = std::time::Instant::now();
    let info = r.open(1, &path).expect("open");
    println!(
        "{}: {} pages (opened in {:.0} ms)",
        info.title,
        info.page_count,
        t.elapsed().as_secs_f64() * 1000.0
    );
    for e in info.outline.iter().take(20) {
        println!(
            "{}{}  → {:?}",
            "  ".repeat(e.depth as usize),
            e.title,
            e.page
        );
    }
    let pages = if pages.is_empty() {
        vec![0, 1, 2, 3]
    } else {
        pages
    };
    for p in pages {
        let t = std::time::Instant::now();
        let img = r.render(p, 1280).expect("render");
        let ms = t.elapsed().as_secs_f64() * 1000.0;
        let file = out.join(format!("page{p}.png"));
        image::save_buffer(
            &file,
            &img.rgba,
            img.width,
            img.height,
            image::ExtendedColorType::Rgba8,
        )
        .expect("save");
        let text = r.page_text(p).expect("text");
        let s: String = text.chars.iter().map(|c| c.c).take(80).collect();
        println!(
            "page {p}: {}x{} in {ms:.0} ms → {} | {:?}",
            img.width,
            img.height,
            file.display(),
            s
        );
    }
}
