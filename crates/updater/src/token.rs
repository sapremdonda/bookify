//! Optional GitHub token: only needed if the repository is private (it also raises
//! GitHub's anonymous rate limit).
//!
//! Lookup order: `BOOKIFY_GITHUB_TOKEN` env var, then the OS credential store
//! (Windows Credential Manager, entry "bookify / github-token"). Non-Windows builds
//! (development only) keep it in `BOOKIFY_DATA_DIR/github-token` instead.
//!
//! Create a fine-grained personal access token with access to just this repository and
//! the single permission **Contents: Read-only**.

const SERVICE: &str = "bookify";
const USER: &str = "github-token";

pub fn load() -> Option<String> {
    if let Ok(t) = std::env::var("BOOKIFY_GITHUB_TOKEN") {
        if !t.trim().is_empty() {
            return Some(t.trim().to_owned());
        }
    }
    imp::load().filter(|t| !t.trim().is_empty())
}

pub fn save(token: &str) -> Result<(), String> {
    imp::save(token.trim())
}

pub fn delete() -> Result<(), String> {
    imp::delete()
}

#[cfg(windows)]
mod imp {
    use std::sync::Arc;

    use keyring_core::{CredentialStore, Entry};

    fn entry() -> Result<Entry, String> {
        let store: Arc<CredentialStore> =
            windows_native_keyring_store::Store::new().map_err(|e| e.to_string())?;
        Entry::new_in_store(&store, super::SERVICE, super::USER).map_err(|e| e.to_string())
    }

    pub fn load() -> Option<String> {
        entry().ok()?.get_password().ok()
    }

    pub fn save(token: &str) -> Result<(), String> {
        entry()?.set_password(token).map_err(|e| e.to_string())
    }

    pub fn delete() -> Result<(), String> {
        match entry()?.delete_credential() {
            Ok(()) | Err(keyring_core::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

#[cfg(not(windows))]
mod imp {
    use std::path::PathBuf;

    fn path() -> PathBuf {
        let dir = std::env::var("BOOKIFY_DATA_DIR")
            .map(PathBuf::from)
            .unwrap_or_else(|_| PathBuf::from("bookify-data"));
        dir.join(format!("{}-{}", super::SERVICE, super::USER))
    }

    pub fn load() -> Option<String> {
        std::fs::read_to_string(path()).ok()
    }

    pub fn save(token: &str) -> Result<(), String> {
        let p = path();
        if let Some(d) = p.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(p, token).map_err(|e| e.to_string())
    }

    pub fn delete() -> Result<(), String> {
        match std::fs::remove_file(path()) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(e.to_string()),
            _ => Ok(()),
        }
    }
}
