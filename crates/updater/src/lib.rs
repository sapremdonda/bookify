//! `updater` — keeps Bookify current from the GitHub repository's releases.
//!
//! Lifecycle (one cycle per launch):
//!
//! ```text
//! launch ──▶ apply_staged()  — if a verified update was downloaded last time, swap in the
//!   │                          new bookify.exe + pdfium.dll *before* PDFium is loaded,
//!   │                          then relaunch (the caller does the relaunch)
//!   ▼
//! app runs ──▶ Updater::start() (background thread, every 5 s, never blocks the UI)
//!                 HEAD github.com/{repo}/releases/latest → redirect names the newest tag
//!                 newer? GET /repos/{repo}/releases/latest (REST API, once per release)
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
use std::sync::mpsc::{self, RecvTimeoutError, Sender};
use std::sync::Arc;
use std::time::Duration;

pub use apply::{apply_staged, ApplyOutcome};
pub use version::ReleaseVersion;

/// Name of the release asset the CI publishes.
pub const ASSET_NAME: &str = "Bookify-windows-x64.zip";

#[derive(Debug, thiserror::Error)]
pub enum UpdateError {
    #[error("network: {0}")]
    Http(String),
    #[error("the update server rejected the access token (HTTP {0})")]
    Unauthorized(u16),
    #[error("no release published yet")]
    NoRelease,
    #[error("the update server asked us to slow down; checking less often for a while")]
    RateLimited,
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

/// How often to look for a new release while the app is open.
pub const DEFAULT_INTERVAL: Duration = Duration::from_secs(5);
/// Longest wait after repeated failures (offline, rate-limited).
const MAX_BACKOFF: Duration = Duration::from_secs(300);

/// Handle to the background update thread. Dropping it stops the thread.
pub struct Updater {
    wake: Sender<()>,
}

impl Updater {
    /// Start checking now and then every `interval` until dropped. `report` is called
    /// from the updater thread, only when the status changes.
    ///
    /// Each periodic check is a single `HEAD github.com/<repo>/releases/latest`, which
    /// is not part of the rate-limited REST API. The API is used only once per new
    /// release, to fetch the asset list and digest (or every check when a token is set
    /// and the repository is private, where the authenticated limit is 5 000/hour).
    pub fn start(
        config: UpdateConfig,
        interval: Duration,
        report: impl Fn(UpdateStatus) + Send + Sync + 'static,
    ) -> Self {
        let (wake, rx) = mpsc::channel::<()>();
        let report = Arc::new(report);
        let _ = std::thread::Builder::new()
            .name("updater".into())
            .spawn(move || {
                let mut last: Option<UpdateStatus> = None;
                let mut wait = interval;
                let mut announce_check = true;
                loop {
                    let status = {
                        let send = |s: UpdateStatus| {
                            if last.as_ref() != Some(&s) {
                                report(s);
                            }
                        };
                        if announce_check {
                            send(UpdateStatus::Checking);
                        }
                        run(&config, &send)
                    };
                    if last.as_ref() != Some(&status) {
                        report(status.clone());
                    }
                    wait = match &status {
                        UpdateStatus::Failed(_) => (wait * 2).clamp(interval, MAX_BACKOFF),
                        _ => interval,
                    };
                    let stop = matches!(status, UpdateStatus::Disabled(_));
                    last = Some(status);
                    if stop {
                        break;
                    }
                    match rx.recv_timeout(wait) {
                        Ok(()) => {
                            // "Check now": report progress again, reset backoff.
                            announce_check = true;
                            last = None;
                            wait = interval;
                        }
                        Err(RecvTimeoutError::Timeout) => announce_check = false,
                        Err(RecvTimeoutError::Disconnected) => break,
                    }
                }
            });
        Self { wake }
    }

    /// Check immediately (e.g. after saving a token).
    pub fn check_now(&self) {
        let _ = self.wake.send(());
    }
}

fn run(config: &UpdateConfig, report: &dyn Fn(UpdateStatus)) -> UpdateStatus {
    let Some(current) = config.current else {
        return UpdateStatus::Disabled(
            "developer build (no BOOKIFY_BUILD); auto-update is off".into(),
        );
    };
    let token = token::load();
    let client = github::Client::new(&config.repo, token.as_deref());

    let result = (|| -> Result<UpdateStatus, UpdateError> {
        // 1. Cheap check via the website redirect.
        match client.latest_tag_via_web() {
            Ok(None) => return Ok(UpdateStatus::UpToDate(current)),
            Ok(Some(tag)) => match ReleaseVersion::parse_tag(&tag) {
                Some(latest) if latest <= current => {
                    stage::discard_older_than(&config.staging_dir, current);
                    return Ok(UpdateStatus::UpToDate(current));
                }
                Some(latest)
                    if stage::find(&config.staging_dir).is_some_and(|(v, _)| v == latest) =>
                {
                    return Ok(UpdateStatus::Ready(latest));
                }
                Some(_) => {}
                None => {
                    log::warn!("ignoring release with unexpected tag {tag:?}");
                    return Ok(UpdateStatus::UpToDate(current));
                }
            },
            // Not publicly visible: only the API (with a token) can see it.
            Err(UpdateError::NoRelease) if token.is_none() => return Ok(UpdateStatus::NeedsToken),
            Err(UpdateError::NoRelease) => {}
            Err(e) => return Err(e),
        }

        // 2. Something newer (or a private repo): ask the API for the asset details.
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
        UpdateStatus::Failed(user_message(&e))
    })
}

/// Short, link-free description of an error for the UI (details are only logged).
fn user_message(e: &UpdateError) -> String {
    match e {
        UpdateError::Http(_) => "can't reach the update server".into(),
        UpdateError::Integrity(_) | UpdateError::Archive(_) | UpdateError::NoAsset(_) => {
            "the download was incomplete or damaged".into()
        }
        UpdateError::Io(_) => "couldn't save the update".into(),
        other => other.to_string(),
    }
}
