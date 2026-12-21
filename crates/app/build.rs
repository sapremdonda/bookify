//! On Windows, embed the app icon and version metadata into bookify.exe
//! (Explorer, taskbar, Alt-Tab and "Properties → Details" use them).

fn main() {
    println!("cargo:rerun-if-changed=../../assets/bookify.ico");
    println!("cargo:rerun-if-env-changed=BOOKIFY_BUILD");

    #[cfg(windows)]
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() == Ok("windows") {
        let version = env!("CARGO_PKG_VERSION");
        let build: u64 = std::env::var("BOOKIFY_BUILD")
            .ok()
            .and_then(|b| b.parse().ok())
            .unwrap_or(0);
        let mut parts = version.split('.').map(|p| p.parse::<u64>().unwrap_or(0));
        let (major, minor, patch) = (
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
            parts.next().unwrap_or(0),
        );
        // Windows packs versions as four 16-bit fields: major.minor.patch.build
        let packed = (major << 48) | (minor << 32) | (patch << 16) | build.min(0xFFFF);

        let mut res = winresource::WindowsResource::new();
        res.set_icon("../../assets/bookify.ico")
            .set("ProductName", "Bookify")
            .set("FileDescription", "Bookify - 3D PDF reader")
            .set("CompanyName", "Bookify")
            .set(
                "LegalCopyright",
                "Copyright (c) 2026 The Bookify authors. MIT OR Apache-2.0.",
            )
            .set("OriginalFilename", "bookify.exe")
            .set("ProductVersion", &format!("{version} (build {build})"))
            .set_version_info(winresource::VersionInfo::FILEVERSION, packed)
            .set_version_info(winresource::VersionInfo::PRODUCTVERSION, packed);
        if let Err(e) = res.compile() {
            // Missing rc.exe (Windows SDK) shouldn't block development builds.
            println!("cargo:warning=could not embed Windows resources: {e}");
        }
    }
}
