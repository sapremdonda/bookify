//! `book_state` — everything about *what* is being read, independent of *how* it is drawn.
//!
//! * [`spread`]: maps PDF page indices to two-page book spreads (left/right) and
//!   tracks which spread is current. Pure logic, no I/O, fully unit-tested.
//! * [`library`]: the local SQLite store (`rusqlite`, bundled SQLite) holding the
//!   recent-books shelf, per-book reading progress, bookmarks and per-page notes.
//! * [`study`]: reading time per day and spaced-repetition cards from highlights.

pub mod library;
pub mod spread;
pub mod study;

pub use library::{BookId, BookRecord, Bookmark, Highlight, Library, LibraryError, Note};
pub use spread::{Spread, SpreadLayout};
pub use study::{schedule, Card, CardState, DayLog, Grade, ReadingTotals};
