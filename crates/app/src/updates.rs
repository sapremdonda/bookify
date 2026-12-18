//! Glue between the `updater` crate, the winit loop and the HUD.

use std::path::PathBuf;

use updater::{ReleaseVersion, UpdateConfig, UpdateStatus, Updater};
use winit::event_loop::EventLoopProxy;

use crate::app::UserEvent;

/// GitHub repository the releases come from (override at build time with BOOKIFY_UPDATE_REPO).
pub const REPO: &str = match option_env!("BOOKIFY_UPDATE_REPO") {
    Some(r) => r,
    None => "sapremdonda/bookify",
};

/// The running build: `CARGO_PKG_VERSION` + the CI run number baked in by the release
/// workflow (`BOOKIFY_BUILD`). `None` for local developer builds.
pub fn current_version() -> Option<ReleaseVersion> {
    ReleaseVersion::from_parts(env!("CARGO_PKG_VERSION"), option_env!("BOOKIFY_BUILD")?)
}

pub fn staging_dir() -> PathBuf {
    crate::paths::data_dir().join("updates")
}

pub fn disabled_by_user() -> bool {
    std::env::var_os("BOOKIFY_NO_UPDATE").is_some_and(|v| !v.is_empty() && v != "0")
}

/// What the HUD shows; owned strings so the HUD can borrow them each frame.
pub struct UpdateState {
    pub status: UpdateStatus,
    pub version_label: String,
    pub status_text: String,
    pub has_token: bool,
    proxy: EventLoopProxy<UserEvent>,
    /// Background checker (every 5 s); `None` until started or when disabled.
    updater: Option<Updater>,
}

impl UpdateState {
    pub fn new(proxy: EventLoopProxy<UserEvent>, initial: UpdateStatus) -> Self {
        let version_label = current_version().map_or_else(
            || format!("{} (developer build)", env!("CARGO_PKG_VERSION")),
            |v| v.to_string(),
        );
        let mut s = Self {
            status: UpdateStatus::Checking,
            version_label,
            status_text: String::new(),
            has_token: updater::token::load().is_some(),
            proxy,
            updater: None,
        };
        s.set(initial);
        s
    }

    pub fn enabled(&self) -> bool {
        current_version().is_some() && !disabled_by_user()
    }

    pub fn ready(&self) -> bool {
        matches!(self.status, UpdateStatus::Ready(_))
    }

    pub fn set(&mut self, status: UpdateStatus) {
        self.status_text = match &status {
            UpdateStatus::Disabled(why) => format!("Auto-update off: {why}"),
            UpdateStatus::NeedsToken => "Updates need an access token (see below).".into(),
            UpdateStatus::Checking => "Checking for updates…".into(),
            UpdateStatus::UpToDate(_) => "Up to date. Checking every few seconds.".into(),
            UpdateStatus::Downloading(v) => format!("Downloading {v}…"),
            UpdateStatus::Ready(v) => {
                format!("{v} is ready. Restart to install it (or it installs on next launch).")
            }
            UpdateStatus::Failed(e) => {
                format!("Couldn't check for updates ({e}). Retrying automatically.")
            }
        };
        self.status = status;
    }

    /// Start a background check (no-op for developer builds or when disabled).
    /// Start the background checker (first check now, then every 5 seconds), or, if it
    /// is already running, check again immediately.
    pub fn check(&mut self) {
        self.has_token = updater::token::load().is_some();
        if disabled_by_user() {
            self.set(UpdateStatus::Disabled("BOOKIFY_NO_UPDATE is set".into()));
            return;
        }
        if let Some(u) = &self.updater {
            u.check_now();
            return;
        }
        let config = UpdateConfig {
            repo: REPO.into(),
            current: current_version(),
            staging_dir: staging_dir(),
        };
        let proxy = self.proxy.clone();
        self.updater = Some(Updater::start(
            config,
            updater::DEFAULT_INTERVAL,
            move |status| {
                let _ = proxy.send_event(UserEvent::Update(status));
            },
        ));
    }

    pub fn save_token(&mut self, token: &str) -> Result<(), String> {
        updater::token::save(token)?;
        self.check();
        Ok(())
    }

    pub fn clear_token(&mut self) -> Result<(), String> {
        updater::token::delete()?;
        self.has_token = false;
        self.set(UpdateStatus::NeedsToken);
        Ok(())
    }
}

/// Path of this exe as it was at startup. Captured once, because after an in-place
/// update `current_exe()` can name the replaced file (Linux: "… (deleted)"; Windows:
/// the renamed old exe).
pub fn launch_exe() -> &'static std::path::Path {
    use std::sync::OnceLock;
    static EXE: OnceLock<PathBuf> = OnceLock::new();
    EXE.get_or_init(|| std::env::current_exe().unwrap_or_else(|_| PathBuf::from("bookify.exe")))
}

/// Start a fresh copy of this exe with the same arguments (the new process installs
/// the staged update before loading PDFium). The caller exits afterwards.
pub fn relaunch() -> std::io::Result<()> {
    std::process::Command::new(launch_exe())
        .args(std::env::args_os().skip(1))
        .spawn()?;
    Ok(())
}
