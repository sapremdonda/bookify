// Release builds are GUI apps on Windows (no console window); debug builds keep the
// console so `RUST_LOG=debug` output is visible.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! Bookify — read local PDFs as a 3D book.
//!
//! ```text
//! bookify [FILE.pdf] [--pdfium-dir DIR] [--demo]
//! ```

mod app;
mod gpu;
mod paths;
mod reader;

use std::path::PathBuf;

use anyhow::Result;
use winit::event_loop::EventLoop;

use crate::app::{App, Options, UserEvent};

fn main() -> Result<()> {
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,wgpu_core=warn,wgpu_hal=warn,naga=warn"),
    )
    .init();

    let mut open = None;
    let mut pdfium_dir = None;
    let mut demo = false;
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => demo = true,
            "--pdfium-dir" => pdfium_dir = args.next().map(PathBuf::from),
            "-h" | "--help" => {
                println!("usage: bookify [FILE.pdf] [--pdfium-dir DIR] [--demo]");
                return Ok(());
            }
            _ => open = Some(PathBuf::from(arg)),
        }
    }

    let rasterizer = if demo {
        open.get_or_insert_with(|| PathBuf::from("Demo Book.pdf"));
        pdf_loader::DemoRasterizer::factory(160)
    } else {
        pdf_loader::PdfiumRasterizer::factory(pdfium_dir)
    };

    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    let mut app = App::new(
        event_loop.create_proxy(),
        Options {
            open,
            rasterizer,
            ephemeral_library: demo,
        },
    );
    event_loop.run_app(&mut app)?;
    Ok(())
}
