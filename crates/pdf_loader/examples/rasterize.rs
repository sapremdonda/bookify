//! Smoke test for the PDF pipeline without any GPU:
//!
//! ```text
//! cargo run -p pdf_loader --example rasterize -- <file.pdf> [page] [out.ppm] [--demo]
//! ```
//!
//! Opens the file through `PdfEngine`, prints metadata + outline, renders one page at
//! tier 1 and writes it as a binary PPM.

use std::path::PathBuf;
use std::time::Duration;

use pdf_loader::{
    DemoRasterizer, EngineConfig, PageKey, PdfEngine, PdfEvent, PdfiumRasterizer, RenderRequest,
    ResolutionTier,
};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let demo = args.iter().any(|a| a == "--demo");
    let pos: Vec<&String> = args.iter().filter(|a| !a.starts_with("--")).collect();
    let pdf = PathBuf::from(pos.first().map(|s| s.as_str()).unwrap_or("demo.pdf"));
    let page: u32 = pos.get(1).and_then(|s| s.parse().ok()).unwrap_or(0);
    let out = PathBuf::from(pos.get(2).map(|s| s.as_str()).unwrap_or("page.ppm"));

    let factory = if demo {
        DemoRasterizer::factory(24)
    } else {
        PdfiumRasterizer::factory(None)
    };
    let mut engine = PdfEngine::start(factory, EngineConfig::default(), || {});
    let doc = engine.open(&pdf);

    let next = |engine: &PdfEngine| -> PdfEvent {
        loop {
            if let Some(ev) = engine.poll().next() {
                return ev;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
    };

    match next(&engine) {
        PdfEvent::Opened(info) => {
            println!("title: {:?}\npages: {}", info.title, info.page_count);
            if let Some((w, h)) = info.page_sizes.first() {
                println!("page 0 size: {w:.0} x {h:.0} pt");
            }
            for e in &info.outline {
                println!(
                    "{}- {} → {:?}",
                    "  ".repeat(e.depth as usize),
                    e.title,
                    e.page
                );
            }
        }
        other => {
            eprintln!("open failed: {other:?}");
            std::process::exit(1);
        }
    }

    // Text with positions, and a search.
    engine.request_text(doc, [page]);
    if let PdfEvent::TextReady { text, .. } = next(&engine) {
        let s = text.string();
        println!(
            "page {page} text: {} chars, starts {:?}",
            text.chars.len(),
            s.chars().take(80).collect::<String>()
        );
        if let Some(word) = s.split_whitespace().nth(3) {
            let hits = text.find_all(word);
            println!(
                "search {word:?}: {} hits, first at {:?}",
                hits.len(),
                hits.first().map(|h| text.rects_for(h.start, h.end))
            );
        }
    }

    let key = PageKey {
        page,
        tier: ResolutionTier(1),
    };
    let t = std::time::Instant::now();
    engine.request(doc, &[RenderRequest { key, priority: 0 }]);
    match next(&engine) {
        PdfEvent::PageReady(img) => {
            println!(
                "rendered page {page}: {}x{} with {} mips in {:?}",
                img.width,
                img.height,
                img.mips.len(),
                t.elapsed()
            );
            let mut ppm = format!("P6\n{} {}\n255\n", img.width, img.height).into_bytes();
            ppm.extend(img.mips[0].chunks(4).flat_map(|p| [p[0], p[1], p[2]]));
            std::fs::write(&out, ppm).expect("write ppm");
            println!("wrote {}", out.display());
        }
        other => eprintln!("render failed: {other:?}"),
    }
}
