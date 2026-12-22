//! Study panels: focus timer, reading statistics, flashcard review, read aloud.

use egui::{Align2, Color32, RichText, Ui, Vec2};

use super::{overlay_frame, scroll_body, Hud, HudAction, Slot};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum FocusPhase {
    #[default]
    Idle,
    Focus,
    ShortBreak,
    LongBreak,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct FocusView {
    pub phase: FocusPhase,
    pub remaining_secs: u32,
    pub paused: bool,
    pub focus_minutes: u32,
    pub break_minutes: u32,
    pub finished_today: u32,
}

/// Reading statistics.
#[derive(Debug, Clone, Copy, Default)]
pub struct StatsView<'a> {
    pub today_secs: i64,
    pub streak_days: i64,
    /// Last seven days, oldest first: (weekday label, seconds, pages).
    pub week: &'a [(String, i64, i64)],
    pub total_secs: i64,
    pub total_pages: i64,
    /// This book (when one is open).
    pub book_secs: Option<i64>,
    pub book_pages: Option<i64>,
}

/// The flashcard being reviewed.
#[derive(Debug, Clone, Copy)]
pub struct CardView<'a> {
    pub front: &'a str,
    pub back: &'a str,
    pub note: &'a str,
    pub source: &'a str,
    pub page: u32,
    pub left_in_session: usize,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct StudyView<'a> {
    pub focus: FocusView,
    pub stats: StatsView<'a>,
    pub cards_due: usize,
    pub card: Option<CardView<'a>>,
    pub reviewed: usize,
    pub reviewing: bool,
    pub speech_available: bool,
    pub speaking: bool,
    pub speech_rate: i32,
}

pub fn fmt_duration(secs: i64) -> String {
    let m = secs / 60;
    if m < 60 {
        format!("{m} min")
    } else {
        format!("{}h {:02}m", m / 60, m % 60)
    }
}

fn mmss(secs: u32) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

impl Hud {
    /// Top-bar study buttons.
    pub(super) fn study_buttons(
        &mut self,
        ui: &mut Ui,
        study: &StudyView<'_>,
        book_open: bool,
        actions: &mut Vec<HudAction>,
    ) {
        let f = &study.focus;
        let timer = match f.phase {
            FocusPhase::Idle => "⏱".to_owned(),
            FocusPhase::Focus => format!("⏱ {}", mmss(f.remaining_secs)),
            _ => format!("☕ {}", mmss(f.remaining_secs)),
        };
        ui.toggle_value(&mut self.focus_open, timer)
            .on_hover_text("Focus timer (T)");
        ui.toggle_value(&mut self.stats_open, "📊")
            .on_hover_text("Reading statistics");
        let cards = if study.cards_due > 0 {
            format!("🃏 {}", study.cards_due)
        } else {
            "🃏".to_owned()
        };
        if ui
            .toggle_value(&mut self.cards_open, cards)
            .on_hover_text("Flashcards from your highlights")
            .clicked()
            && self.cards_open
            && !study.reviewing
        {
            actions.push(HudAction::StartReview);
        }
        if book_open {
            let tip = if study.speech_available {
                "Read aloud, turning pages as it goes (R)"
            } else {
                "Read aloud needs a speech engine (built into Windows)"
            };
            if ui
                .add_enabled(
                    study.speech_available,
                    egui::Button::selectable(study.speaking, "🎧"),
                )
                .on_hover_text(tip)
                .clicked()
            {
                actions.push(HudAction::ToggleReadAloud);
            }
        }
    }

    pub(super) fn focus_panel(
        &mut self,
        ctx: &egui::Context,
        night: bool,
        study: &StudyView<'_>,
        actions: &mut Vec<HudAction>,
    ) {
        let body_h = self.body_height();
        let f = &study.focus;
        self.place(
                ctx,
                egui::Window::new("⏱ Focus timer"),
                Slot::Center,
                false,
            )
            .resizable(false)
            .collapsible(false)
            .frame(overlay_frame(night))
            .open(&mut self.focus_open)
            .show(ctx, |ui| {
                scroll_body(ui, body_h, |ui| {
                let (title, colour) = match f.phase {
                    FocusPhase::Idle => ("Ready when you are", None),
                    FocusPhase::Focus => ("Focus", Some(Color32::from_rgb(220, 90, 60))),
                    FocusPhase::ShortBreak => ("Short break", Some(Color32::from_rgb(70, 160, 90))),
                    FocusPhase::LongBreak => ("Long break", Some(Color32::from_rgb(70, 140, 200))),
                };
                ui.vertical_centered(|ui| {
                    let mut t = RichText::new(title).strong();
                    if let Some(c) = colour {
                        t = t.color(c);
                    }
                    ui.label(t);
                    let big = if f.phase == FocusPhase::Idle {
                        mmss(f.focus_minutes * 60)
                    } else {
                        mmss(f.remaining_secs)
                    };
                    ui.label(RichText::new(big).size(40.0).monospace());
                });
                ui.horizontal(|ui| {
                    if f.phase == FocusPhase::Idle {
                        if ui.button("⏵ Start").clicked() {
                            actions.push(HudAction::FocusStart);
                        }
                    } else {
                        let label = if f.paused { "⏵ Resume" } else { "⏸ Pause" };
                        if ui.button(label).clicked() {
                            actions.push(HudAction::FocusPause);
                        }
                        if ui.button("⏭ Skip").on_hover_text("End this phase now").clicked() {
                            actions.push(HudAction::FocusSkip);
                        }
                        if ui.button("⏹ Stop").clicked() {
                            actions.push(HudAction::FocusStop);
                        }
                    }
                });
                ui.separator();
                let mut fm = f.focus_minutes;
                let mut bm = f.break_minutes;
                ui.add(egui::Slider::new(&mut fm, 5..=90).text("min focus"));
                ui.add(egui::Slider::new(&mut bm, 1..=30).text("min break"));
                if fm != f.focus_minutes || bm != f.break_minutes {
                    actions.push(HudAction::SetFocusLengths { focus: fm, rest: bm });
                }
                ui.weak("Every fourth break is three times as long. On breaks the lamp dims and the birds outside get louder.");
                ui.label(format!("Sessions finished today: {}", f.finished_today));
            });
            });
    }

    pub(super) fn stats_panel(&mut self, ctx: &egui::Context, night: bool, study: &StudyView<'_>) {
        let body_h = self.body_height();
        let s = &study.stats;
        self.place(
                ctx,
                egui::Window::new("📊 Reading statistics"),
                Slot::Center,
                false,
            )
            .default_width(320.0)
            .resizable(false)
            .collapsible(false)
            .frame(overlay_frame(night))
            .open(&mut self.stats_open)
            .show(ctx, |ui| {
                scroll_body(ui, body_h, |ui| {
                egui::Grid::new("stats_grid").num_columns(2).spacing([18.0, 6.0]).show(ui, |ui| {
                    ui.label("Today");
                    ui.label(RichText::new(fmt_duration(s.today_secs)).strong());
                    ui.end_row();
                    ui.label("Streak");
                    let days = if s.streak_days == 1 { "day" } else { "days" };
                    ui.label(RichText::new(format!("{} {days}", s.streak_days)).strong());
                    ui.end_row();
                    if let (Some(secs), Some(pages)) = (s.book_secs, s.book_pages) {
                        ui.label("This book");
                        ui.label(format!("{} · {pages} pages turned", fmt_duration(secs)));
                        ui.end_row();
                    }
                    ui.label("All books");
                    ui.label(format!("{} · {} pages turned", fmt_duration(s.total_secs), s.total_pages));
                    ui.end_row();
                    if s.total_secs >= 600 {
                        ui.label("Pace");
                        let per_hour = s.total_pages as f64 * 3600.0 / s.total_secs as f64;
                        ui.label(format!("{per_hour:.0} pages an hour"));
                        ui.end_row();
                    }
                    ui.label("Focus sessions today");
                    ui.label(study.focus.finished_today.to_string());
                    ui.end_row();
                });
                ui.separator();
                ui.label(RichText::new("Last 7 days").strong());
                week_chart(ui, s.week);
                ui.weak("Time counts while a book is open, the window is active and you've done something in the last two minutes.");
            });
            });
    }

    pub(super) fn cards_panel(
        &mut self,
        ctx: &egui::Context,
        night: bool,
        study: &StudyView<'_>,
        actions: &mut Vec<HudAction>,
    ) {
        let body_h = self.body_height();
        let mut open = self.cards_open;
        self.place(
                ctx,
                egui::Window::new("🃏 Flashcards"),
                Slot::Center,
                false,
            )
            .default_width(420.0)
            .resizable(false)
            .collapsible(false)
            .frame(overlay_frame(night))
            .open(&mut open)
            .show(ctx, |ui| {
                scroll_body(ui, body_h, |ui| {
                ui.set_min_width(380.0);
                let Some(card) = study.card else {
                    if study.reviewed > 0 {
                        ui.label(RichText::new(format!("Done! {} cards reviewed.", study.reviewed)).strong());
                    } else {
                        ui.label("No cards due.");
                    }
                    ui.weak("Every highlight becomes a card. Cards come back after 1 day, then 6, then longer and longer gaps, the better you remember them.");
                    if ui.button("Check again").clicked() {
                        actions.push(HudAction::StartReview);
                    }
                    return;
                };
                ui.horizontal(|ui| {
                    ui.weak(format!("{} · p. {}", card.source, card.page + 1));
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        ui.weak(format!("{} left", card.left_in_session));
                    });
                });
                ui.add_space(6.0);
                let text = if self.card_revealed { card.back } else { card.front };
                ui.add(egui::Label::new(RichText::new(text).size(17.0)).wrap());
                if self.card_revealed && !card.note.is_empty() {
                    ui.add_space(4.0);
                    ui.label(RichText::new(card.note).italics());
                }
                ui.add_space(8.0);
                if !self.card_revealed {
                    if ui.button("Show answer (Space)").clicked() || ui.input(|i| i.key_pressed(egui::Key::Space)) {
                        self.card_revealed = true;
                    }
                } else {
                    ui.horizontal(|ui| {
                        for (i, (label, tip)) in [
                            ("1 Again", "Forgot: see it again soon"),
                            ("2 Hard", "Remembered with effort"),
                            ("3 Good", "Remembered"),
                            ("4 Easy", "Instantly"),
                        ]
                        .into_iter()
                        .enumerate()
                        {
                            let key = [egui::Key::Num1, egui::Key::Num2, egui::Key::Num3, egui::Key::Num4][i];
                            if ui.button(label).on_hover_text(tip).clicked() || ui.input(|inp| inp.key_pressed(key)) {
                                actions.push(HudAction::GradeCard(i as u8));
                                self.card_revealed = false;
                            }
                        }
                    });
                }
            });
            });
        if !open {
            self.cards_open = false;
            self.card_revealed = false;
        }
    }
}

fn week_chart(ui: &mut Ui, week: &[(String, i64, i64)]) {
    let h = 90.0;
    let (rect, _) = ui.allocate_exact_size(
        Vec2::new(ui.available_width().max(260.0), h + 18.0),
        egui::Sense::hover(),
    );
    let max = week.iter().map(|d| d.1).max().unwrap_or(0).max(15 * 60) as f32;
    let n = week.len().max(1) as f32;
    let slot = rect.width() / n;
    let painter = ui.painter();
    let bar_col = ui.visuals().selection.bg_fill;
    let text_col = ui.visuals().text_color();
    for (i, (label, secs, _)) in week.iter().enumerate() {
        let x = rect.left() + slot * (i as f32 + 0.5);
        let bh = (*secs as f32 / max * h).max(if *secs > 0 { 2.0 } else { 0.0 });
        let bar = egui::Rect::from_min_max(
            egui::pos2(x - slot * 0.3, rect.top() + h - bh),
            egui::pos2(x + slot * 0.3, rect.top() + h),
        );
        painter.rect_filled(bar, 3.0, bar_col);
        painter.text(
            egui::pos2(x, rect.top() + h + 9.0),
            Align2::CENTER_CENTER,
            label,
            egui::FontId::proportional(11.0),
            text_col,
        );
        if *secs >= 60 {
            painter.text(
                egui::pos2(x, rect.top() + h - bh - 7.0),
                Align2::CENTER_CENTER,
                format!("{}", secs / 60),
                egui::FontId::proportional(10.0),
                text_col,
            );
        }
    }
}
