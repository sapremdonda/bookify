// Release builds are GUI apps on Windows (no console window); debug builds keep the
// console so `RUST_LOG=debug` output is visible.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

//! Bookify — read local PDFs as a 3D book.
//!
//! ```text
//! bookify [FILE.pdf] [--pdfium-dir DIR] [--demo]
//! ```

mod annotations;
mod app;
mod bookobj;
mod gpu;
mod live_weather;
mod logging;
mod paths;
mod prefs;
mod reader;
mod room_settings;
mod sounds;
mod speech;
mod study;
mod updates;
mod window_size;

use std::path::PathBuf;

use anyhow::Result;
use winit::event_loop::EventLoop;

use crate::app::{App, Options, UserEvent};

fn main() -> Result<()> {
    logging::init();

    let mut open = None;
    let mut pdfium_dir = None;
    let mut demo = false;
    let mut no_sound = std::env::var_os("BOOKIFY_NO_SOUND").is_some();
    let mut no_update = updates::disabled_by_user();
    let mut args = std::env::args().skip(1);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--demo" => demo = true,
            "--no-sound" => no_sound = true,
            "--no-update" => no_update = true,
            "--pdfium-dir" => pdfium_dir = args.next().map(PathBuf::from),
            "-h" | "--help" => {
                println!("usage: bookify [FILE.pdf] [--pdfium-dir DIR] [--demo] [--no-update] [--no-sound]");
                return Ok(());
            }
            _ => open = Some(PathBuf::from(arg)),
        }
    }

    // Install an update downloaded during the previous run. This must happen before
    // anything loads pdfium.dll, because Windows locks loaded DLLs.
    let mut update_error = None;
    updates::launch_exe(); // remember our path before anything replaces the file
    if !no_update {
        match updater::apply_staged(&updates::staging_dir(), updates::current_version()) {
            updater::ApplyOutcome::Applied(v) => {
                log::info!("installed {v}; relaunching");
                updates::relaunch()?;
                return Ok(());
            }
            updater::ApplyOutcome::Failed(e) => update_error = Some(e),
            updater::ApplyOutcome::Nothing => {}
        }
    }

    let rasterizer = if demo {
        open.get_or_insert_with(|| PathBuf::from("Demo Book.pdf"));
        pdf_loader::DemoRasterizer::factory(160)
    } else {
        // PDFs through PDFium; EPUB and CBZ are read by Bookify itself.
        pdf_loader::MultiRasterizer::factory(pdf_loader::PdfiumRasterizer::factory(pdfium_dir))
    };

    let event_loop = EventLoop::<UserEvent>::with_user_event().build()?;
    let mut app = App::new(
        event_loop.create_proxy(),
        Options {
            open,
            rasterizer,
            ephemeral_library: demo,
            update_error,
            check_updates: !no_update && !demo,
            sound: !no_sound,
        },
    );
    event_loop.run_app(&mut app)?;
    Ok(())
}
