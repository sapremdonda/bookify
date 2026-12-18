//! `updater` — keeps Bookify current from the GitHub repository's releases.
//!
//! Lifecycle (one cycle per launch):
//!
//! ```text
//! launch ──▶ apply_staged()  — if a verified update was downloaded last time, swap in the
//!   │                          new bookify.exe + pdfium.dll *before* PDFium is loaded,
//!   │                          then relaunch (the caller does the relaunch)
//!   ▼
//! app runs ──▶ Updater::spawn() (background thread, never blocks the UI)
//!                 GET /repos/{repo}/releases/latest      (anonymous; optional token)
//!                 newer than this build? download Bookify-windows-x64.zip
//!                 verify size + SHA-256 (GitHub asset digest) → extract to updates/<tag>/
//!                 report Ready → HUD offers "Restart to update" (else applied next launch)
//! ```
//!
//! Versions are `v<semver>-build.<N>` tags written by `.github/workflows/release.yml`,
//! which also bakes `BOOKIFY_BUILD=<N>` into the exe. Local developer builds have no
//! build number and never update themselves.

mod apply;
mod github;
mod stage;
pub mod token;
mod version;

use std::path::PathBuf;
use std::sync::Arc;

pub use apply::{apply_staged, ApplyOutcome};
pub use version::ReleaseVersion;

/// Name of the release asset the CI publishes.
pub const ASSET_NAME: &str = "Bookify-windows-x64.zip";

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("network: {0}")]
    Http(String),
    #[error("GitHub rejected the token (HTTP {0}); check it has read access to the repository")]
    Unauthorized(u16),
    #[error("no release published yet")]
    NoRelease,
    #[error("release {0} has no {ASSET_NAME} asset")]
    NoAsset(String),
    #[error("download is corrupt: {0}")]
    Integrity(String),
    #[error("bad release archive: {0}")]
    Archive(String),
    #[error("{0}")]
    Io(#[from] std::io::Error),
}

#[derive(Debug, Clone)]
pub struct UpdateConfig {
    /// `owner/name` of the GitHub repository.
    pub repo: String,
    /// The running build, or `None` for a local developer build.
    pub current: Option<ReleaseVersion>,
    /// Where updates are staged (`<data_dir>/updates`).
    pub staging_dir: PathBuf,
}

/// Progress reported to the UI.
#[derive(Debug, Clone, PartialEq)]
pub enum UpdateStatus {
    /// Developer build or disabled by the user.
    Disabled(String),
    /// The repository is not visible anonymously (private) and no token is saved.
    NeedsToken,
    Checking,
    UpToDate(ReleaseVersion),
    Downloading(ReleaseVersion),
    /// Verified and staged; applied on restart.
    Ready(ReleaseVersion),
    Failed(String),
}

/// Background update check. Construct once per launch (and again for "check now").
pub struct Updater;

impl Updater {
    /// Spawn the check/download thread. `report` is called from that thread.
    pub fn spawn(config: UpdateConfig, report: impl Fn(UpdateStatus) + Send + Sync + 'static) {
        let report = Arc::new(report);
        let _ = std::thread::Builder::new()
            .name("updater".into())
            .spawn(move || {
                let status = run(&config, &*report);
                report(status);
            });
    }
}

fn run(config: &UpdateConfig, report: &dyn Fn(UpdateStatus)) -> UpdateStatus {
    let Some(current) = config.current else {
        return UpdateStatus::Disabled(
            "developer build (no BOOKIFY_BUILD); auto-update is off".into(),
        );
    };
    let token = token::load();
    report(UpdateStatus::Checking);
    let client = github::Client::new(&config.repo, token.as_deref());

    let result = (|| -> Result<UpdateStatus, UpdateError> {
        let release = match client.latest_release() {
            Err(UpdateError::NoRelease) if token.is_none() && !client.repo_visible() => {
                return Ok(UpdateStatus::NeedsToken);
            }
            Err(UpdateError::NoRelease) => return Ok(UpdateStatus::UpToDate(current)),
            other => other?,
        };
        let Some(latest) = ReleaseVersion::parse_tag(&release.tag) else {
            log::warn!("ignoring release with unexpected tag {:?}", release.tag);
            return Ok(UpdateStatus::UpToDate(current));
        };
        if latest <= current {
            stage::discard_older_than(&config.staging_dir, current);
            return Ok(UpdateStatus::UpToDate(current));
        }
        if stage::find(&config.staging_dir).is_some_and(|(v, _)| v == latest) {
            return Ok(UpdateStatus::Ready(latest));
        }
        let asset = release
            .assets
            .iter()
            .find(|a| a.name == ASSET_NAME)
            .ok_or_else(|| UpdateError::NoAsset(release.tag.clone()))?;
        report(UpdateStatus::Downloading(latest));
        let bytes = client.download(asset)?;
        stage::verify(&bytes, asset)?;
        stage::stage(&config.staging_dir, latest, &bytes)?;
        log::info!("update {latest} downloaded and staged");
        Ok(UpdateStatus::Ready(latest))
    })();

    result.unwrap_or_else(|e| {
        log::warn!("update check failed: {e}");
        UpdateStatus::Failed(e.to_string())
    })
}
