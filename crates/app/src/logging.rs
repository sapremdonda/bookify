//! Log file + crash reports.
//!
//! Release builds have no console, so everything is logged to
//! `<data dir>/bookify.log` (the previous run's log is kept as `bookify.old.log`).
//! A panic is written to the log and shown in a message box pointing at it.

use std::fs::{self, File};
use std::io::Write;
use std::path::PathBuf;
use std::sync::Mutex;

pub fn log_path() -> PathBuf {
    crate::paths::data_dir().join("bookify.log")
}

/// Writes to the log file, and to stderr in debug builds.
struct Sink {
    file: Option<Mutex<File>>,
}

impl Write for Sink {
    fn write(&mut self, buf: &[u8]) -> std::io::Result<usize> {
        if let Some(f) = &self.file {
            if let Ok(mut f) = f.lock() {
                let _ = f.write_all(buf);
            }
        }
        if cfg!(debug_assertions) {
            let _ = std::io::stderr().write_all(buf);
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> std::io::Result<()> {
        if let Some(f) = &self.file {
            if let Ok(mut f) = f.lock() {
                let _ = f.flush();
            }
        }
        Ok(())
    }
}

pub fn init() {
    let path = log_path();
    let file = path
        .parent()
        .and_then(|dir| fs::create_dir_all(dir).ok())
        .and_then(|_| {
            let _ = fs::rename(&path, path.with_file_name("bookify.old.log"));
            File::create(&path).ok()
        });
    env_logger::Builder::from_env(
        env_logger::Env::default().default_filter_or("info,wgpu_core=warn,wgpu_hal=warn,naga=warn"),
    )
    .target(env_logger::Target::Pipe(Box::new(Sink {
        file: file.map(Mutex::new),
    })))
    .init();

    std::panic::set_hook(Box::new(|info| {
        let thread = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_owned();
        let bt = std::backtrace::Backtrace::force_capture();
        log::error!("PANIC in thread '{thread}': {info}\n{bt}");
        log::logger().flush();
        // A crash in a background thread (sound, updater, PDF) doesn't stop the app; only
        // tell the user when the UI itself went down.
        if thread == "main" {
            rfd::MessageDialog::new()
                .set_level(rfd::MessageLevel::Error)
                .set_title("Bookify")
                .set_description(format!(
                    "Bookify ran into a problem and has to close.\n\n{info}\n\nDetails were saved to:\n{}",
                    log_path().display()
                ))
                .show();
        }
    }));

    log::info!(
        "Bookify {} ({}) starting on {} {}",
        env!("CARGO_PKG_VERSION"),
        option_env!("BOOKIFY_BUILD")
            .map_or("developer build".to_string(), |b| format!("build {b}")),
        std::env::consts::OS,
        std::env::consts::ARCH
    );
}
