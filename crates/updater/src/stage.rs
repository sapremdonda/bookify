//! Verifying and unpacking a downloaded release into `updates/<tag>/`.

use std::fs;
use std::io::{Cursor, Read};
use std::path::{Path, PathBuf};

use sha2::{Digest, Sha256};

use crate::github::Asset;
use crate::{ReleaseVersion, UpdateError};

/// Files taken from the release zip (`Bookify/<name>`).
pub const FILES: [&str; 2] = ["bookify.exe", "pdfium.dll"];
/// Written last; a staged folder without it is incomplete and ignored.
const READY_MARKER: &str = "READY";

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub fn verify(bytes: &[u8], asset: &Asset) -> Result<(), UpdateError> {
    if bytes.len() as u64 != asset.size {
        return Err(UpdateError::Integrity(format!(
            "got {} bytes, expected {}",
            bytes.len(),
            asset.size
        )));
    }
    match asset
        .digest
        .as_deref()
        .and_then(|d| d.strip_prefix("sha256:"))
    {
        Some(expected) => {
            let actual = hex(&Sha256::digest(bytes));
            if !actual.eq_ignore_ascii_case(expected) {
                return Err(UpdateError::Integrity(format!(
                    "SHA-256 {actual} does not match {expected}"
                )));
            }
        }
        None => log::warn!("release asset has no digest; relying on size + TLS only"),
    }
    Ok(())
}

/// Extract the release into `<dir>/<version>/` atomically (via a `.partial` folder).
pub fn stage(
    dir: &Path,
    version: ReleaseVersion,
    zip_bytes: &[u8],
) -> Result<PathBuf, UpdateError> {
    let mut archive = zip::ZipArchive::new(Cursor::new(zip_bytes))
        .map_err(|e| UpdateError::Archive(e.to_string()))?;
    let final_dir = dir.join(version.to_string());
    let partial = dir.join(format!("{version}.partial"));
    let _ = fs::remove_dir_all(&partial);
    fs::create_dir_all(&partial)?;
    for name in FILES {
        let mut entry = archive
            .by_name(&format!("Bookify/{name}"))
            .map_err(|e| UpdateError::Archive(format!("{name}: {e}")))?;
        let mut data = Vec::with_capacity(entry.size() as usize);
        entry
            .read_to_end(&mut data)
            .map_err(|e| UpdateError::Archive(format!("{name}: {e}")))?;
        if data.is_empty() {
            return Err(UpdateError::Archive(format!("{name} is empty")));
        }
        fs::write(partial.join(name), data)?;
    }
    fs::write(partial.join(READY_MARKER), version.to_string())?;
    discard_all(dir, Some(&partial));
    let _ = fs::remove_dir_all(&final_dir);
    fs::rename(&partial, &final_dir)?;
    Ok(final_dir)
}

/// The newest complete staged update, if any.
pub fn find(dir: &Path) -> Option<(ReleaseVersion, PathBuf)> {
    fs::read_dir(dir)
        .ok()?
        .flatten()
        .filter_map(|e| {
            let path = e.path();
            let v = ReleaseVersion::parse_tag(&e.file_name().to_string_lossy())?;
            (path.join(READY_MARKER).is_file() && FILES.iter().all(|f| path.join(f).is_file()))
                .then_some((v, path))
        })
        .max_by_key(|(v, _)| *v)
}

/// Remove every staged folder except `keep`.
pub fn discard_all(dir: &Path, keep: Option<&Path>) {
    for e in fs::read_dir(dir).into_iter().flatten().flatten() {
        if Some(e.path().as_path()) != keep && e.path().is_dir() {
            let _ = fs::remove_dir_all(e.path());
        }
    }
}

/// Remove staged updates that are not newer than the running build.
pub fn discard_older_than(dir: &Path, current: ReleaseVersion) {
    if find(dir).is_some_and(|(v, _)| v <= current) {
        discard_all(dir, None);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn release_zip(exe: &[u8]) -> Vec<u8> {
        let mut buf = Cursor::new(Vec::new());
        let mut w = zip::ZipWriter::new(&mut buf);
        let opts = zip::write::SimpleFileOptions::default();
        w.start_file("Bookify/bookify.exe", opts).unwrap();
        w.write_all(exe).unwrap();
        w.start_file("Bookify/pdfium.dll", opts).unwrap();
        w.write_all(b"dll").unwrap();
        w.finish().unwrap();
        buf.into_inner()
    }

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("bookify-upd-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&d);
        d
    }

    #[test]
    fn verify_checks_size_and_digest() {
        let data = b"hello";
        let digest = format!("sha256:{}", hex(&Sha256::digest(data)));
        let asset = |size, digest: Option<String>| Asset {
            name: "x".into(),
            url: String::new(),
            size,
            digest,
        };
        assert!(verify(data, &asset(5, Some(digest.clone()))).is_ok());
        assert!(verify(data, &asset(5, None)).is_ok());
        assert!(verify(data, &asset(6, Some(digest))).is_err());
        assert!(verify(data, &asset(5, Some("sha256:00".into()))).is_err());
    }

    #[test]
    fn stage_find_and_discard() {
        let dir = tmp("stage");
        let v1 = ReleaseVersion::parse_tag("v0.1.0-build.3").unwrap();
        let v2 = ReleaseVersion::parse_tag("v0.1.0-build.4").unwrap();
        stage(&dir, v1, &release_zip(b"exe1")).unwrap();
        let path = stage(&dir, v2, &release_zip(b"exe2")).unwrap();
        assert_eq!(find(&dir), Some((v2, path.clone())));
        assert!(
            !dir.join(v1.to_string()).exists(),
            "older staged update removed"
        );
        assert_eq!(fs::read(path.join("bookify.exe")).unwrap(), b"exe2");
        discard_older_than(&dir, v2);
        assert_eq!(find(&dir), None);
        let _ = fs::remove_dir_all(dir);
    }

    #[test]
    fn rejects_archives_missing_files() {
        let dir = tmp("bad");
        let mut buf = Cursor::new(Vec::new());
        let mut w = zip::ZipWriter::new(&mut buf);
        w.start_file(
            "Bookify/bookify.exe",
            zip::write::SimpleFileOptions::default(),
        )
        .unwrap();
        w.write_all(b"x").unwrap();
        w.finish().unwrap();
        let v = ReleaseVersion::parse_tag("v0.1.0-build.1").unwrap();
        assert!(stage(&dir, v, &buf.into_inner()).is_err());
        assert_eq!(find(&dir), None);
        let _ = fs::remove_dir_all(dir);
    }
}
