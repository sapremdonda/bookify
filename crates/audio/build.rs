//! Embed every audio file in the repository's `assets/sounds/` into the binary, so
//! recordings ship inside bookify.exe (and therefore with the installer and updates).

use std::fs;
use std::path::PathBuf;

fn main() {
    let manifest = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let dir = manifest.join("../../assets/sounds");
    println!("cargo:rerun-if-changed={}", dir.display());

    let mut files: Vec<PathBuf> = fs::read_dir(&dir)
        .map(|rd| rd.flatten().map(|e| e.path()).collect())
        .unwrap_or_default();
    files.retain(|p| {
        let ext = p
            .extension()
            .map(|e| e.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        matches!(ext.as_str(), "ogg" | "oga" | "wav" | "flac" | "mp3")
    });
    files.sort();

    let mut code = String::from("/// Recordings from `assets/sounds/`, embedded at build time.\npub static EMBEDDED: &[(&str, &[u8])] = &[\n");
    for f in &files {
        println!("cargo:rerun-if-changed={}", f.display());
        let name = f.file_name().unwrap().to_string_lossy();
        let abs = f.canonicalize().unwrap();
        code.push_str(&format!("    ({:?}, include_bytes!({:?})),\n", name, abs));
    }
    code.push_str("];\n");
    let out = PathBuf::from(std::env::var("OUT_DIR").unwrap()).join("embedded_sounds.rs");
    fs::write(out, code).unwrap();
}
