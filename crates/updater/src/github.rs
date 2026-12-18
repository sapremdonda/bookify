//! Minimal GitHub REST client for a private repository's releases.

use std::sync::Arc;
use std::time::Duration;

use serde::Deserialize;
use ureq::tls::{RootCerts, TlsConfig, TlsProvider};

use crate::UpdateError;

#[derive(Debug, Deserialize)]
pub struct Release {
    #[serde(rename = "tag_name")]
    pub tag: String,
    #[serde(default)]
    pub assets: Vec<Asset>,
}

#[derive(Debug, Deserialize)]
pub struct Asset {
    pub name: String,
    /// API URL of the asset (needs `Accept: application/octet-stream` to download).
    pub url: String,
    pub size: u64,
    /// `sha256:<hex>`, provided by GitHub for release assets.
    #[serde(default)]
    pub digest: Option<String>,
}

pub struct Client {
    agent: ureq::Agent,
    repo: String,
    auth: Option<String>,
}

/// Biggest download we accept (the zip is ~10 MB).
const MAX_DOWNLOAD: u64 = 256 << 20;

impl Client {
    /// `token` is optional: public repositories are readable anonymously (60 API calls
    /// per hour per IP, plenty for one check per launch).
    pub fn new(repo: &str, token: Option<&str>) -> Self {
        // `ring` is deprecated upstream only in favour of aws-lc (post-quantum key exchange);
        // aws-lc needs cmake + NASM to build with MSVC, ring builds with the plain toolchain.
        #[allow(deprecated)]
        let ring = rustls::crypto::ring::default_provider();
        let tls = TlsConfig::builder()
            .provider(TlsProvider::Rustls)
            .unversioned_rustls_crypto_provider(Arc::new(ring))
            // Windows certificate store, so corporate TLS inspection proxies keep working.
            .root_certs(RootCerts::PlatformVerifier)
            .build();
        let agent = ureq::Agent::config_builder()
            .tls_config(tls)
            .https_only(true)
            .user_agent("bookify-updater")
            .timeout_connect(Some(Duration::from_secs(10)))
            .timeout_global(Some(Duration::from_secs(300)))
            // The asset download redirects to a pre-signed storage URL; never forward the
            // token there (this is ureq's default, stated explicitly).
            .redirect_auth_headers(ureq::config::RedirectAuthHeaders::Never)
            .http_status_as_error(false)
            .build()
            .new_agent();
        Self {
            agent,
            repo: repo.to_owned(),
            auth: token.map(|t| format!("Bearer {}", t.trim())),
        }
    }

    fn get(
        &self,
        url: &str,
        accept: &str,
    ) -> Result<ureq::http::Response<ureq::Body>, UpdateError> {
        let mut req = self
            .agent
            .get(url)
            .header("Accept", accept)
            .header("X-GitHub-Api-Version", "2022-11-28");
        if let Some(auth) = &self.auth {
            req = req.header("Authorization", auth);
        }
        let resp = req.call().map_err(|e| UpdateError::Http(e.to_string()))?;
        match resp.status().as_u16() {
            200..=299 => Ok(resp),
            403 | 429
                if resp
                    .headers()
                    .get("x-ratelimit-remaining")
                    .is_some_and(|v| v == "0") =>
            {
                Err(UpdateError::RateLimited)
            }
            429 => Err(UpdateError::RateLimited),
            code @ (401 | 403) => Err(UpdateError::Unauthorized(code)),
            404 => Err(UpdateError::NoRelease),
            code => Err(UpdateError::Http(format!("HTTP {code} from {url}"))),
        }
    }

    /// Cheap "what is the latest release tag?" check that does not use the REST API (so
    /// it does not count against GitHub's 60-requests-per-hour anonymous API limit):
    /// `github.com/<repo>/releases/latest` redirects to `…/releases/tag/<tag>`.
    /// Returns `Ok(None)` if the repository has no releases, `NoRelease` if it is not
    /// publicly visible.
    pub fn latest_tag_via_web(&self) -> Result<Option<String>, UpdateError> {
        let url = format!("https://github.com/{}/releases/latest", self.repo);
        let resp = self
            .agent
            .head(&url)
            .config()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .build()
            .call()
            .map_err(|e| UpdateError::Http(e.to_string()))?;
        match resp.status().as_u16() {
            301 | 302 | 303 | 307 | 308 => {
                let loc = resp
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or_default();
                Ok(loc
                    .split("/releases/tag/")
                    .nth(1)
                    .map(|t| t.trim_end_matches('/').to_owned()))
            }
            404 => Err(UpdateError::NoRelease),
            429 => Err(UpdateError::RateLimited),
            code => Err(UpdateError::Http(format!("HTTP {code} from {url}"))),
        }
    }

    /// Whether the repository itself is visible to this client (distinguishes "private
    /// and no token" from "public but no releases yet", which both 404 on releases).
    pub fn repo_visible(&self) -> bool {
        let url = format!("https://api.github.com/repos/{}", self.repo);
        self.get(&url, "application/vnd.github+json").is_ok()
    }

    pub fn latest_release(&self) -> Result<Release, UpdateError> {
        let url = format!("https://api.github.com/repos/{}/releases/latest", self.repo);
        let body = self
            .get(&url, "application/vnd.github+json")?
            .into_body()
            .read_to_string()
            .map_err(|e| UpdateError::Http(e.to_string()))?;
        serde_json::from_str(&body)
            .map_err(|e| UpdateError::Http(format!("unexpected response: {e}")))
    }

    pub fn download(&self, asset: &Asset) -> Result<Vec<u8>, UpdateError> {
        if asset.size > MAX_DOWNLOAD {
            return Err(UpdateError::Integrity(format!(
                "asset is {} bytes",
                asset.size
            )));
        }
        self.get(&asset.url, "application/octet-stream")?
            .into_body()
            .with_config()
            .limit(MAX_DOWNLOAD)
            .read_to_vec()
            .map_err(|e| UpdateError::Http(e.to_string()))
    }
}
