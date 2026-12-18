//! Where local data lives.
//!
//! Windows: `%APPDATA%\bookify\Bookify\data\library.sqlite3`
//! (`directories` uses the "roaming" AppData folder for `data_dir`). Override with
//! `BOOKIFY_DATA_DIR`.

use std::path::PathBuf;

pub fn data_dir() -> PathBuf {
    if let Ok(dir) = std::env::var("BOOKIFY_DATA_DIR") {
        return PathBuf::from(dir);
    }
    directories::ProjectDirs::from("app", "bookify", "Bookify")
        .map(|d| d.data_dir().to_path_buf())
        .unwrap_or_else(|| PathBuf::from("bookify-data"))
}

pub fn library_db() -> PathBuf {
    data_dir().join("library.sqlite3")
}
