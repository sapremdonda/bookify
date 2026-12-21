//! Study tools: reading-time tracking, the focus (Pomodoro) timer and flashcard
//! review of highlights.

use std::time::{Duration, Instant};

use book_state::{BookId, Card, Grade, Library};

/// Today's day number (days since 1970-01-01 in local time).
pub fn today() -> i64 {
    day_of(chrono::Local::now().date_naive())
}

pub fn day_of(d: chrono::NaiveDate) -> i64 {
    d.signed_duration_since(chrono::NaiveDate::default())
        .num_days()
}

/// Short weekday name of a day number ("Mon").
pub fn weekday_label(day: i64) -> String {
    (chrono::NaiveDate::default() + chrono::Duration::days(day))
        .format("%a")
        .to_string()
}

// ------------------------------------------------------------------ reading time

/// Counts time spent actually reading: a book is open, the window has focus and the
/// reader did something (or was being read to) in the last two minutes.
pub struct ReadingTracker {
    book: Option<BookId>,
    seconds: f64,
    pages: i64,
    last_activity: Instant,
    last_flush: Instant,
    /// Unsaved seconds from earlier flushes are added to this for the live display.
    pub today_saved: i64,
}

const IDLE_AFTER: Duration = Duration::from_secs(120);
const FLUSH_EVERY: Duration = Duration::from_secs(30);

impl ReadingTracker {
    pub fn new(library: &Library) -> Self {
        let now = Instant::now();
        let today = today();
        let today_saved = library
            .reading_days(today)
            .ok()
            .and_then(|d| d.first().map(|d| d.seconds))
            .unwrap_or(0);
        Self {
            book: None,
            seconds: 0.0,
            pages: 0,
            last_activity: now,
            last_flush: now,
            today_saved,
        }
    }

    pub fn activity(&mut self) {
        self.last_activity = Instant::now();
    }

    pub fn page_turned(&mut self, pages: i64) {
        self.pages += pages;
        self.activity();
    }

    /// Call every frame (and on idle wake-ups) with how long has passed.
    pub fn tick(&mut self, library: &Library, book: Option<BookId>, focused: bool, dt: f64) {
        if book != self.book {
            self.flush(library);
            self.book = book;
            self.activity();
        }
        let active = self.book.is_some() && focused && self.last_activity.elapsed() < IDLE_AFTER;
        if active {
            self.seconds += dt.min(1.0);
        }
        if self.last_flush.elapsed() >= FLUSH_EVERY {
            self.flush(library);
        }
    }

    /// Write the time counted so far.
    pub fn flush(&mut self, library: &Library) {
        self.last_flush = Instant::now();
        let secs = self.seconds.floor() as i64;
        let Some(book) = self.book else {
            self.seconds = 0.0;
            self.pages = 0;
            return;
        };
        if secs == 0 && self.pages == 0 {
            return;
        }
        if let Err(e) = library.log_reading(book, today(), secs, self.pages) {
            log::warn!("saving reading time failed: {e}");
            return;
        }
        self.today_saved += secs;
        self.seconds -= secs as f64;
        self.pages = 0;
    }

    /// Seconds read today, including what is not saved yet.
    pub fn today_seconds(&self) -> i64 {
        self.today_saved + self.seconds as i64
    }
}

// ------------------------------------------------------------------ focus timer

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    Idle,
    Focus,
    Break { long: bool },
}

/// A Pomodoro timer: focus, short break, focus, … and a long break every fourth.
pub struct FocusTimer {
    pub phase: Phase,
    pub focus_minutes: u32,
    pub break_minutes: u32,
    remaining: Duration,
    paused: bool,
    /// Focus sessions finished since the app started (for the long-break rhythm).
    finished: u32,
    /// Focus sessions finished today (shown in the stats).
    pub finished_today: u32,
    /// 0..1, eased: how far the room is into "break mode" (lamp dims, birds louder).
    pub break_mix: f32,
}

/// What happened this tick.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FocusEvent {
    BreakStarted,
    FocusStarted,
}

impl FocusTimer {
    pub fn new(library: &Library) -> Self {
        let get = |k: &str, d: u32| {
            library
                .setting(k)
                .ok()
                .flatten()
                .and_then(|v| v.parse().ok())
                .unwrap_or(d)
        };
        let finished_today = library
            .setting("focus.day")
            .ok()
            .flatten()
            .filter(|d| *d == today().to_string())
            .and_then(|_| library.setting("focus.done").ok().flatten())
            .and_then(|v| v.parse().ok())
            .unwrap_or(0);
        Self {
            phase: Phase::Idle,
            focus_minutes: get("focus.minutes", 25).clamp(1, 120),
            break_minutes: get("focus.break", 5).clamp(1, 60),
            remaining: Duration::ZERO,
            paused: false,
            finished: 0,
            finished_today,
            break_mix: 0.0,
        }
    }

    pub fn save(&self, library: &Library) {
        let _ = library.set_setting("focus.minutes", &self.focus_minutes.to_string());
        let _ = library.set_setting("focus.break", &self.break_minutes.to_string());
        let _ = library.set_setting("focus.day", &today().to_string());
        let _ = library.set_setting("focus.done", &self.finished_today.to_string());
    }

    pub fn start(&mut self) {
        self.phase = Phase::Focus;
        self.remaining = Duration::from_secs(self.focus_minutes as u64 * 60);
        self.paused = false;
    }

    pub fn stop(&mut self) {
        self.phase = Phase::Idle;
        self.paused = false;
    }

    pub fn toggle_pause(&mut self) {
        if self.phase != Phase::Idle {
            self.paused = !self.paused;
        }
    }

    pub fn paused(&self) -> bool {
        self.paused
    }

    /// End the current phase now.
    pub fn skip(&mut self) -> Option<FocusEvent> {
        if self.phase == Phase::Idle {
            return None;
        }
        self.remaining = Duration::ZERO;
        self.paused = false;
        self.advance()
    }

    pub fn remaining_secs(&self) -> u32 {
        self.remaining.as_secs_f32().ceil() as u32
    }

    pub fn tick(&mut self, dt: f32) -> Option<FocusEvent> {
        let on_break = matches!(self.phase, Phase::Break { .. });
        let goal = if on_break { 1.0 } else { 0.0 };
        self.break_mix += (goal - self.break_mix) * (1.0 - (-dt * 0.8).exp());
        if self.phase == Phase::Idle || self.paused {
            return None;
        }
        self.remaining = self
            .remaining
            .saturating_sub(Duration::from_secs_f32(dt.max(0.0)));
        if self.remaining.is_zero() {
            self.advance()
        } else {
            None
        }
    }

    fn advance(&mut self) -> Option<FocusEvent> {
        match self.phase {
            Phase::Focus => {
                self.finished += 1;
                self.finished_today += 1;
                let long = self.finished % 4 == 0;
                let minutes = if long {
                    self.break_minutes * 3
                } else {
                    self.break_minutes
                };
                self.phase = Phase::Break { long };
                self.remaining = Duration::from_secs(minutes as u64 * 60);
                Some(FocusEvent::BreakStarted)
            }
            Phase::Break { .. } => {
                self.start();
                Some(FocusEvent::FocusStarted)
            }
            Phase::Idle => None,
        }
    }

    /// Whether the timer needs the app to keep waking up.
    pub fn is_running(&self) -> bool {
        (self.phase != Phase::Idle && !self.paused)
            || (self.break_mix > 0.002 && self.break_mix < 0.998)
    }
}

// ------------------------------------------------------------------ flashcards

/// Hide the most telling words of a passage: "The ____ of the ____ …".
pub fn cloze(text: &str) -> String {
    let words: Vec<&str> = text.split_whitespace().collect();
    let core = |w: &str| {
        w.trim_matches(|c: char| !c.is_alphanumeric())
            .chars()
            .count()
    };
    // Blank about one word in seven (at least one), longest words first.
    let want = (words.len() / 7).max(1);
    let mut order: Vec<usize> = (0..words.len()).filter(|&i| core(words[i]) >= 4).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(core(words[i])), i));
    order.truncate(want);
    if order.is_empty() && !words.is_empty() {
        // Only short words: hide the longest one anyway.
        let i = (0..words.len())
            .max_by_key(|&i| core(words[i]))
            .unwrap_or(0);
        order.push(i);
    }
    words
        .iter()
        .enumerate()
        .map(|(i, w)| {
            if order.contains(&i) {
                let lead: String = w.chars().take_while(|c| !c.is_alphanumeric()).collect();
                let trail: String = w
                    .chars()
                    .rev()
                    .take_while(|c| !c.is_alphanumeric())
                    .collect::<String>()
                    .chars()
                    .rev()
                    .collect();
                format!("{lead}{}{trail}", "_".repeat(core(w).clamp(3, 10)))
            } else {
                (*w).to_owned()
            }
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// A flashcard review in progress.
#[derive(Default)]
pub struct Review {
    pub queue: Vec<Card>,
    pub front: String,
    pub reviewed: usize,
    /// Only this book's cards (else all books).
    pub book: Option<BookId>,
}

impl Review {
    pub fn start(&mut self, library: &Library, book: Option<BookId>) {
        self.book = book;
        self.reviewed = 0;
        self.queue = library.due_cards(book, today(), 200).unwrap_or_default();
        self.prepare();
    }

    fn prepare(&mut self) {
        self.front = self
            .queue
            .first()
            .map(|c| cloze(&c.text))
            .unwrap_or_default();
    }

    pub fn current(&self) -> Option<&Card> {
        self.queue.first()
    }

    pub fn answer(&mut self, library: &Library, grade: Grade) {
        if self.queue.is_empty() {
            return;
        }
        let card = self.queue.remove(0);
        match library.review_card(&card, grade, today()) {
            Ok(state) => {
                self.reviewed += 1;
                if grade == Grade::Again {
                    // See it again at the end of this session.
                    self.queue.push(Card { state, ..card });
                }
            }
            Err(e) => log::warn!("saving card review failed: {e}"),
        }
        self.prepare();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cloze_hides_long_words_keeping_punctuation() {
        let c = cloze("Photosynthesis converts light into chemical energy, mostly.");
        assert!(c.starts_with("__________ converts"), "{c}");
        assert_eq!(cloze("a cat"), "a ___");
        assert_eq!(cloze(""), "");
        let c = cloze("(Mitochondria)");
        assert_eq!(c, "(__________)");
    }

    #[test]
    fn focus_timer_cycles_with_a_long_break() {
        let lib = Library::open_in_memory().unwrap();
        let mut t = FocusTimer::new(&lib);
        t.focus_minutes = 1;
        t.break_minutes = 1;
        t.start();
        let mut events = Vec::new();
        for _ in 0..8 {
            events.push(t.skip());
        }
        assert_eq!(events[0], Some(FocusEvent::BreakStarted));
        assert_eq!(events[1], Some(FocusEvent::FocusStarted));
        assert_eq!(t.finished_today, 4);
        assert_eq!(t.phase, Phase::Focus);
        // The fourth break was the long one.
        t.focus_minutes = 1;
        t.start();
        assert!(t.tick(30.0).is_none());
        assert_eq!(t.tick(31.0), Some(FocusEvent::BreakStarted));
        assert_eq!(t.phase, Phase::Break { long: false });
        t.toggle_pause();
        assert!(t.tick(1000.0).is_none());
    }

    #[test]
    fn day_numbers() {
        assert_eq!(
            day_of(chrono::NaiveDate::from_ymd_opt(1970, 1, 2).unwrap()),
            1
        );
        assert_eq!(weekday_label(0), "Thu");
    }
}
