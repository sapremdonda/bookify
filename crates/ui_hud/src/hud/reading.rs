//! Reading tools: search, highlighter, the Highlights tab and export.

use egui::{Align2, Color32, Key, RichText, Ui, Vec2};

use super::{overlay_frame, BookView, Hud, HudAction};

/// Highlighter pens: colour (linear-ish RGB 0..1, as drawn on the page) and name.
pub const HIGHLIGHT_COLORS: [([f32; 3], &str); 4] = [
    ([1.0, 0.9, 0.35], "Yellow"),
    ([0.62, 0.95, 0.55], "Green"),
    ([0.6, 0.8, 1.0], "Blue"),
    ([1.0, 0.7, 0.82], "Pink"),
];

/// `pen_color` value meaning the eraser.
pub const ERASER: u8 = u8::MAX;

pub fn pen_color32(i: u8) -> Color32 {
    let [r, g, b] = HIGHLIGHT_COLORS[i as usize % HIGHLIGHT_COLORS.len()].0;
    Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
}

#[derive(Debug, Clone, PartialEq)]
pub struct HighlightItem {
    pub id: i64,
    pub page: u32,
    pub color: u8,
    pub text: String,
    pub note: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct SearchItem {
    pub page: u32,
    pub snippet: String,
}

/// Reading-tool state of the open book.
#[derive(Debug, Clone, Copy, Default)]
pub struct ReadingView<'a> {
    pub highlights: &'a [HighlightItem],
    /// The query the hits are for.
    pub search_query: &'a str,
    pub search_hits: &'a [SearchItem],
    pub search_current: Option<usize>,
    /// Pages whose text is indexed, of the total.
    pub text_pages: (usize, usize),
    pub highlighter: bool,
    pub pen_color: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ExportFormat {
    Markdown,
    Word,
}

/// Wait this long after the last keystroke before searching.
const SEARCH_DEBOUNCE: f64 = 0.25;

impl Hud {
    /// Open the search box and put the cursor in it (Ctrl+F).
    pub fn open_search(&mut self) {
        self.search_open = true;
        self.search_focus = true;
    }

    /// Top-bar buttons: search, highlighter and pen colours.
    pub(super) fn reading_buttons(
        &mut self,
        ui: &mut Ui,
        reading: &ReadingView<'_>,
        actions: &mut Vec<HudAction>,
    ) {
        if ui
            .toggle_value(&mut self.search_open, "🔍")
            .on_hover_text("Search the book (Ctrl+F)")
            .clicked()
            && self.search_open
        {
            self.search_focus = true;
        }
        if ui
            .selectable_label(reading.highlighter, "🖊 Highlight")
            .on_hover_text(
                "Highlighter (Ctrl+H): drag over text to highlight it.\nYou can also hold Shift and drag at any time.",
            )
            .clicked()
        {
            actions.push(HudAction::ToggleHighlighter);
        }
        if reading.highlighter {
            for (i, (_, name)) in HIGHLIGHT_COLORS.iter().enumerate() {
                let i = i as u8;
                if swatch(ui, pen_color32(i), reading.pen_color == i)
                    .on_hover_text(*name)
                    .clicked()
                {
                    actions.push(HudAction::SetPenColor(i));
                }
            }
            if ui
                .selectable_label(reading.pen_color == ERASER, "Eraser")
                .on_hover_text(
                    "Drag over highlighted text to erase it, or click a highlight to remove it",
                )
                .clicked()
            {
                actions.push(HudAction::SetPenColor(ERASER));
            }
        }
    }

    pub(super) fn search_window(
        &mut self,
        ctx: &egui::Context,
        night: bool,
        reading: &ReadingView<'_>,
        actions: &mut Vec<HudAction>,
    ) {
        let mut open = self.search_open;
        egui::Window::new("Search")
            .anchor(Align2::LEFT_TOP, Vec2::new(10.0, self.top_bar_bottom))
            .default_width(320.0)
            .default_height(360.0)
            .resizable(true)
            .collapsible(false)
            .frame(overlay_frame(night))
            .open(&mut open)
            .show(ctx, |ui| {
                let now = ui.input(|i| i.time);
                let mut submit = false;
                let mut step = 0isize;
                ui.horizontal(|ui| {
                    let edit = ui.add(
                        egui::TextEdit::singleline(&mut self.search_input)
                            .desired_width(200.0)
                            .hint_text("Find in book…"),
                    );
                    if self.search_focus {
                        edit.request_focus();
                        self.search_focus = false;
                    }
                    if edit.changed() {
                        self.search_dirty_at = Some(now);
                    }
                    if edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                        submit = true;
                        // Keep typing / pressing Enter for the next hit.
                        edit.request_focus();
                    }
                    let any = !reading.search_hits.is_empty();
                    if ui
                        .add_enabled(any, egui::Button::new("⏶"))
                        .on_hover_text("Previous (Shift+Enter)")
                        .clicked()
                    {
                        step = -1;
                    }
                    if ui
                        .add_enabled(any, egui::Button::new("⏷"))
                        .on_hover_text("Next (Enter)")
                        .clicked()
                    {
                        step = 1;
                    }
                });
                let query = self.search_input.trim().to_owned();
                let stale = query != reading.search_query;
                if let Some(t) = self.search_dirty_at {
                    if now - t >= SEARCH_DEBOUNCE || submit {
                        self.search_dirty_at = None;
                        if stale {
                            actions.push(HudAction::Search(query.clone()));
                        }
                    } else {
                        ui.ctx()
                            .request_repaint_after(std::time::Duration::from_secs_f64(
                                SEARCH_DEBOUNCE - (now - t),
                            ));
                    }
                }
                if submit && !stale {
                    step = if ui.input(|i| i.modifiers.shift) {
                        -1
                    } else {
                        1
                    };
                } else if submit && stale && !query.is_empty() {
                    actions.push(HudAction::Search(query.clone()));
                }
                if step != 0 {
                    actions.push(HudAction::SearchStep(step));
                }

                let (done, total) = reading.text_pages;
                if done < total {
                    ui.horizontal(|ui| {
                        ui.spinner();
                        ui.weak(format!("Reading the book's text… {done} / {total} pages"));
                    });
                } else if total > 0 && done == total && reading.search_query.is_empty() {
                    ui.weak("Type a word or phrase. Matches glow orange on the page.");
                }
                if !reading.search_query.is_empty() {
                    let n = reading.search_hits.len();
                    let msg = match (n, reading.search_current) {
                        (0, _) => "No matches".to_owned(),
                        (_, Some(c)) => format!("Match {} of {n}", c + 1),
                        (1, None) => "1 match".to_owned(),
                        _ => format!("{n} matches"),
                    };
                    ui.label(RichText::new(msg).strong());
                }
                ui.separator();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show_rows(ui, 22.0, reading.search_hits.len(), |ui, range| {
                        for i in range {
                            let hit = &reading.search_hits[i];
                            let here = reading.search_current == Some(i);
                            let label = format!("p. {}  ·  {}", hit.page + 1, hit.snippet);
                            let resp = ui.add(egui::Button::selectable(here, label).truncate());
                            if resp.clicked() {
                                actions.push(HudAction::GoToHit(i));
                            }
                            if here && self.scroll_to_hit {
                                resp.scroll_to_me(Some(egui::Align::Center));
                            }
                        }
                    });
                self.scroll_to_hit = false;
            });
        if !open {
            self.search_open = false;
            self.search_input.clear();
            self.search_dirty_at = None;
            if !reading.search_query.is_empty() {
                actions.push(HudAction::Search(String::new()));
            }
        }
    }

    /// Make the results list scroll to the current hit on the next frame.
    pub fn follow_search_hit(&mut self) {
        self.scroll_to_hit = true;
    }

    pub(super) fn highlights_tab(
        &mut self,
        ui: &mut Ui,
        book: &BookView<'_>,
        actions: &mut Vec<HudAction>,
    ) {
        let reading = &book.reading;
        export_row(ui, book, actions);
        ui.separator();
        if reading.highlights.is_empty() {
            ui.weak(
                "No highlights yet. Turn on 🖊 Highlight (Ctrl+H) or hold Shift, then drag over text on the page. The Eraser pen next to the colours removes them again.",
            );
            return;
        }
        let mut last_page = None;
        for h in reading.highlights {
            if last_page != Some(h.page) {
                last_page = Some(h.page);
                if ui
                    .link(RichText::new(format!("Page {}", h.page + 1)).strong())
                    .on_hover_text("Go to page")
                    .clicked()
                {
                    actions.push(HudAction::GoToPage(h.page));
                }
            }
            ui.horizontal(|ui| {
                let (rect, _) = ui.allocate_exact_size(Vec2::new(4.0, 18.0), egui::Sense::hover());
                ui.painter().rect_filled(rect, 2.0, pen_color32(h.color));
                ui.add(egui::Label::new(RichText::new(format!("“{}”", h.text)).italics()).wrap());
            });
            let editing = self
                .highlight_edit
                .as_ref()
                .is_some_and(|(id, _)| *id == h.id);
            if editing {
                let (_, buf) = self.highlight_edit.as_mut().expect("checked");
                ui.add(
                    egui::TextEdit::multiline(buf)
                        .desired_rows(2)
                        .desired_width(f32::INFINITY)
                        .hint_text("Your thoughts on this passage…"),
                );
            } else if !h.note.is_empty() {
                ui.label(&h.note);
            }
            ui.horizontal(|ui| {
                for c in 0..HIGHLIGHT_COLORS.len() as u8 {
                    if swatch(ui, pen_color32(c), h.color == c).clicked() && h.color != c {
                        actions.push(HudAction::SetHighlightColor { id: h.id, color: c });
                    }
                }
                ui.separator();
                if editing {
                    if ui.small_button("💾 Save").clicked() {
                        if let Some((id, note)) = self.highlight_edit.take() {
                            actions.push(HudAction::SetHighlightNote { id, note });
                        }
                    }
                    if ui.small_button("Cancel").clicked() {
                        self.highlight_edit = None;
                    }
                } else {
                    let label = if h.note.is_empty() {
                        "✏ Add note"
                    } else {
                        "✏ Edit"
                    };
                    if ui.small_button(label).clicked() {
                        self.highlight_edit = Some((h.id, h.note.clone()));
                    }
                }
                if ui
                    .small_button("🗑")
                    .on_hover_text("Remove highlight")
                    .clicked()
                {
                    actions.push(HudAction::DeleteHighlight(h.id));
                }
            });
            ui.add_space(4.0);
        }
    }
}

pub(super) fn export_row(ui: &mut Ui, book: &BookView<'_>, actions: &mut Vec<HudAction>) {
    let any = !book.reading.highlights.is_empty() || !book.notes.is_empty();
    ui.horizontal(|ui| {
        ui.label("Export notes & highlights:");
        if ui
            .add_enabled(any, egui::Button::new("Markdown"))
            .on_hover_text("Save a .md file")
            .clicked()
        {
            actions.push(HudAction::Export(ExportFormat::Markdown));
        }
        if ui
            .add_enabled(any, egui::Button::new("Word"))
            .on_hover_text("Save a .docx file")
            .clicked()
        {
            actions.push(HudAction::Export(ExportFormat::Word));
        }
    });
}

fn swatch(ui: &mut Ui, color: Color32, selected: bool) -> egui::Response {
    let (rect, resp) = ui.allocate_exact_size(Vec2::splat(18.0), egui::Sense::click());
    let painter = ui.painter();
    painter.circle_filled(rect.center(), 7.0, color);
    let stroke = if selected {
        egui::Stroke::new(2.0, ui.visuals().strong_text_color())
    } else if resp.hovered() {
        egui::Stroke::new(1.0, ui.visuals().text_color())
    } else {
        egui::Stroke::new(1.0, Color32::from_black_alpha(60))
    };
    painter.circle_stroke(rect.center(), 8.0, stroke);
    resp
}
