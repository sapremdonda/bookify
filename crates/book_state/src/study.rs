//! Study data: reading time per day, and spaced-repetition flashcards made from
//! highlights.
//!
//! Days are passed in by the caller as a day number (days since 1970-01-01 in the
//! reader's local time zone), so this module never deals with time zones.

use rusqlite::params;

use crate::library::{BookId, Library, Result};

/// Reading done on one day.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct DayLog {
    pub day: i64,
    pub seconds: i64,
    pub pages: i64,
}

/// Totals across days for the stats window.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ReadingTotals {
    pub seconds: i64,
    pub pages: i64,
    pub days: i64,
}

/// A highlight as a flashcard.
#[derive(Debug, Clone, PartialEq)]
pub struct Card {
    pub highlight_id: i64,
    pub book_id: BookId,
    pub book_title: String,
    pub page: u32,
    pub text: String,
    pub note: String,
    pub state: CardState,
}

/// Scheduling state (SM-2 style).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct CardState {
    /// Day number the card is next due (new cards: due now).
    pub due: i64,
    /// Days until the following review.
    pub interval: f64,
    pub ease: f64,
    pub reps: u32,
    pub lapses: u32,
}

impl CardState {
    pub fn new(today: i64) -> Self {
        Self {
            due: today,
            interval: 0.0,
            ease: 2.5,
            reps: 0,
            lapses: 0,
        }
    }
}

/// How well a card was remembered.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Grade {
    Again,
    Hard,
    Good,
    Easy,
}

/// Next state after answering a card on `today`.
pub fn schedule(prev: CardState, grade: Grade, today: i64) -> CardState {
    let mut s = prev;
    match grade {
        Grade::Again => {
            s.lapses += 1;
            s.reps = 0;
            s.ease = (s.ease - 0.2).max(1.3);
            s.interval = 0.0;
            // Again later today: due immediately (the review session repeats it).
            s.due = today;
            return s;
        }
        Grade::Hard => s.ease = (s.ease - 0.15).max(1.3),
        Grade::Good => {}
        Grade::Easy => s.ease += 0.15,
    }
    s.reps += 1;
    s.interval = match (s.reps, grade) {
        (1, Grade::Easy) => 4.0,
        (1, _) => 1.0,
        (2, Grade::Hard) => 3.0,
        (2, _) => 6.0,
        (_, Grade::Hard) => (prev.interval * 1.2).max(prev.interval + 1.0),
        (_, Grade::Easy) => prev.interval * s.ease * 1.3,
        _ => prev.interval * s.ease,
    };
    s.interval = s.interval.min(3650.0);
    s.due = today + s.interval.round().max(1.0) as i64;
    s
}

impl Library {
    /// Add reading time and pages turned for a book on `day`.
    pub fn log_reading(&self, id: BookId, day: i64, seconds: i64, pages: i64) -> Result<()> {
        self.conn.execute(
            "INSERT INTO reading_log (book_id, day, seconds, pages) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT(book_id, day) DO UPDATE SET
                 seconds = seconds + excluded.seconds, pages = pages + excluded.pages",
            params![id.0, day, seconds, pages],
        )?;
        Ok(())
    }

    /// Reading per day from `since` (inclusive) onwards, all books together, oldest first.
    pub fn reading_days(&self, since: i64) -> Result<Vec<DayLog>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT day, SUM(seconds), SUM(pages) FROM reading_log
             WHERE day >= ?1 GROUP BY day ORDER BY day",
        )?;
        let rows = stmt.query_map([since], |r| {
            Ok(DayLog {
                day: r.get(0)?,
                seconds: r.get(1)?,
                pages: r.get(2)?,
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// All-time totals, for one book or for everything.
    pub fn reading_totals(&self, book: Option<BookId>) -> Result<ReadingTotals> {
        let id = book.map(|b| b.0);
        Ok(self.conn.query_row(
            "SELECT COALESCE(SUM(seconds), 0), COALESCE(SUM(pages), 0), COUNT(DISTINCT day)
             FROM reading_log WHERE ?1 IS NULL OR book_id = ?1",
            [id],
            |r| {
                Ok(ReadingTotals {
                    seconds: r.get(0)?,
                    pages: r.get(1)?,
                    days: r.get(2)?,
                })
            },
        )?)
    }

    /// Days in a row with some reading, ending today (or yesterday, if nothing yet today).
    pub fn reading_streak(&self, today: i64) -> Result<i64> {
        let days = self.reading_days(today - 3650)?;
        let read: std::collections::HashSet<i64> = days
            .iter()
            .filter(|d| d.seconds >= 60)
            .map(|d| d.day)
            .collect();
        let mut day = if read.contains(&today) {
            today
        } else {
            today - 1
        };
        let mut streak = 0;
        while read.contains(&day) {
            streak += 1;
            day -= 1;
        }
        Ok(streak)
    }

    /// Flashcards due on `today` (every highlight is a card; new ones are due at once),
    /// for one book or all books, oldest due first.
    pub fn due_cards(&self, book: Option<BookId>, today: i64, limit: usize) -> Result<Vec<Card>> {
        let id = book.map(|b| b.0);
        let mut stmt = self.conn.prepare_cached(
            "SELECT h.id, h.book_id, b.title, h.page, h.text, h.note,
                    COALESCE(c.due, ?2), COALESCE(c.interval, 0), COALESCE(c.ease, 2.5),
                    COALESCE(c.reps, 0), COALESCE(c.lapses, 0)
             FROM highlights h
             JOIN books b ON b.id = h.book_id
             LEFT JOIN cards c ON c.highlight_id = h.id
             WHERE (?1 IS NULL OR h.book_id = ?1) AND COALESCE(c.due, ?2) <= ?2
             ORDER BY COALESCE(c.due, ?2), h.created_at
             LIMIT ?3",
        )?;
        let rows = stmt.query_map(params![id, today, limit as i64], |r| {
            Ok(Card {
                highlight_id: r.get(0)?,
                book_id: BookId(r.get(1)?),
                book_title: r.get(2)?,
                page: r.get(3)?,
                text: r.get(4)?,
                note: r.get(5)?,
                state: CardState {
                    due: r.get(6)?,
                    interval: r.get(7)?,
                    ease: r.get(8)?,
                    reps: r.get(9)?,
                    lapses: r.get(10)?,
                },
            })
        })?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }

    /// Number of cards due on `today`.
    pub fn due_count(&self, book: Option<BookId>, today: i64) -> Result<usize> {
        let id = book.map(|b| b.0);
        let n: i64 = self.conn.query_row(
            "SELECT COUNT(*) FROM highlights h LEFT JOIN cards c ON c.highlight_id = h.id
             WHERE (?1 IS NULL OR h.book_id = ?1) AND COALESCE(c.due, ?2) <= ?2",
            params![id, today],
            |r| r.get(0),
        )?;
        Ok(n as usize)
    }

    /// Record an answer; returns the new state.
    pub fn review_card(&self, card: &Card, grade: Grade, today: i64) -> Result<CardState> {
        let s = schedule(card.state, grade, today);
        self.conn.execute(
            "INSERT INTO cards (highlight_id, due, interval, ease, reps, lapses)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(highlight_id) DO UPDATE SET due = excluded.due,
                 interval = excluded.interval, ease = excluded.ease,
                 reps = excluded.reps, lapses = excluded.lapses",
            params![
                card.highlight_id,
                s.due,
                s.interval,
                s.ease,
                s.reps,
                s.lapses
            ],
        )?;
        Ok(s)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schedule_grows_and_resets() {
        let mut s = CardState::new(100);
        s = schedule(s, Grade::Good, 100);
        assert_eq!((s.interval, s.due), (1.0, 101));
        s = schedule(s, Grade::Good, 101);
        assert_eq!((s.interval, s.due), (6.0, 107));
        s = schedule(s, Grade::Good, 107);
        assert_eq!(s.interval, 15.0);
        let easy = schedule(s, Grade::Easy, 122);
        let hard = schedule(s, Grade::Hard, 122);
        assert!(easy.interval > hard.interval && hard.interval >= 16.0);
        assert!(easy.ease > hard.ease);
        let again = schedule(s, Grade::Again, 122);
        assert_eq!((again.reps, again.lapses, again.due), (0, 1, 122));
        assert!(again.ease < s.ease);
        assert!(schedule(CardState { ease: 1.3, ..s }, Grade::Hard, 0).ease >= 1.3);
    }

    #[test]
    fn reading_log_stats_and_streak() {
        let lib = Library::open_in_memory().unwrap();
        let a = lib
            .open_book(std::path::Path::new("/a.pdf"), "A", 10)
            .unwrap()
            .id;
        let b = lib
            .open_book(std::path::Path::new("/b.pdf"), "B", 10)
            .unwrap()
            .id;
        lib.log_reading(a, 10, 600, 4).unwrap();
        lib.log_reading(a, 10, 60, 1).unwrap();
        lib.log_reading(b, 11, 300, 2).unwrap();
        lib.log_reading(a, 12, 30, 0).unwrap(); // under a minute: not a streak day
        let days = lib.reading_days(0).unwrap();
        assert_eq!(
            days[0],
            DayLog {
                day: 10,
                seconds: 660,
                pages: 5
            }
        );
        assert_eq!(lib.reading_totals(Some(a)).unwrap().seconds, 690);
        assert_eq!(lib.reading_totals(None).unwrap().days, 3);
        assert_eq!(lib.reading_streak(12).unwrap(), 2);
        assert_eq!(lib.reading_streak(14).unwrap(), 0);
    }

    #[test]
    fn cards_come_from_highlights() {
        let lib = Library::open_in_memory().unwrap();
        let a = lib
            .open_book(std::path::Path::new("/a.pdf"), "A", 10)
            .unwrap()
            .id;
        lib.add_highlight(a, 1, 0, 5, "first", 0).unwrap();
        lib.add_highlight(a, 2, 0, 5, "second", 0).unwrap();
        assert_eq!(lib.due_count(None, 50).unwrap(), 2);
        let cards = lib.due_cards(Some(a), 50, 10).unwrap();
        assert_eq!(cards[0].book_title, "A");
        let s = lib.review_card(&cards[0], Grade::Good, 50).unwrap();
        assert_eq!(s.due, 51);
        assert_eq!(lib.due_count(Some(a), 50).unwrap(), 1);
        assert_eq!(lib.due_count(Some(a), 51).unwrap(), 2);
        lib.delete_highlight(cards[0].highlight_id).unwrap();
        assert_eq!(lib.due_count(None, 51).unwrap(), 1);
    }
}
