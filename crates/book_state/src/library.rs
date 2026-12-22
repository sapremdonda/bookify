//! Local SQLite persistence: recent-books shelf, reading progress, bookmarks, notes.
//!
//! The database lives in the per-user data directory (the `app` crate decides where;
//! on Windows that is `%APPDATA%\bookify\data\library.sqlite3`). Everything is local:
//! there is no sync and no network access.
//!
//! Schema migrations are tracked with `PRAGMA user_version`; append new steps to
//! [`MIGRATIONS`] and never edit an existing one.

use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use rusqlite::{params, Connection, OptionalExtension};

#[derive(Debug, thiserror::Error)]
pub enum LibraryError {
    #[error("sqlite: {0}")]
    Sqlite(#[from] rusqlite::Error),
    #[error("could not create data directory {path}: {source}")]
    CreateDir {
        path: PathBuf,
        source: std::io::Error,
    },
}

pub type Result<T> = std::result::Result<T, LibraryError>;

/// Row id of a book in the `books` table.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct BookId(pub i64);

#[derive(Debug, Clone, PartialEq)]
pub struct BookRecord {
    pub id: BookId,
    pub path: PathBuf,
    pub title: String,
    pub page_count: u32,
    /// Last page the reader was on (see `SpreadLayout::progress_page`).
    pub current_page: u32,
    /// Unix seconds.
    pub last_opened: i64,
    /// Cover cloth colour picked from the first page (0xRRGGBB, sRGB), once known.
    pub cover_rgb: Option<u32>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Bookmark {
    pub id: i64,
    pub page: u32,
    pub label: String,
    pub created_at: i64,
}

/// A highlighted passage: character range `start..end` of a page's text.
#[derive(Debug, Clone, PartialEq)]
pub struct Highlight {
    pub id: i64,
    pub page: u32,
    pub start: u32,
    pub end: u32,
    pub text: String,
    /// Index into the app's highlight palette.
    pub color: u8,
    pub note: String,
    pub created_at: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Note {
    pub id: i64,
    pub page: u32,
    pub body: String,
    pub updated_at: i64,
}

const MIGRATIONS: &[&str] = &[
    // v1
    r#"
    CREATE TABLE books (
        id            INTEGER PRIMARY KEY,
        path          TEXT    NOT NULL UNIQUE,
        title         TEXT    NOT NULL,
        page_count    INTEGER NOT NULL DEFAULT 0,
        file_size     INTEGER NOT NULL DEFAULT 0,
        current_page  INTEGER NOT NULL DEFAULT 0,
        last_opened   INTEGER NOT NULL
    );
    CREATE TABLE bookmarks (
        id         INTEGER PRIMARY KEY,
        book_id    INTEGER NOT NULL REFERENCES books(id) ON DELETE CASCADE,
        page       INTEGER NOT NULL,
        label      TEXT    NOT NULL DEFAULT '',
        created_at INTEGER NOT NULL,
        UNIQUE(book_id, page)
    );
    CREATE TABLE notes (
        id         INTEGER PRIMARY KEY,
        book_id    INTEGER NOT NULL REFERENCES books(id) ON DELETE CASCADE,
        page       INTEGER NOT NULL,
        body       TEXT    NOT NULL,
        created_at INTEGER NOT NULL,
        updated_at INTEGER NOT NULL,
        UNIQUE(book_id, page)
    );
    CREATE INDEX books_last_opened ON books(last_opened DESC);
    "#,
    // v2: app settings (room lighting, weather, ...)
    r#"
    CREATE TABLE settings (
        key   TEXT PRIMARY KEY,
        value TEXT NOT NULL
    );
    "#,
    // v3: text highlights (with an optional note each)
    r#"
    CREATE TABLE highlights (
        id         INTEGER PRIMARY KEY,
        book_id    INTEGER NOT NULL REFERENCES books(id) ON DELETE CASCADE,
        page       INTEGER NOT NULL,
        start      INTEGER NOT NULL,
        end        INTEGER NOT NULL,
        text       TEXT    NOT NULL,
        color      INTEGER NOT NULL DEFAULT 0,
        note       TEXT    NOT NULL DEFAULT '',
        created_at INTEGER NOT NULL
    );
    CREATE INDEX highlights_book_page ON highlights(book_id, page);
    "#,
    // v4: reading time per book per day, and flashcard scheduling for highlights
    r#"
    CREATE TABLE reading_log (
        book_id INTEGER NOT NULL REFERENCES books(id) ON DELETE CASCADE,
        day     INTEGER NOT NULL,
        seconds INTEGER NOT NULL DEFAULT 0,
        pages   INTEGER NOT NULL DEFAULT 0,
        PRIMARY KEY (book_id, day)
    );
    CREATE TABLE cards (
        highlight_id INTEGER PRIMARY KEY REFERENCES highlights(id) ON DELETE CASCADE,
        due          INTEGER NOT NULL,
        interval     REAL    NOT NULL DEFAULT 0,
        ease         REAL    NOT NULL DEFAULT 2.5,
        reps         INTEGER NOT NULL DEFAULT 0,
        lapses       INTEGER NOT NULL DEFAULT 0
    );
    "#,
    // v5: the cover colour of each book (for its spine on the shelf)
    "ALTER TABLE books ADD COLUMN cover_rgb INTEGER;",
    // v6+: append here, e.g. "ALTER TABLE books ADD COLUMN content_hash TEXT;"
    // TODO: identify books by a content hash (first/last 64 KiB + size) as well as the
    // path, so moving or renaming a PDF keeps its progress/bookmarks/notes.
];

fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

/// Normalise a path so the same file always maps to the same row.
fn path_key(path: &Path) -> String {
    let p = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let s = p.to_string_lossy().into_owned();
    // `canonicalize` on Windows yields `\\?\C:\...`; strip the verbatim prefix so keys
    // stay readable and match paths coming from the file dialog.
    s.strip_prefix(r"\\?\").map(str::to_owned).unwrap_or(s)
}

pub struct Library {
    pub(crate) conn: Connection,
}

impl Library {
    /// Open (creating if necessary) the library database at `path`.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|source| LibraryError::CreateDir {
                path: dir.to_path_buf(),
                source,
            })?;
        }
        Self::init(Connection::open(path)?)
    }

    /// In-memory database, for tests and for running when the data dir is unwritable.
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        conn.execute_batch(
            "PRAGMA foreign_keys = ON;
             PRAGMA journal_mode = WAL;
             PRAGMA synchronous = NORMAL;",
        )?;
        let mut lib = Self { conn };
        lib.migrate()?;
        Ok(lib)
    }

    fn migrate(&mut self) -> Result<()> {
        let version: usize =
            self.conn
                .query_row("PRAGMA user_version", [], |r| r.get::<_, i64>(0))? as usize;
        for (i, sql) in MIGRATIONS.iter().enumerate().skip(version) {
            let tx = self.conn.transaction()?;
            tx.execute_batch(sql)?;
            tx.pragma_update(None, "user_version", (i + 1) as i64)?;
            tx.commit()?;
            log::info!("library schema migrated to v{}", i + 1);
        }
        Ok(())
    }

    // ---------------------------------------------------------------- books / shelf

    /// Register a book being opened (or refresh it) and bump it to the top of the
    /// recent shelf. Returns the stored record, including any saved progress.
    pub fn open_book(&self, path: &Path, title: &str, page_count: u32) -> Result<BookRecord> {
        let key = path_key(path);
        let size = std::fs::metadata(path).map(|m| m.len() as i64).unwrap_or(0);
        let ts = now();
        self.conn.execute(
            "INSERT INTO books (path, title, page_count, file_size, last_opened)
             VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(path) DO UPDATE SET
                title = excluded.title,
                page_count = excluded.page_count,
                file_size = excluded.file_size,
                last_opened = excluded.last_opened",
            params![key, title, page_count, size, ts],
        )?;
        let rec = self.conn.query_row(
            "SELECT id, path, title, page_count, current_page, last_opened, cover_rgb
                 FROM books WHERE path = ?1",
            [&key],
            row_to_book,
        )?;
        Ok(rec)
    }

    pub fn book(&self, id: BookId) -> Result<Option<BookRecord>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, path, title, page_count, current_page, last_opened, cover_rgb
                 FROM books WHERE id = ?1",
                [id.0],
                row_to_book,
            )
            .optional()?)
    }

    /// Most recently opened books first.
    pub fn recent_books(&self, limit: usize) -> Result<Vec<BookRecord>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, path, title, page_count, current_page, last_opened, cover_rgb
             FROM books ORDER BY last_opened DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map([limit as i64], row_to_book)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Remove a book from the shelf (cascades to its bookmarks and notes).
    pub fn forget_book(&self, id: BookId) -> Result<()> {
        self.conn
            .execute("DELETE FROM books WHERE id = ?1", [id.0])?;
        Ok(())
    }

    pub fn set_cover_color(&self, id: BookId, rgb: u32) -> Result<()> {
        self.conn.execute(
            "UPDATE books SET cover_rgb = ?2 WHERE id = ?1",
            params![id.0, rgb as i64],
        )?;
        Ok(())
    }

    pub fn set_progress(&self, id: BookId, page: u32) -> Result<()> {
        self.conn.execute(
            "UPDATE books SET current_page = ?2 WHERE id = ?1",
            params![id.0, page],
        )?;
        Ok(())
    }

    // ---------------------------------------------------------------- bookmarks

    /// Add a bookmark (or relabel the existing one on that page).
    pub fn add_bookmark(&self, id: BookId, page: u32, label: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO bookmarks (book_id, page, label, created_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(book_id, page) DO UPDATE SET label = excluded.label",
            params![id.0, page, label, now()],
        )?;
        Ok(())
    }

    pub fn remove_bookmark(&self, id: BookId, page: u32) -> Result<()> {
        self.conn.execute(
            "DELETE FROM bookmarks WHERE book_id = ?1 AND page = ?2",
            params![id.0, page],
        )?;
        Ok(())
    }

    /// Toggle a bookmark on `page`; returns `true` if it is now bookmarked.
    pub fn toggle_bookmark(&self, id: BookId, page: u32, label: &str) -> Result<bool> {
        if self.is_bookmarked(id, page)? {
            self.remove_bookmark(id, page)?;
            Ok(false)
        } else {
            self.add_bookmark(id, page, label)?;
            Ok(true)
        }
    }

    pub fn is_bookmarked(&self, id: BookId, page: u32) -> Result<bool> {
        Ok(self
            .conn
            .query_row(
                "SELECT 1 FROM bookmarks WHERE book_id = ?1 AND page = ?2",
                params![id.0, page],
                |_| Ok(()),
            )
            .optional()?
            .is_some())
    }

    pub fn bookmarks(&self, id: BookId) -> Result<Vec<Bookmark>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, page, label, created_at FROM bookmarks WHERE book_id = ?1 ORDER BY page",
        )?;
        let rows = stmt.query_map([id.0], |r| {
            Ok(Bookmark {
                id: r.get(0)?,
                page: r.get(1)?,
                label: r.get(2)?,
                created_at: r.get(3)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    // ---------------------------------------------------------------- settings

    pub fn setting(&self, key: &str) -> Result<Option<String>> {
        Ok(self
            .conn
            .query_row("SELECT value FROM settings WHERE key = ?1", [key], |r| {
                r.get(0)
            })
            .optional()?)
    }

    pub fn set_setting(&self, key: &str, value: &str) -> Result<()> {
        self.conn.execute(
            "INSERT INTO settings (key, value) VALUES (?1, ?2)
             ON CONFLICT(key) DO UPDATE SET value = excluded.value",
            params![key, value],
        )?;
        Ok(())
    }

    // ---------------------------------------------------------------- highlights

    pub fn add_highlight(
        &self,
        id: BookId,
        page: u32,
        start: u32,
        end: u32,
        text: &str,
        color: u8,
    ) -> Result<i64> {
        self.conn.execute(
            "INSERT INTO highlights (book_id, page, start, end, text, color, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id.0, page, start, end, text, color, now()],
        )?;
        Ok(self.conn.last_insert_rowid())
    }

    pub fn highlights(&self, id: BookId) -> Result<Vec<Highlight>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, page, start, end, text, color, note, created_at
             FROM highlights WHERE book_id = ?1 ORDER BY page, start",
        )?;
        let rows = stmt.query_map([id.0], |r| {
            Ok(Highlight {
                id: r.get(0)?,
                page: r.get(1)?,
                start: r.get(2)?,
                end: r.get(3)?,
                text: r.get(4)?,
                color: r.get(5)?,
                note: r.get(6)?,
                created_at: r.get(7)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Change which characters a highlight covers (after merging or erasing part of it).
    pub fn set_highlight_range(
        &self,
        highlight: i64,
        start: u32,
        end: u32,
        text: &str,
    ) -> Result<()> {
        self.conn.execute(
            "UPDATE highlights SET start = ?2, end = ?3, text = ?4 WHERE id = ?1",
            params![highlight, start, end, text],
        )?;
        Ok(())
    }

    pub fn delete_highlight(&self, highlight: i64) -> Result<()> {
        self.conn
            .execute("DELETE FROM highlights WHERE id = ?1", [highlight])?;
        Ok(())
    }

    pub fn set_highlight_note(&self, highlight: i64, note: &str) -> Result<()> {
        self.conn.execute(
            "UPDATE highlights SET note = ?2 WHERE id = ?1",
            params![highlight, note.trim()],
        )?;
        Ok(())
    }

    pub fn set_highlight_color(&self, highlight: i64, color: u8) -> Result<()> {
        self.conn.execute(
            "UPDATE highlights SET color = ?2 WHERE id = ?1",
            params![highlight, color],
        )?;
        Ok(())
    }

    // ---------------------------------------------------------------- notes

    /// Create or replace the note on `page`. An empty/whitespace body deletes it.
    pub fn save_note(&self, id: BookId, page: u32, body: &str) -> Result<()> {
        if body.trim().is_empty() {
            return self.delete_note(id, page);
        }
        let ts = now();
        self.conn.execute(
            "INSERT INTO notes (book_id, page, body, created_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?4)
             ON CONFLICT(book_id, page) DO UPDATE SET body = excluded.body,
                                                      updated_at = excluded.updated_at",
            params![id.0, page, body, ts],
        )?;
        Ok(())
    }

    pub fn delete_note(&self, id: BookId, page: u32) -> Result<()> {
        self.conn.execute(
            "DELETE FROM notes WHERE book_id = ?1 AND page = ?2",
            params![id.0, page],
        )?;
        Ok(())
    }

    pub fn note(&self, id: BookId, page: u32) -> Result<Option<Note>> {
        Ok(self
            .conn
            .query_row(
                "SELECT id, page, body, updated_at FROM notes WHERE book_id = ?1 AND page = ?2",
                params![id.0, page],
                row_to_note,
            )
            .optional()?)
    }

    pub fn notes(&self, id: BookId) -> Result<Vec<Note>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT id, page, body, updated_at FROM notes WHERE book_id = ?1 ORDER BY page",
        )?;
        let rows = stmt.query_map([id.0], row_to_note)?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

fn row_to_book(r: &rusqlite::Row<'_>) -> rusqlite::Result<BookRecord> {
    Ok(BookRecord {
        id: BookId(r.get(0)?),
        path: PathBuf::from(r.get::<_, String>(1)?),
        title: r.get(2)?,
        page_count: r.get(3)?,
        current_page: r.get(4)?,
        last_opened: r.get(5)?,
        cover_rgb: r.get::<_, Option<i64>>(6)?.map(|v| v as u32),
    })
}

fn row_to_note(r: &rusqlite::Row<'_>) -> rusqlite::Result<Note> {
    Ok(Note {
        id: r.get(0)?,
        page: r.get(1)?,
        body: r.get(2)?,
        updated_at: r.get(3)?,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lib_with_book() -> (Library, BookId) {
        let lib = Library::open_in_memory().unwrap();
        let rec = lib
            .open_book(Path::new("C:/books/rust.pdf"), "Rust", 120)
            .unwrap();
        (lib, rec.id)
    }

    #[test]
    fn reopening_keeps_progress_and_updates_metadata() {
        let (lib, id) = lib_with_book();
        lib.set_progress(id, 42).unwrap();
        let again = lib
            .open_book(Path::new("C:/books/rust.pdf"), "Rust 2e", 130)
            .unwrap();
        assert_eq!(again.id, id);
        assert_eq!(again.current_page, 42);
        assert_eq!(again.title, "Rust 2e");
        assert_eq!(again.page_count, 130);
    }

    #[test]
    fn recent_shelf_orders_by_last_opened() {
        let lib = Library::open_in_memory().unwrap();
        let a = lib.open_book(Path::new("a.pdf"), "A", 1).unwrap();
        let b = lib.open_book(Path::new("b.pdf"), "B", 1).unwrap();
        // Force distinct timestamps without sleeping.
        lib.conn
            .execute("UPDATE books SET last_opened = 1 WHERE id = ?1", [a.id.0])
            .unwrap();
        lib.conn
            .execute("UPDATE books SET last_opened = 2 WHERE id = ?1", [b.id.0])
            .unwrap();
        let titles: Vec<_> = lib
            .recent_books(10)
            .unwrap()
            .into_iter()
            .map(|b| b.title)
            .collect();
        assert_eq!(titles, ["B", "A"]);
    }

    #[test]
    fn bookmarks_toggle_and_list() {
        let (lib, id) = lib_with_book();
        assert!(lib.toggle_bookmark(id, 7, "Ch. 2").unwrap());
        assert!(lib.toggle_bookmark(id, 3, "").unwrap());
        assert_eq!(
            lib.bookmarks(id)
                .unwrap()
                .iter()
                .map(|b| b.page)
                .collect::<Vec<_>>(),
            [3, 7]
        );
        assert!(!lib.toggle_bookmark(id, 7, "").unwrap());
        assert!(!lib.is_bookmarked(id, 7).unwrap());
    }

    #[test]
    fn notes_upsert_and_delete_on_empty() {
        let (lib, id) = lib_with_book();
        lib.save_note(id, 5, "first").unwrap();
        lib.save_note(id, 5, "second").unwrap();
        assert_eq!(lib.note(id, 5).unwrap().unwrap().body, "second");
        assert_eq!(lib.notes(id).unwrap().len(), 1);
        lib.save_note(id, 5, "   ").unwrap();
        assert!(lib.note(id, 5).unwrap().is_none());
    }

    #[test]
    fn forgetting_a_book_cascades() {
        let (lib, id) = lib_with_book();
        lib.add_bookmark(id, 1, "").unwrap();
        lib.save_note(id, 1, "x").unwrap();
        lib.forget_book(id).unwrap();
        assert!(lib.book(id).unwrap().is_none());
        assert!(lib.bookmarks(id).unwrap().is_empty());
        assert!(lib.notes(id).unwrap().is_empty());
    }

    #[test]
    fn highlights_crud_and_cascade() {
        let (lib, id) = lib_with_book();
        let h = lib.add_highlight(id, 4, 10, 25, "a passage", 0).unwrap();
        lib.add_highlight(id, 2, 0, 5, "first", 1).unwrap();
        lib.set_highlight_note(h, "  why this matters ").unwrap();
        lib.set_highlight_color(h, 2).unwrap();
        let all = lib.highlights(id).unwrap();
        assert_eq!(all.iter().map(|h| h.page).collect::<Vec<_>>(), [2, 4]);
        assert_eq!(
            (all[1].note.as_str(), all[1].color),
            ("why this matters", 2)
        );
        lib.delete_highlight(h).unwrap();
        assert_eq!(lib.highlights(id).unwrap().len(), 1);
        lib.forget_book(id).unwrap();
        assert!(lib.highlights(id).unwrap().is_empty());
    }

    #[test]
    fn settings_roundtrip() {
        let lib = Library::open_in_memory().unwrap();
        assert_eq!(lib.setting("room.weather").unwrap(), None);
        lib.set_setting("room.weather", "rain").unwrap();
        lib.set_setting("room.weather", "snow").unwrap();
        assert_eq!(
            lib.setting("room.weather").unwrap().as_deref(),
            Some("snow")
        );
    }

    #[test]
    fn migrations_are_idempotent_on_disk() {
        let dir = std::env::temp_dir().join(format!("bookify-test-{}", std::process::id()));
        let db = dir.join("lib.sqlite3");
        {
            let lib = Library::open(&db).unwrap();
            lib.open_book(Path::new("x.pdf"), "X", 3).unwrap();
        }
        let lib = Library::open(&db).unwrap();
        assert_eq!(lib.recent_books(5).unwrap().len(), 1);
        drop(lib);
        let _ = std::fs::remove_dir_all(dir);
    }
}
