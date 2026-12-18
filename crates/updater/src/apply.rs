//! Swapping in a staged update at launch, before PDFium is loaded.

use std::fs;
use std::path::Path;
use std::time::Duration;

use crate::{stage, ReleaseVersion};

#[derive(Debug, PartialEq)]
pub enum ApplyOutcome {
    /// Nothing staged (or the staged build is not newer).
    Nothing,
    /// The exe and DLL were replaced; the caller must relaunch to run the new build.
    Applied(ReleaseVersion),
    /// Could not apply (e.g. read-only install folder); the old build keeps running.
    Failed(String),
}

/// Retry a file operation while another (exiting) Bookify process still holds the file.
fn retry<T>(mut op: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    let mut last = None;
    for _ in 0..25 {
        match op() {
            Ok(v) => return Ok(v),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(Duration::from_millis(200));
    }
    Err(last.expect("at least one attempt"))
}

/// Apply the newest staged update in `staging_dir` over the running installation.
///
/// Must run before anything loads `pdfium.dll` (Windows locks loaded DLLs).
pub fn apply_staged(staging_dir: &Path, current: Option<ReleaseVersion>) -> ApplyOutcome {
    let Some(current) = current else {
        return ApplyOutcome::Nothing;
    };
    let Some((version, dir)) = stage::find(staging_dir) else {
        return ApplyOutcome::Nothing;
    };
    if version <= current {
        stage::discard_all(staging_dir, None);
        return ApplyOutcome::Nothing;
    }
    match apply(&dir) {
        Ok(()) => {
            stage::discard_all(staging_dir, None);
            log::info!("updated {current} → {version}");
            ApplyOutcome::Applied(version)
        }
        Err(e) => {
            log::error!("applying update {version} failed: {e}");
            ApplyOutcome::Failed(format!("could not install update {version}: {e}"))
        }
    }
}

fn apply(staged: &Path) -> std::io::Result<()> {
    let exe = std::env::current_exe()?;
    let install_dir = exe
        .parent()
        .ok_or_else(|| std::io::Error::other("exe has no parent dir"))?;

    // 1. pdfium.dll: keep a backup so a failed exe swap can be rolled back.
    let dll = install_dir.join("pdfium.dll");
    let backup = install_dir.join("pdfium.dll.old");
    let had_dll = dll.exists();
    if had_dll {
        let _ = fs::remove_file(&backup);
        retry(|| fs::rename(&dll, &backup))?;
    }
    if let Err(e) = retry(|| fs::copy(staged.join("pdfium.dll"), &dll)) {
        if had_dll {
            let _ = fs::rename(&backup, &dll);
        }
        return Err(e);
    }

    // 2. bookify.exe: Windows can't overwrite a running exe, but it can rename it;
    //    self_replace handles that dance.
    if let Err(e) = retry(|| self_replace::self_replace(staged.join("bookify.exe"))) {
        let _ = fs::remove_file(&dll);
        if had_dll {
            let _ = fs::rename(&backup, &dll);
        }
        return Err(e);
    }
    let _ = fs::remove_file(&backup);
    Ok(())
}
