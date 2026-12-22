use std::path::PathBuf;

mod reading;
mod study;

pub use reading::{
    pen_color32, ExportFormat, HighlightItem, ReadingView, SearchItem, ERASER, HIGHLIGHT_COLORS,
};
pub use study::{fmt_duration, CardView, FocusPhase, FocusView, StatsView, StudyView};

use egui::{Align2, Color32, CornerRadius, Frame, Key, Margin, RichText, Ui, Vec2};

#[derive(Debug, Clone, PartialEq)]
pub struct TocItem {
    pub title: String,
    pub page: Option<u32>,
    pub depth: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecentEntry {
    pub path: PathBuf,
    pub title: String,
    pub page_count: u32,
    pub current_page: u32,
    pub missing: bool,
}

/// The open book as the HUD sees it. Page numbers are 0-based internally and shown 1-based.
#[derive(Debug, Clone, Copy)]
pub struct BookView<'a> {
    pub title: &'a str,
    pub page_count: u32,
    pub left: Option<u32>,
    pub right: Option<u32>,
    pub toc: &'a [TocItem],
    pub bookmarks: &'a [(u32, String)],
    pub notes: &'a [(u32, String)],
    pub bookmarked: bool,
    pub loading_pages: usize,
    pub reading: ReadingView<'a>,
}

impl BookView<'_> {
    fn primary_page(&self) -> u32 {
        self.left.or(self.right).unwrap_or(0)
    }
}

/// Auto-update state shown in the HUD.
#[derive(Debug, Clone, Copy, Default)]
pub struct UpdateView<'a> {
    /// e.g. "v0.1.0-build.12" or "developer build".
    pub version: &'a str,
    /// Human-readable status line.
    pub status: &'a str,
    /// A verified update is staged; offer a restart.
    pub ready: bool,
    pub has_token: bool,
    /// The update source can't be reached without an access token.
    pub needs_token: bool,
    /// Updates are possible for this build (false for developer builds).
    pub enabled: bool,
}

/// Room environment controls (mirrors `render_3d::EnvSettings` without depending on it).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RoomControls {
    pub follow_clock: bool,
    /// 0..24
    pub hour: f32,
    /// Index into `HudModel::weathers`.
    pub weather: usize,
    pub lamp_on: bool,
    pub lamp: f32,
    pub ceiling_on: bool,
    pub ceiling: f32,
    pub night_paper: bool,
    /// Light text on dark pages.
    pub dark_ink: bool,
    /// 0 by the calendar, 1 spring, 2 summer, 3 autumn, 4 winter.
    pub season: usize,
    pub cat: bool,
    /// Index into `ROOM_THEMES`.
    pub theme: usize,
}

/// Rooms, in `RoomControls::theme` order.
pub const ROOM_THEMES: [&str; 5] = [
    "🏠 Bedroom",
    "📚 Library",
    "☕ Café",
    "🌲 Cabin",
    "🚆 Train",
];

/// Season choices, in `RoomControls::season` order.
pub const SEASONS: [&str; 5] = ["By the calendar", "Spring", "Summer", "Autumn", "Winter"];

/// Live weather from the internet (opt-in).
#[derive(Debug, Clone, Copy, Default)]
pub struct LiveWeatherView<'a> {
    pub enabled: bool,
    /// The town it is set to.
    pub city: &'a str,
    /// e.g. "Light rain, 7 °C in Paris, France" or an error.
    pub status: &'a str,
}

impl Default for RoomControls {
    fn default() -> Self {
        Self {
            follow_clock: true,
            hour: 15.0,
            weather: 0,
            lamp_on: true,
            lamp: 0.8,
            ceiling_on: false,
            ceiling: 0.7,
            night_paper: false,
            dark_ink: false,
            season: 0,
            cat: true,
            theme: 0,
        }
    }
}

/// Sound state shown in the HUD.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SoundView {
    /// False when no audio output device was found.
    pub available: bool,
    pub muted: bool,
    /// 0..1
    pub volume: f32,
    /// Index into `RADIO_STATIONS` (0 = off).
    pub radio: usize,
    pub radio_volume: f32,
}

/// Radio stations, in `SoundView::radio` order.
pub const RADIO_STATIONS: [&str; 3] = ["Off", "Lofi beats", "Ambient"];

impl Default for SoundView {
    fn default() -> Self {
        Self {
            available: true,
            muted: false,
            volume: 0.8,
            radio: 0,
            radio_volume: 0.5,
        }
    }
}

/// Settings shown in the ⚙ window.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SettingsView<'a> {
    /// 0 Auto, 1 Low, 2 Medium, 3 High.
    pub quality: usize,
    /// Level Auto is currently using, e.g. "Medium".
    pub auto_level: &'a str,
    /// 0 Off, 1 Auto (follows quality), 2 Always full.
    pub glass: usize,
    /// UI size multiplier (1.0 = 100 %).
    pub ui_scale: f32,
    pub high_contrast: bool,
    /// Average frame time while animating, for the readout.
    pub frame_ms: f32,
}

impl Default for SettingsView<'_> {
    fn default() -> Self {
        Self {
            quality: 0,
            auto_level: "Medium",
            glass: 1,
            ui_scale: 1.0,
            high_contrast: false,
            frame_ms: 16.7,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct HudModel<'a> {
    pub book: Option<BookView<'a>>,
    pub recent: &'a [RecentEntry],
    pub night: bool,
    /// One-line status / error message shown as a toast.
    pub status: Option<&'a str>,
    /// Small diagnostic line (cache sizes, fps) shown in the help window.
    pub diagnostics: &'a str,
    pub update: UpdateView<'a>,
    pub room: RoomControls,
    pub weathers: &'a [&'a str],
    /// Hour currently shown in the sky (for the clock readout).
    pub sky_hour: f32,
    pub look_around: bool,
    pub sound: SoundView,
    pub settings: SettingsView<'a>,
    /// Liquid glass is active this frame (panels draw transparent).
    pub glass_active: bool,
    pub study: StudyView<'a>,
    /// A label to show by the pointer (e.g. the title of a book on the shelf).
    pub pointer_label: Option<&'a str>,
    pub live_weather: LiveWeatherView<'a>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum HudAction {
    OpenFileDialog,
    OpenRecent(PathBuf),
    ForgetRecent(PathBuf),
    CloseBook,
    GoToPage(u32),
    NextPage,
    PrevPage,
    ResetView,
    Zoom(f32),
    ToggleBookmark,
    SaveNote {
        page: u32,
        text: String,
    },
    /// Desk lamp on/off (L).
    ToggleLamp,
    SetRoom(RoomControls),
    /// Sound on/off (M).
    ToggleMute,
    SetVolume(f32),
    /// 0 Auto, 1 Low, 2 Medium, 3 High.
    SetQuality(usize),
    /// 0 Off, 1 Auto, 2 Always full.
    SetGlass(usize),
    SetUiScale(f32),
    SetHighContrast(bool),
    ToggleLookAround,
    DismissStatus,
    /// Relaunch now so the staged update is installed.
    RestartToUpdate,
    CheckForUpdates,
    SaveGithubToken(String),
    ClearGithubToken,
    /// Search the book; empty clears the search.
    Search(String),
    /// Jump to the next (+1) or previous (−1) search hit.
    SearchStep(isize),
    GoToHit(usize),
    ToggleHighlighter,
    SetPenColor(u8),
    DeleteHighlight(i64),
    SetHighlightNote {
        id: i64,
        note: String,
    },
    SetHighlightColor {
        id: i64,
        color: u8,
    },
    Export(ExportFormat),
    FocusStart,
    FocusPause,
    FocusSkip,
    FocusStop,
    SetFocusLengths {
        focus: u32,
        rest: u32,
    },
    StartReview,
    /// 0 Again, 1 Hard, 2 Good, 3 Easy.
    GradeCard(u8),
    ToggleReadAloud,
    SetSpeechRate(i32),
    /// Turn live weather on or off.
    SetLiveWeather(bool),
    /// Look up the weather for this town.
    SetWeatherCity(String),
    SetRadio {
        station: usize,
        volume: f32,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum SidebarTab {
    #[default]
    Contents,
    Bookmarks,
    Highlights,
    Notes,
}

/// Persistent HUD widget state (text buffers, open panels).
#[derive(Debug, Default)]
pub struct Hud {
    pub visible: bool,
    pub sidebar_open: bool,
    pub tab: SidebarTab,
    pub shelf_open: bool,
    pub help_open: bool,
    page_input: String,
    /// Page whose note is in the editor, and its text.
    note_page: Option<u32>,
    note_text: String,
    note_dirty: bool,
    token_input: String,
    pub room_open: bool,
    pub settings_open: bool,
    contrast_applied: bool,
    /// Screen rectangles of this frame's panels (points), for the glass renderer.
    pub panel_rects: Vec<egui::Rect>,
    pub search_open: bool,
    search_input: String,
    search_focus: bool,
    search_dirty_at: Option<f64>,
    scroll_to_hit: bool,
    /// Highlight whose note is being edited, and the text.
    highlight_edit: Option<(i64, String)>,
    /// Open this page's note in the Notes tab on the next frame.
    want_note_page: Option<u32>,
    pub focus_open: bool,
    pub stats_open: bool,
    pub cards_open: bool,
    card_revealed: bool,
    city_input: Option<String>,
    /// Where panels start: just below the top bar (it wraps onto more rows in narrow
    /// windows or at large UI sizes).
    top_bar_bottom: f32,
    /// Top of the bottom navigator (last frame), if it is shown.
    bottom_bar_top: Option<f32>,
    /// The space panels may use this frame: between the bars, inside the window.
    free: Option<egui::Rect>,
    /// Which panels were open last frame (to tell which one was just opened).
    prev_open: [bool; 9],
}

/// A panel's contents: scrolls when taller than `max_h`, and when it does it uses the
/// whole height rather than a small box.
pub(crate) fn scroll_body<R>(ui: &mut Ui, max_h: f32, add: impl FnOnce(&mut Ui) -> R) -> R {
    egui::ScrollArea::vertical()
        .max_height(max_h)
        .min_scrolled_height(max_h)
        .show(ui, add)
        .inner
}

/// Below this free width (points) the centre panels can't sit between the side ones.
const NARROW_WIDTH: f32 = 1200.0;

/// Where a panel lives. Panels in the same place replace each other rather than stack.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Slot {
    Left,
    Center,
    Right,
}

/// How panels are drawn this frame (set once at the start of [`Hud::ui`]).
#[derive(Debug, Clone, Copy, Default)]
struct Look {
    /// Liquid glass is drawn behind panels by the renderer: panels are transparent.
    glass: bool,
    high_contrast: bool,
}

thread_local! {
    static LOOK: std::cell::Cell<Look> = std::cell::Cell::new(Look::default());
}

/// Corner radius of every HUD panel (points); the glass renderer uses the same value.
pub const PANEL_RADIUS: f32 = 14.0;

fn overlay_frame(night: bool) -> Frame {
    let look = LOOK.with(|l| l.get());
    let frame = Frame::new()
        .corner_radius(CornerRadius::same(PANEL_RADIUS as u8))
        .inner_margin(Margin::symmetric(12, 8));
    if look.high_contrast {
        let (fill, line) = if night {
            (Color32::BLACK, Color32::WHITE)
        } else {
            (Color32::WHITE, Color32::BLACK)
        };
        return frame.fill(fill).stroke(egui::Stroke::new(2.0, line));
    }
    if look.glass {
        return frame.fill(Color32::TRANSPARENT);
    }
    let fill = if night {
        Color32::from_rgba_unmultiplied(18, 16, 14, 225)
    } else {
        Color32::from_rgba_unmultiplied(250, 246, 238, 235)
    };
    frame.fill(fill)
}

impl Hud {
    pub fn new() -> Self {
        Self {
            visible: true,
            shelf_open: true,
            top_bar_bottom: 60.0,
            ..Default::default()
        }
    }

    /// Whether any text field is focused (the app should not treat keys as navigation).
    pub fn wants_keyboard(ctx: &egui::Context) -> bool {
        ctx.egui_wants_keyboard_input()
    }

    /// Close every panel and window (Esc). Returns whether anything was open.
    pub fn close_panels(&mut self) -> bool {
        let flags = [
            &mut self.sidebar_open,
            &mut self.shelf_open,
            &mut self.help_open,
            &mut self.room_open,
            &mut self.settings_open,
            &mut self.search_open,
            &mut self.focus_open,
            &mut self.stats_open,
            &mut self.cards_open,
        ];
        let mut any = false;
        for f in flags {
            any |= *f;
            *f = false;
        }
        self.card_revealed = false;
        any
    }

    /// Show a page's note in the sidebar (clicking its sticky note on the page).
    pub fn show_note(&mut self, page: u32) {
        self.visible = true;
        self.sidebar_open = true;
        self.tab = SidebarTab::Notes;
        self.want_note_page = Some(page);
    }

    /// Notify the HUD that the visible spread changed so the note editor follows it.
    pub fn on_spread_changed(&mut self) {
        if !self.note_dirty {
            self.note_page = None;
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, model: &HudModel<'_>) -> Vec<HudAction> {
        let mut actions = Vec::new();
        let ctx = ui.ctx().clone();
        ctx.set_theme(if model.night {
            egui::Theme::Dark
        } else {
            egui::Theme::Light
        });

        self.panel_rects.clear();
        LOOK.with(|l| {
            l.set(Look {
                glass: model.glass_active && !model.settings.high_contrast,
                high_contrast: model.settings.high_contrast,
            })
        });
        // The active window's title strip: a faint tint over glass, egui's default otherwise.
        let glass = model.glass_active && !model.settings.high_contrast;
        for (theme, dark) in [(egui::Theme::Light, false), (egui::Theme::Dark, true)] {
            let default = if dark {
                egui::Visuals::dark()
            } else {
                egui::Visuals::light()
            };
            let fill = match (glass, dark) {
                (true, false) => Color32::from_rgba_unmultiplied(255, 255, 255, 46),
                (true, true) => Color32::from_rgba_unmultiplied(0, 0, 0, 56),
                (false, _) => default.widgets.open.weak_bg_fill,
            };
            ctx.style_mut_of(theme, |s| s.visuals.widgets.open.weak_bg_fill = fill);
        }
        if model.settings.high_contrast {
            apply_high_contrast(&ctx, model.night);
            self.contrast_applied = true;
        } else if self.contrast_applied {
            // Back to egui's normal look.
            ctx.style_mut_of(egui::Theme::Dark, |s| s.visuals = egui::Visuals::dark());
            ctx.style_mut_of(egui::Theme::Light, |s| s.visuals = egui::Visuals::light());
            self.contrast_applied = false;
        }

        if let Some(msg) = model.status {
            // Just above the bottom bar, in front of everything and solid, so it never
            // hides under (or shows through) a panel.
            let screen = ctx.content_rect();
            let above = self
                .bottom_bar_top
                .map_or(16.0, |t| screen.bottom() - t + 10.0);
            let fill = if model.night {
                Color32::from_rgba_unmultiplied(24, 22, 20, 240)
            } else {
                Color32::from_rgba_unmultiplied(250, 246, 238, 245)
            };
            egui::Area::new(egui::Id::unique("hud_status"))
                .order(egui::Order::Foreground)
                .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -above))
                .show(&ctx, |ui| {
                    overlay_frame(model.night).fill(fill).show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.label(msg);
                            if ui.small_button("❌").clicked() {
                                actions.push(HudAction::DismissStatus);
                            }
                        });
                    });
                });
        }

        if let (Some(label), Some(pos)) = (model.pointer_label, ctx.pointer_hover_pos()) {
            egui::Area::new(egui::Id::unique("hud_pointer_label"))
                .order(egui::Order::Tooltip)
                .fixed_pos(pos + Vec2::new(16.0, 12.0))
                .interactable(false)
                .show(&ctx, |ui| {
                    // Solid: the glass renderer only draws behind panels, not tooltips.
                    let fill = if model.night {
                        Color32::from_rgba_unmultiplied(24, 22, 20, 235)
                    } else {
                        Color32::from_rgba_unmultiplied(250, 246, 238, 240)
                    };
                    overlay_frame(model.night).fill(fill).show(ui, |ui| {
                        ui.label(RichText::new(label).strong());
                        ui.weak("Click to open");
                    });
                });
        }
        if !self.visible {
            return actions;
        }

        self.top_bar(&ctx, model, &mut actions);
        if model.book.is_none() {
            self.bottom_bar_top = None;
        }
        let screen = ctx.content_rect();
        let bottom = self
            .bottom_bar_top
            .map_or(screen.bottom() - 10.0, |t| t - 8.0);
        self.free = Some(egui::Rect::from_min_max(
            egui::pos2(screen.left() + 10.0, self.top_bar_bottom),
            egui::pos2(
                screen.right() - 10.0,
                bottom.max(self.top_bar_bottom + 120.0),
            ),
        ));
        self.one_panel_per_slot();
        // With no book the shelf opens at start and when a book is closed, but the reader
        // may close it to look at the room.
        if let Some(book) = model.book {
            self.bottom_bar(&ctx, model.night, &book, &mut actions);
            if self.sidebar_open {
                self.sidebar(&ctx, model.night, &book, &mut actions);
            }
            if self.search_open {
                self.search_window(&ctx, model.night, &book.reading, &mut actions);
            }
        }
        if self.shelf_open {
            self.shelf(&ctx, model, &mut actions);
        }
        if self.help_open {
            self.help(&ctx, model, &mut actions);
        }
        if self.room_open {
            self.room_panel(&ctx, model, &mut actions);
        }
        if self.settings_open {
            self.settings_panel(&ctx, model, &mut actions);
        }
        if self.focus_open {
            self.focus_panel(&ctx, model.night, &model.study, &mut actions);
        }
        if self.stats_open {
            self.stats_panel(&ctx, model.night, &model.study);
        }
        if self.cards_open {
            self.cards_panel(&ctx, model.night, &model.study, &mut actions);
        }
        // Every visible HUD panel (areas and windows live on the "middle" layer order;
        // tooltips and menus are skipped) gets a glass slab behind it.
        self.panel_rects = ctx.memory(|m| {
            let mut ids: Vec<egui::LayerId> = m
                .areas()
                .visible_layer_ids()
                .into_iter()
                .filter(|l| l.order == egui::Order::Middle)
                .collect();
            ids.sort_by_key(|l| l.id.value());
            ids.into_iter().filter_map(|l| m.area_rect(l.id)).collect()
        });
        actions
    }

    /// Panel flags with their slot, in a fixed order.
    fn panel_flags(&mut self) -> [(&mut bool, Slot); 9] {
        [
            (&mut self.room_open, Slot::Left),
            (&mut self.search_open, Slot::Left),
            (&mut self.help_open, Slot::Center),
            (&mut self.sidebar_open, Slot::Right),
            (&mut self.settings_open, Slot::Right),
            (&mut self.shelf_open, Slot::Center),
            (&mut self.focus_open, Slot::Center),
            (&mut self.stats_open, Slot::Center),
            (&mut self.cards_open, Slot::Center),
        ]
    }

    /// A panel that was just opened closes the others in its place. In narrow windows
    /// the centre and the sides don't fit side by side either, so they take turns.
    fn one_panel_per_slot(&mut self) {
        let prev = self.prev_open;
        let narrow = self.free.is_some_and(|f| f.width() < NARROW_WIDTH);
        let clash =
            |a: Slot, b: Slot| a == b || (narrow && (a == Slot::Center) != (b == Slot::Center));
        let mut flags = self.panel_flags();
        let newly: Vec<(usize, Slot)> = flags
            .iter()
            .enumerate()
            .filter(|(i, (f, _))| **f && !prev[*i])
            .map(|(i, (_, s))| (i, *s))
            .collect();
        // The most recently opened panel wins (the last one in order if several).
        for (i, slot) in &newly {
            for (j, (f, s)) in flags.iter_mut().enumerate() {
                if j != *i && clash(*s, *slot) && !newly.iter().any(|(k, _)| *k == j && k > i) {
                    **f = false;
                }
            }
        }
        // Clashing panels still open together (e.g. the window was made narrower): keep
        // the first.
        let mut kept: Vec<Slot> = Vec::new();
        for (f, s) in flags.iter_mut() {
            if **f {
                if kept.iter().any(|k| clash(*k, *s)) {
                    **f = false;
                } else {
                    kept.push(*s);
                }
            }
        }
        let now: Vec<bool> = flags.iter().map(|(f, _)| **f).collect();
        self.prev_open.copy_from_slice(&now);
    }

    /// Height a panel's contents may use before they scroll.
    fn body_height(&self) -> f32 {
        self.free.map_or(500.0, |f| (f.height() - 52.0).max(120.0))
    }

    /// Position and size a panel inside the free space between the bars.
    fn place<'o>(
        &self,
        ctx: &egui::Context,
        w: egui::Window<'o>,
        slot: Slot,
        scroll: bool,
    ) -> egui::Window<'o> {
        let screen = ctx.content_rect();
        let free = self.free.unwrap_or(screen.shrink(10.0));
        let (align, offset, width) = match slot {
            Slot::Left => (
                Align2::LEFT_TOP,
                Vec2::new(free.left() - screen.left(), free.top() - screen.top()),
                free.width() * 0.29,
            ),
            Slot::Right => (
                Align2::RIGHT_TOP,
                Vec2::new(free.right() - screen.right(), free.top() - screen.top()),
                free.width() * 0.29,
            ),
            Slot::Center => (
                Align2::CENTER_TOP,
                Vec2::new(
                    free.center().x - screen.center().x,
                    free.top() - screen.top(),
                ),
                free.width() * 0.38,
            ),
        };
        // Title bar and frame margins come on top of the content height.
        let title = 44.0;
        w.anchor(align, offset)
            .constrain_to(free)
            .max_width(width.max(180.0))
            .max_height((free.height() - title).max(120.0))
            .vscroll(scroll)
    }

    fn top_bar(&mut self, ctx: &egui::Context, model: &HudModel<'_>, actions: &mut Vec<HudAction>) {
        let shown = egui::Area::new(egui::Id::unique("hud_top_bar"))
            .anchor(Align2::LEFT_TOP, Vec2::new(10.0, 10.0))
            .show(ctx, |ui| {
                overlay_frame(model.night).show(ui, |ui| {
                    // Wrap onto a second row in narrow windows instead of running off screen.
                    ui.set_max_width(ctx.content_rect().width() - 44.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .button("📂 Open…")
                            .on_hover_text("Open a PDF, EPUB or CBZ comic (Ctrl+O)")
                            .clicked()
                        {
                            actions.push(HudAction::OpenFileDialog);
                        }
                        ui.toggle_value(&mut self.shelf_open, "📚 Shelf");
                        if let Some(book) = &model.book {
                            ui.separator();
                            ui.label(RichText::new(book.title).strong());
                            ui.separator();
                            ui.toggle_value(&mut self.sidebar_open, "☰ Contents & notes");
                            self.reading_buttons(ui, &book.reading, actions);
                            let mark = if book.bookmarked {
                                "🔖 Bookmarked"
                            } else {
                                "🔖 Bookmark"
                            };
                            if ui
                                .selectable_label(book.bookmarked, mark)
                                .on_hover_text("B")
                                .clicked()
                            {
                                actions.push(HudAction::ToggleBookmark);
                            }
                        }
                        ui.separator();
                        ui.toggle_value(&mut self.room_open, "🏠 Room")
                            .on_hover_text("Time of day, weather and lights");
                        let lamp = if model.room.lamp_on { "💡 Lamp on" } else { "💡 Lamp off" };
                        if ui.selectable_label(model.room.lamp_on, lamp).on_hover_text("Desk lamp (L)").clicked() {
                            actions.push(HudAction::ToggleLamp);
                        }
                        if ui
                            .selectable_label(model.look_around, "👀 Look around")
                            .on_hover_text("Sit back and look around the room (V). Right-drag to turn your head.")
                            .clicked()
                        {
                            actions.push(HudAction::ToggleLookAround);
                        }
                        if ui
                            .button("➖")
                            .on_hover_text("Zoom out (Ctrl+wheel / −)")
                            .clicked()
                        {
                            actions.push(HudAction::Zoom(1.25));
                        }
                        if ui.button("⟲").on_hover_text("Reset view (0)").clicked() {
                            actions.push(HudAction::ResetView);
                        }
                        if ui
                            .button("➕")
                            .on_hover_text("Zoom in (Ctrl+wheel / +)")
                            .clicked()
                        {
                            actions.push(HudAction::Zoom(0.8));
                        }
                        let (icon, tip) = match (model.sound.available, model.sound.muted) {
                            (false, _) => ("🔇", "No audio device found"),
                            (true, true) => ("🔇", "Sound is muted. Click or press M to unmute"),
                            (true, false) => ("🔊", "Mute sound (M)"),
                        };
                        if ui
                            .add_enabled(model.sound.available, egui::Button::selectable(model.sound.muted, icon))
                            .on_hover_text(tip)
                            .clicked()
                        {
                            actions.push(HudAction::ToggleMute);
                        }
                        ui.separator();
                        self.study_buttons(ui, &model.study, model.book.is_some(), actions);
                        ui.separator();
                        ui.toggle_value(&mut self.settings_open, "⚙").on_hover_text("Settings: graphics, liquid glass, accessibility (Ctrl+,)");
                        ui.toggle_value(&mut self.help_open, "❓")
                            .on_hover_text("Controls, version and updates");
                        if model.update.ready {
                            ui.separator();
                            let b = ui
                                .button(RichText::new("⬆ Restart to update").strong())
                                .on_hover_text(model.update.status);
                            if b.clicked() {
                                actions.push(HudAction::RestartToUpdate);
                            }
                        }
                    });
                });
            });
        let layer = shown.response.layer_id;
        if let Some(rect) = ctx.memory(|m| m.area_rect(layer.id)) {
            self.top_bar_bottom = rect.bottom() + 8.0;
        }
    }

    fn bottom_bar(
        &mut self,
        ctx: &egui::Context,
        night: bool,
        book: &BookView<'_>,
        actions: &mut Vec<HudAction>,
    ) {
        let shown = egui::Area::new(egui::Id::unique("hud_bottom_bar"))
            .anchor(Align2::CENTER_BOTTOM, Vec2::new(0.0, -12.0))
            .show(ctx, |ui| {
                overlay_frame(night).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        if ui
                            .add_enabled(book.primary_page() > 0, egui::Button::new("⏮"))
                            .clicked()
                        {
                            actions.push(HudAction::GoToPage(0));
                        }
                        if ui
                            .button("◀")
                            .on_hover_text("Previous (Left arrow, PgUp, wheel up)")
                            .clicked()
                        {
                            actions.push(HudAction::PrevPage);
                        }

                        let shown = match (book.left, book.right) {
                            (Some(l), Some(r)) => format!("{}–{}", l + 1, r + 1),
                            (Some(p), None) | (None, Some(p)) => format!("{}", p + 1),
                            (None, None) => "–".into(),
                        };
                        ui.label(format!("{shown} / {}", book.page_count));

                        let mut page = book.primary_page() + 1;
                        let max = book.page_count.max(1);
                        let slider =
                            ui.add(egui::Slider::new(&mut page, 1..=max).show_value(false));
                        if slider.drag_stopped() || (slider.changed() && !slider.dragged()) {
                            actions.push(HudAction::GoToPage(page - 1));
                        }

                        if ui
                            .button("▶")
                            .on_hover_text("Next (Right arrow, PgDn, Space, wheel down)")
                            .clicked()
                        {
                            actions.push(HudAction::NextPage);
                        }
                        if ui
                            .add_enabled(
                                book.primary_page() + 2 < book.page_count,
                                egui::Button::new("⏭"),
                            )
                            .clicked()
                        {
                            actions.push(HudAction::GoToPage(book.page_count.saturating_sub(1)));
                        }
                        ui.separator();
                        let edit = ui.add(
                            egui::TextEdit::singleline(&mut self.page_input)
                                .desired_width(48.0)
                                .hint_text("page"),
                        );
                        let submit = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        if (ui.button("Go").clicked() || submit) && !self.page_input.is_empty() {
                            if let Ok(p) = self.page_input.trim().parse::<u32>() {
                                actions.push(HudAction::GoToPage(p.clamp(1, max) - 1));
                            }
                            self.page_input.clear();
                        }
                        if book.loading_pages > 0 {
                            ui.spinner();
                        }
                    });
                });
            });
        let layer = shown.response.layer_id;
        self.bottom_bar_top = ctx.memory(|m| m.area_rect(layer.id)).map(|r| r.top());
    }

    fn sidebar(
        &mut self,
        ctx: &egui::Context,
        night: bool,
        book: &BookView<'_>,
        actions: &mut Vec<HudAction>,
    ) {
        let mut open = self.sidebar_open;
        self.place(ctx, egui::Window::new("Reading tools"), Slot::Right, false)
            .default_width(300.0)
            .default_size(Vec2::new(300.0, 460.0))
            .resizable(true)
            .collapsible(false)
            .frame(overlay_frame(night))
            .open(&mut open)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut self.tab, SidebarTab::Contents, "Contents");
                    ui.selectable_value(
                        &mut self.tab,
                        SidebarTab::Bookmarks,
                        format!("Bookmarks ({})", book.bookmarks.len()),
                    );
                    ui.selectable_value(
                        &mut self.tab,
                        SidebarTab::Highlights,
                        format!("Highlights ({})", book.reading.highlights.len()),
                    );
                    ui.selectable_value(
                        &mut self.tab,
                        SidebarTab::Notes,
                        format!("Notes ({})", book.notes.len()),
                    );
                });
                ui.separator();
                egui::ScrollArea::vertical()
                    .auto_shrink([false, false])
                    .show(ui, |ui| match self.tab {
                        SidebarTab::Contents => Self::contents(ui, book, actions),
                        SidebarTab::Bookmarks => Self::bookmarks(ui, book, actions),
                        SidebarTab::Highlights => self.highlights_tab(ui, book, actions),
                        SidebarTab::Notes => self.notes(ui, book, actions),
                    });
            });
        self.sidebar_open = open;
    }

    fn contents(ui: &mut Ui, book: &BookView<'_>, actions: &mut Vec<HudAction>) {
        if book.toc.is_empty() {
            ui.weak(
                "This book has no table of contents. Use the page slider or the page box below.",
            );
            return;
        }
        let current = book.primary_page();
        for item in book.toc {
            ui.horizontal(|ui| {
                ui.add_space(item.depth as f32 * 14.0);
                let here = item
                    .page
                    .is_some_and(|p| p <= current + 1 && p + 1 >= current);
                let label = match item.page {
                    Some(p) => format!("{}  ·  p. {}", item.title, p + 1),
                    None => item.title.clone(),
                };
                let resp =
                    ui.add_enabled(item.page.is_some(), egui::Button::selectable(here, label));
                if let (true, Some(p)) = (resp.clicked(), item.page) {
                    actions.push(HudAction::GoToPage(p));
                }
            });
        }
    }

    fn bookmarks(ui: &mut Ui, book: &BookView<'_>, actions: &mut Vec<HudAction>) {
        if book.bookmarks.is_empty() {
            ui.weak("No bookmarks yet. Press B or the 🔖 button to bookmark the current spread.");
        }
        for (page, label) in book.bookmarks {
            let text = if label.is_empty() {
                format!("Page {}", page + 1)
            } else {
                format!("p. {} — {label}", page + 1)
            };
            if ui.button(text).clicked() {
                actions.push(HudAction::GoToPage(*page));
            }
        }
    }

    fn notes(&mut self, ui: &mut Ui, book: &BookView<'_>, actions: &mut Vec<HudAction>) {
        let visible: Vec<u32> = [book.left, book.right].into_iter().flatten().collect();
        if let Some(p) = self.want_note_page.take() {
            if !self.note_dirty {
                self.note_page = Some(p);
                self.note_text = find_note(book, p).unwrap_or_default();
            }
        }
        if self
            .note_page
            .is_none_or(|p| !visible.contains(&p) && !self.note_dirty)
        {
            self.note_page = visible.first().copied();
            self.note_text = self
                .note_page
                .and_then(|p| find_note(book, p))
                .unwrap_or_default();
            self.note_dirty = false;
        }

        ui.horizontal(|ui| {
            ui.label("Note for page:");
            for p in &visible {
                let has = find_note(book, *p).is_some();
                let label = format!("{}{}", p + 1, if has { " ✏" } else { "" });
                if ui
                    .selectable_label(self.note_page == Some(*p), label)
                    .clicked()
                    && self.note_page != Some(*p)
                {
                    self.note_page = Some(*p);
                    self.note_text = find_note(book, *p).unwrap_or_default();
                    self.note_dirty = false;
                }
            }
        });
        if let Some(page) = self.note_page {
            let edit = ui.add(
                egui::TextEdit::multiline(&mut self.note_text)
                    .desired_rows(6)
                    .desired_width(f32::INFINITY)
                    .hint_text("Write a note for this page…"),
            );
            if edit.changed() {
                self.note_dirty = true;
            }
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(self.note_dirty, egui::Button::new("💾 Save"))
                    .clicked()
                {
                    actions.push(HudAction::SaveNote {
                        page,
                        text: self.note_text.clone(),
                    });
                    self.note_dirty = false;
                }
                if ui.button("🗑 Delete").clicked() {
                    actions.push(HudAction::SaveNote {
                        page,
                        text: String::new(),
                    });
                    self.note_text.clear();
                    self.note_dirty = false;
                }
                if self.note_dirty {
                    ui.weak("unsaved");
                }
            });
        }
        ui.separator();
        reading::export_row(ui, book, actions);
        ui.separator();
        ui.label(RichText::new("All notes").strong());
        if book.notes.is_empty() {
            ui.weak("No notes yet.");
        }
        for (page, body) in book.notes {
            let first_line = body.lines().next().unwrap_or("");
            let preview: String = first_line.chars().take(60).collect();
            if ui.button(format!("p. {} — {preview}", page + 1)).clicked() {
                actions.push(HudAction::GoToPage(*page));
            }
        }
    }

    fn shelf(&mut self, ctx: &egui::Context, model: &HudModel<'_>, actions: &mut Vec<HudAction>) {
        let body_h = self.body_height();
        let mut open = self.shelf_open;
        self.place(
            ctx,
            egui::Window::new("📚 Recent books"),
            Slot::Center,
            false,
        )
        .default_width(420.0)
        .collapsible(false)
        .resizable(false)
        .frame(overlay_frame(model.night))
        .open(&mut open)
        .show(ctx, |ui| {
            scroll_body(ui, body_h, |ui| {
                if ui.button("📂 Open a book from disk…").clicked() {
                    actions.push(HudAction::OpenFileDialog);
                }
                ui.separator();
                if model.recent.is_empty() {
                    ui.weak("Books you open appear here with your reading progress.");
                }
                egui::ScrollArea::vertical()
                    .max_height(360.0)
                    .show(ui, |ui| {
                        for entry in model.recent {
                            ui.horizontal(|ui| {
                                let pct = if entry.page_count > 0 {
                                    100.0 * (entry.current_page + 1) as f32
                                        / entry.page_count as f32
                                } else {
                                    0.0
                                };
                                let label = format!(
                                    "{}   ·  p. {}/{}  ({pct:.0}%)",
                                    entry.title,
                                    entry.current_page + 1,
                                    entry.page_count
                                );
                                let resp = ui.add_enabled(!entry.missing, egui::Button::new(label));
                                let resp = resp.on_hover_text(entry.path.display().to_string());
                                if resp.clicked() {
                                    actions.push(HudAction::OpenRecent(entry.path.clone()));
                                }
                                if entry.missing {
                                    ui.weak("(file missing)");
                                }
                                if ui
                                    .small_button("❌")
                                    .on_hover_text("Remove from shelf")
                                    .clicked()
                                {
                                    actions.push(HudAction::ForgetRecent(entry.path.clone()));
                                }
                            });
                        }
                    });
                if model.book.is_some() {
                    ui.separator();
                    if ui.button("Close current book").clicked() {
                        actions.push(HudAction::CloseBook);
                    }
                }
            });
        });
        self.shelf_open = open;
        // Picking a book closes the shelf.
        if actions
            .iter()
            .any(|a| matches!(a, HudAction::OpenRecent(_) | HudAction::OpenFileDialog))
        {
            self.shelf_open = false;
        }
    }

    fn help(&mut self, ctx: &egui::Context, model: &HudModel<'_>, actions: &mut Vec<HudAction>) {
        let body_h = self.body_height();
        let window = self.place(ctx, egui::Window::new("Controls"), Slot::Center, true);
        let token_input = &mut self.token_input;
        window
            .collapsible(false)
            .resizable(false)
            .frame(overlay_frame(model.night))
            .open(&mut self.help_open)
            .show(ctx, |ui| {
                scroll_body(ui, body_h, |ui| {
                    egui::Grid::new("keys")
                        .num_columns(2)
                        .spacing([16.0, 4.0])
                        .show(ui, |ui| {
                            for (k, v) in [
                                ("Drag a page", "turn it by hand (flick to throw)"),
                                ("Click page / wheel", "flip forward / back"),
                                ("Arrow keys, PgUp, PgDn, Space", "flip"),
                                ("Home / End", "first / last page"),
                                ("Ctrl + wheel, + / −", "zoom at cursor"),
                                ("Right drag", "orbit the desk / turn your head"),
                                ("Middle drag", "pan"),
                                ("0", "back to the book"),
                                ("V", "look around the room"),
                                ("B", "bookmark"),
                                ("L / C", "desk lamp / ceiling light"),
                                ("W", "change the weather"),
                                ("M", "mute / unmute sound"),
                                ("Ctrl + ,", "settings"),
                                ("Tab / Shift+Tab", "move between controls"),
                                ("H", "hide / show HUD"),
                                ("Ctrl+O", "open a book"),
                                ("F11", "fullscreen"),
                            ] {
                                ui.label(RichText::new(k).monospace());
                                ui.label(v);
                                ui.end_row();
                            }
                        });
                    ui.separator();
                    Self::updates_section(ui, &model.update, token_input, actions);
                    if !model.diagnostics.is_empty() {
                        ui.separator();
                        ui.weak(model.diagnostics);
                    }
                });
            });
    }
}

/// Stronger text, thicker outlines and no transparency for readability.
fn apply_high_contrast(ctx: &egui::Context, night: bool) {
    let theme = if night {
        egui::Theme::Dark
    } else {
        egui::Theme::Light
    };
    ctx.style_mut_of(theme, |style| {
        let v = &mut style.visuals;
        let (fg, bg) = if night {
            (Color32::WHITE, Color32::BLACK)
        } else {
            (Color32::BLACK, Color32::WHITE)
        };
        v.override_text_color = Some(fg);
        v.window_fill = bg;
        v.panel_fill = bg;
        v.extreme_bg_color = bg;
        v.selection.bg_fill = if night {
            Color32::from_rgb(255, 210, 0)
        } else {
            Color32::from_rgb(0, 60, 200)
        };
        v.selection.stroke = egui::Stroke::new(
            2.0,
            if night {
                Color32::BLACK
            } else {
                Color32::WHITE
            },
        );
        for w in [
            &mut v.widgets.noninteractive,
            &mut v.widgets.inactive,
            &mut v.widgets.hovered,
            &mut v.widgets.active,
            &mut v.widgets.open,
        ] {
            w.fg_stroke = egui::Stroke::new(1.5, fg);
            w.bg_stroke = egui::Stroke::new(1.5, fg);
        }
        v.widgets.inactive.bg_fill = bg;
        v.widgets.inactive.weak_bg_fill = bg;
    });
}

impl Hud {
    fn settings_panel(
        &mut self,
        ctx: &egui::Context,
        model: &HudModel<'_>,
        actions: &mut Vec<HudAction>,
    ) {
        let body_h = self.body_height();
        let st = model.settings;
        let mut open = self.settings_open;
        self.place(
                ctx,
                egui::Window::new("⚙ Settings"),
                Slot::Right,
                false,
            )
            .default_width(320.0)
            .collapsible(false)
            .resizable(false)
            .frame(overlay_frame(model.night))
            .open(&mut open)
            .show(ctx, |ui| {
                scroll_body(ui, body_h, |ui| {
                ui.label(RichText::new("Graphics").strong());
                let mut q = st.quality;
                ui.horizontal_wrapped(|ui| {
                    ui.selectable_value(&mut q, 0, format!("Auto ({})", st.auto_level))
                        .on_hover_text("Chooses for your graphics card and steps down if frames get slow");
                    ui.selectable_value(&mut q, 1, "Low").on_hover_text("For older or weak PCs: no anti-aliasing, 75 % resolution, 30 fps, simple effects");
                    ui.selectable_value(&mut q, 2, "Medium");
                    ui.selectable_value(&mut q, 3, "High");
                });
                if q != st.quality {
                    actions.push(HudAction::SetQuality(q));
                }
                ui.weak(format!("{:.1} ms per frame while animating", st.frame_ms));
                ui.add_space(6.0);
                ui.label(RichText::new("Liquid glass").strong());
                let mut gl = st.glass;
                ui.horizontal(|ui| {
                    ui.selectable_value(&mut gl, 0, "Off").on_hover_text("Plain solid panels: the fastest option");
                    ui.selectable_value(&mut gl, 1, "Auto").on_hover_text("Glass that adapts to the graphics quality: tinted at Low, frosted at Medium, liquid at High");
                    ui.selectable_value(&mut gl, 2, "Always full").on_hover_text("Frosted, refractive glass at every quality level");
                });
                if gl != st.glass {
                    actions.push(HudAction::SetGlass(gl));
                }
                ui.separator();
                ui.label(RichText::new("Accessibility").strong());
                let mut scale = st.ui_scale;
                let r = ui.add(egui::Slider::new(&mut scale, 0.8..=2.0).text("UI size").custom_formatter(|v, _| format!("{:.0} %", v * 100.0)));
                if r.drag_stopped() || (r.changed() && !r.dragged()) {
                    actions.push(HudAction::SetUiScale(scale));
                }
                let mut hc = st.high_contrast;
                if ui.checkbox(&mut hc, "High contrast").on_hover_text("Solid panels, stronger text and outlines (turns glass off)").changed() {
                    actions.push(HudAction::SetHighContrast(hc));
                }
                let mut rate = model.study.speech_rate;
                if ui
                    .add_enabled(
                        model.study.speech_available,
                        egui::Slider::new(&mut rate, -5..=5).text("Read-aloud speed"),
                    )
                    .changed()
                {
                    actions.push(HudAction::SetSpeechRate(rate));
                }
                ui.weak("Keyboard: Tab / Shift+Tab move between controls, Space or Enter activates, Esc closes panels. Ctrl+, opens these settings.");
            });
            });
        self.settings_open = open;
    }

    fn room_panel(
        &mut self,
        ctx: &egui::Context,
        model: &HudModel<'_>,
        actions: &mut Vec<HudAction>,
    ) {
        let body_h = self.body_height();
        let mut open = self.room_open;
        let mut r = model.room;
        self.place(
                ctx,
                egui::Window::new("🏠 Room"),
                Slot::Left,
                false,
            )
            .default_width(280.0)
            .collapsible(false)
            .resizable(false)
            .frame(overlay_frame(model.night))
            .open(&mut open)
            .show(ctx, |ui| {
                scroll_body(ui, body_h, |ui| {
                ui.label(RichText::new("Where you read").strong());
                ui.horizontal_wrapped(|ui| {
                    for (i, name) in ROOM_THEMES.iter().enumerate() {
                        ui.selectable_value(&mut r.theme, i, *name);
                    }
                });
                ui.separator();
                let h = model.sky_hour;
                ui.label(
                    RichText::new(format!(
                        "Time  {:02}:{:02}",
                        h as u32 % 24,
                        ((h.fract()) * 60.0) as u32
                    ))
                    .strong(),
                );
                ui.checkbox(&mut r.follow_clock, "Follow my clock");
                ui.add_enabled(
                    !r.follow_clock,
                    egui::Slider::new(&mut r.hour, 0.0..=23.99)
                        .text("hour")
                        .custom_formatter(|v, _| {
                            format!("{:02}:{:02}", v as u32, (v.fract() * 60.0) as u32)
                        }),
                );
                ui.separator();
                ui.label(RichText::new("Weather").strong());
                let live = model.live_weather;
                ui.add_enabled_ui(!live.enabled, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        for (i, name) in model.weathers.iter().enumerate() {
                            ui.selectable_value(&mut r.weather, i, *name);
                        }
                    });
                });
                let mut on = live.enabled;
                if ui
                    .checkbox(&mut on, "Live weather from my town")
                    .on_hover_text("Shows the real weather outside the window. Only the town name you type is sent, to the free Open-Meteo service, once every 15 minutes.")
                    .changed()
                {
                    actions.push(HudAction::SetLiveWeather(on));
                }
                if live.enabled {
                    let city = self.city_input.get_or_insert_with(|| live.city.to_owned());
                    ui.horizontal(|ui| {
                        let edit = ui.add(
                            egui::TextEdit::singleline(city)
                                .desired_width(150.0)
                                .hint_text("Town or city"),
                        );
                        let enter = edit.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                        if (ui.button("Set").clicked() || enter) && !city.trim().is_empty() {
                            actions.push(HudAction::SetWeatherCity(city.trim().to_owned()));
                        }
                    });
                    if !live.status.is_empty() {
                        ui.weak(live.status);
                    }
                } else {
                    self.city_input = None;
                }
                ui.label(RichText::new("Season").strong());
                ui.horizontal_wrapped(|ui| {
                    for (i, name) in SEASONS.iter().enumerate() {
                        ui.selectable_value(&mut r.season, i, *name);
                    }
                });
                ui.separator();
                ui.label(RichText::new("Lights").strong());
                ui.horizontal(|ui| {
                    ui.checkbox(&mut r.lamp_on, "Desk lamp");
                    ui.add_enabled(
                        r.lamp_on,
                        egui::Slider::new(&mut r.lamp, 0.05..=1.0).show_value(false),
                    );
                });
                ui.horizontal(|ui| {
                    ui.checkbox(&mut r.ceiling_on, "Ceiling light");
                    ui.add_enabled(
                        r.ceiling_on,
                        egui::Slider::new(&mut r.ceiling, 0.05..=1.0).show_value(false),
                    );
                });
                ui.checkbox(&mut r.night_paper, "Night paper (warmer, softer pages)");
                ui.checkbox(&mut r.dark_ink, "Dark ink (light text on dark pages)");
                ui.checkbox(&mut r.cat, "Cat on the windowsill")
                    .on_hover_text("Click the cat to stroke it. Click the mug for a fresh cup of tea.");
                ui.separator();
                ui.label(RichText::new("Sound").strong());
                ui.add_enabled_ui(model.sound.available, |ui| {
                    ui.horizontal(|ui| {
                        let mut on = !model.sound.muted;
                        if ui.checkbox(&mut on, "Sound").changed() {
                            actions.push(HudAction::ToggleMute);
                        }
                        let mut vol = model.sound.volume;
                        let slider = ui.add_enabled(
                            on,
                            egui::Slider::new(&mut vol, 0.0..=1.0)
                                .show_value(false)
                                .text("volume"),
                        );
                        if slider.changed() {
                            actions.push(HudAction::SetVolume(vol));
                        }
                    });
                    if !model.sound.available {
                        ui.weak("No audio output device found.");
                    }
                    ui.horizontal_wrapped(|ui| {
                        ui.label("📻 Radio");
                        let mut st = model.sound.radio;
                        for (i, name) in RADIO_STATIONS.iter().enumerate() {
                            ui.selectable_value(&mut st, i, *name);
                        }
                        if st != model.sound.radio {
                            actions.push(HudAction::SetRadio {
                                station: st,
                                volume: model.sound.radio_volume,
                            });
                        }
                    });
                    if model.sound.radio > 0 {
                        let mut v = model.sound.radio_volume;
                        if ui
                            .add(egui::Slider::new(&mut v, 0.0..=1.0).show_value(false).text("radio volume"))
                            .changed()
                        {
                            actions.push(HudAction::SetRadio {
                                station: model.sound.radio,
                                volume: v,
                            });
                        }
                        ui.weak("Music made up as it plays, never the same twice.");
                    }
                });
                ui.separator();
                let look = if model.look_around {
                    "📖 Back to the book"
                } else {
                    "👀 Look around the room"
                };
                if ui.button(look).clicked() {
                    actions.push(HudAction::ToggleLookAround);
                }
            });
            });
        self.room_open = open;
        if r != model.room {
            actions.push(HudAction::SetRoom(r));
        }
    }

    fn updates_section(
        ui: &mut Ui,
        u: &UpdateView<'_>,
        token_input: &mut String,
        actions: &mut Vec<HudAction>,
    ) {
        ui.label(RichText::new("Updates").strong());
        ui.label(format!("Bookify {}", u.version));
        ui.label(u.status);
        if !u.enabled {
            return;
        }
        ui.horizontal(|ui| {
            if u.ready && ui.button("⬆ Restart to update").clicked() {
                actions.push(HudAction::RestartToUpdate);
            }
            if ui.button("Check now").clicked() {
                actions.push(HudAction::CheckForUpdates);
            }
        });
        // Only relevant if the update source is private; hidden otherwise.
        if !(u.needs_token || u.has_token) {
            return;
        }
        ui.collapsing(
            if u.has_token {
                "Update access token (saved)"
            } else {
                "Update access token (required)"
            },
            |ui| {
                ui.weak(
                    "A read-only access token for the update source. Stored in Windows \
                 Credential Manager.",
                );
                ui.horizontal(|ui| {
                    ui.add(
                        egui::TextEdit::singleline(token_input)
                            .password(true)
                            .hint_text("token")
                            .desired_width(220.0),
                    );
                    if ui
                        .add_enabled(!token_input.trim().is_empty(), egui::Button::new("Save"))
                        .clicked()
                    {
                        actions.push(HudAction::SaveGithubToken(std::mem::take(token_input)));
                    }
                    if u.has_token && ui.button("Remove").clicked() {
                        actions.push(HudAction::ClearGithubToken);
                    }
                });
            },
        );
    }
}

fn find_note(book: &BookView<'_>, page: u32) -> Option<String> {
    book.notes
        .iter()
        .find(|(p, _)| *p == page)
        .map(|(_, b)| b.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(hud: &mut Hud, model: &HudModel<'_>) -> Vec<HudAction> {
        let ctx = egui::Context::default();
        let mut out = Vec::new();
        // Two passes: egui lays out on the first pass.
        for _ in 0..2 {
            ctx.run_ui(egui::RawInput::default(), |ui| out = hud.ui(ui, model))
                .drop_without_applying_deltas();
        }
        out
    }

    fn test_book() -> BookView<'static> {
        BookView {
            title: "T",
            page_count: 10,
            left: Some(0),
            right: Some(1),
            toc: &[],
            bookmarks: &[],
            notes: &[],
            bookmarked: false,
            loading_pages: 0,
            reading: ReadingView::default(),
        }
    }

    fn model_with(book: Option<BookView<'static>>) -> HudModel<'static> {
        HudModel {
            book,
            recent: &[],
            night: false,
            status: None,
            diagnostics: "",
            update: UpdateView::default(),
            room: RoomControls::default(),
            weathers: &["Clear"],
            sky_hour: 12.0,
            look_around: false,
            sound: SoundView::default(),
            settings: SettingsView::default(),
            glass_active: false,
            study: StudyView::default(),
            pointer_label: None,
            live_weather: LiveWeatherView::default(),
        }
    }

    #[test]
    fn renders_without_a_book_and_shelf_stays_closed() {
        let mut hud = Hud::new();
        hud.shelf_open = false;
        let model = HudModel {
            book: None,
            recent: &[],
            night: false,
            status: None,
            diagnostics: "",
            update: UpdateView::default(),
            room: RoomControls::default(),
            weathers: &["Clear", "Rain"],
            sky_hour: 13.5,
            look_around: false,
            sound: SoundView::default(),
            settings: SettingsView::default(),
            glass_active: true,
            study: StudyView::default(),
            pointer_label: Some("A book"),
            live_weather: LiveWeatherView::default(),
        };
        assert!(run(&mut hud, &model).is_empty());
        // Closed by the reader: it stays closed (its ✕ works with no book open).
        assert!(!hud.shelf_open);
    }

    #[test]
    fn renders_with_a_book_and_all_panels() {
        let mut hud = Hud::new();
        // One panel in each place (panels in the same place replace each other).
        hud.sidebar_open = true;
        let toc = [TocItem {
            title: "Intro".into(),
            page: Some(0),
            depth: 0,
        }];
        let notes = [(3, "remember this".to_string())];
        let highlights = [
            HighlightItem {
                id: 7,
                page: 3,
                color: 0,
                text: "a passage".into(),
                note: String::new(),
            },
            HighlightItem {
                id: 8,
                page: 5,
                color: 3,
                text: "another".into(),
                note: "why".into(),
            },
        ];
        let hits = [SearchItem {
            page: 3,
            snippet: "…lorem ipsum…".into(),
        }];
        let book = BookView {
            title: "T",
            page_count: 10,
            left: Some(3),
            right: Some(4),
            toc: &toc,
            bookmarks: &[],
            notes: &notes,
            bookmarked: false,
            loading_pages: 1,
            reading: ReadingView {
                highlights: &highlights,
                search_query: "lorem",
                search_hits: &hits,
                search_current: Some(0),
                text_pages: (4, 10),
                highlighter: true,
                pen_color: 2,
            },
        };
        hud.shelf_open = false;
        hud.open_search();
        hud.cards_open = true;
        hud.card_revealed = true;
        let week: Vec<(String, i64, i64)> =
            (0..7).map(|i| ("Mon".to_string(), i * 400, i)).collect();
        hud.highlight_edit = Some((7, "draft".into()));
        for tab in [
            SidebarTab::Contents,
            SidebarTab::Bookmarks,
            SidebarTab::Highlights,
            SidebarTab::Notes,
        ] {
            hud.tab = tab;
            let model = HudModel {
                book: Some(book),
                recent: &[],
                night: true,
                status: Some("hi"),
                diagnostics: "x",
                update: UpdateView {
                    version: "v0.1.0-build.1",
                    status: "ready",
                    ready: true,
                    has_token: true,
                    needs_token: false,
                    enabled: true,
                },
                room: RoomControls::default(),
                weathers: &["Clear", "Rain"],
                sky_hour: 22.25,
                look_around: true,
                sound: SoundView {
                    available: true,
                    muted: true,
                    volume: 0.5,
                    radio: 1,
                    radio_volume: 0.4,
                },
                settings: SettingsView {
                    high_contrast: true,
                    ..Default::default()
                },
                glass_active: false,
                study: StudyView {
                    focus: FocusView {
                        phase: FocusPhase::Focus,
                        remaining_secs: 300,
                        ..Default::default()
                    },
                    stats: StatsView {
                        week: &week,
                        book_secs: Some(100),
                        book_pages: Some(3),
                        ..Default::default()
                    },
                    cards_due: 2,
                    card: Some(CardView {
                        front: "the ____",
                        back: "the cat",
                        note: "n",
                        source: "T",
                        page: 1,
                        left_in_session: 2,
                    }),
                    speech_available: true,
                    ..Default::default()
                },
                pointer_label: None,
                live_weather: LiveWeatherView {
                    enabled: true,
                    city: "Oslo",
                    status: "Snow, -3 °C",
                },
            };
            run(&mut hud, &model);
        }
        assert_eq!(hud.note_page, Some(3));
        assert!(
            hud.panel_rects.len() >= 5,
            "panels reported for the glass: {}",
            hud.panel_rects.len()
        );
        assert_eq!(hud.note_text, "remember this");
        assert!(hud.search_open);
    }

    #[test]
    fn closing_search_clears_it() {
        let mut hud = Hud::new();
        hud.search_open = true;
        let mut book = test_book();
        book.reading.search_query = "x";
        let model = model_with(Some(book));
        hud.search_input = "x".into();
        assert!(
            run(&mut hud, &model).is_empty(),
            "no search while text matches"
        );
    }

    /// Every icon in the HUD's text must exist in the bundled fonts, or it shows as a box.
    #[test]
    fn every_glyph_is_in_the_fonts() {
        let ctx = egui::Context::default();
        ctx.run_ui(egui::RawInput::default(), |_| {})
            .drop_without_applying_deltas();
        let sources = [
            include_str!("hud.rs"),
            include_str!("hud/reading.rs"),
            include_str!("hud/study.rs"),
        ];
        let mut missing = Vec::new();
        for src in sources {
            let code = src.split("#[cfg(test)]").next().unwrap_or(src);
            for lit in code.split('"').skip(1).step_by(2) {
                for c in lit
                    .chars()
                    .filter(|c| *c as u32 > 0x2000 && *c != '\u{fe0f}')
                {
                    let ok = ctx.fonts_mut(|f| f.has_glyph(&egui::FontId::proportional(14.0), c));
                    if !ok && !missing.contains(&c) {
                        missing.push(c);
                    }
                }
            }
        }
        assert!(
            missing.is_empty(),
            "glyphs missing from the fonts: {missing:?}"
        );
    }

    /// Clicking a window's ✕ must close it, for every window in the HUD.
    #[test]
    fn every_close_button_closes_its_window() {
        type Flag = fn(&mut Hud) -> &mut bool;
        let windows: [(&str, Flag); 9] = [
            ("Reading tools", |h| &mut h.sidebar_open),
            ("📚 Recent books", |h| &mut h.shelf_open),
            ("Controls", |h| &mut h.help_open),
            ("⚙ Settings", |h| &mut h.settings_open),
            ("🏠 Room", |h| &mut h.room_open),
            ("Search", |h| &mut h.search_open),
            ("⏱ Focus timer", |h| &mut h.focus_open),
            ("📊 Reading statistics", |h| &mut h.stats_open),
            ("🃏 Flashcards", |h| &mut h.cards_open),
        ];
        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(1600.0, 1000.0));
        let input = |events: Vec<egui::Event>| egui::RawInput {
            screen_rect: Some(screen),
            events,
            ..Default::default()
        };
        for (title, flag) in windows {
            let mut hud = Hud::new();
            hud.shelf_open = false;
            *flag(&mut hud) = true;
            let book = test_book();
            let model = model_with(Some(book));
            let ctx = egui::Context::default();
            let frame = |hud: &mut Hud, events: Vec<egui::Event>| {
                ctx.run_ui(input(events), |ui| {
                    hud.ui(ui, &model);
                })
                .drop_without_applying_deltas();
            };
            // Windows settle after a few frames (egui measures them first).
            for _ in 0..4 {
                frame(&mut hud, vec![]);
            }
            // The window is the tallest panel on screen (the bars are short).
            let rect = ctx
                .memory(|m| {
                    m.areas()
                        .visible_layer_ids()
                        .into_iter()
                        .filter(|l| l.order == egui::Order::Middle)
                        .filter_map(|l| m.area_rect(l.id))
                        .filter(|r| r.height() > 110.0)
                        .max_by(|a, b| a.area().total_cmp(&b.area()))
                })
                .unwrap_or_else(|| panic!("{title}: window not shown"));
            // The ✕ sits in the title bar's right end: try points there.
            let mut closed = false;
            'search: for dy in (6..34).step_by(3) {
                for dx in (6..40).step_by(3) {
                    let pos = egui::pos2(rect.right() - dx as f32, rect.top() + dy as f32);
                    let button = |pressed| egui::Event::PointerButton {
                        pos,
                        button: egui::PointerButton::Primary,
                        pressed,
                        modifiers: Default::default(),
                    };
                    frame(&mut hud, vec![egui::Event::PointerMoved(pos)]);
                    frame(&mut hud, vec![button(true)]);
                    frame(&mut hud, vec![button(false)]);
                    frame(&mut hud, vec![]);
                    if !*flag(&mut hud) {
                        closed = true;
                        break 'search;
                    }
                }
            }
            assert!(
                closed,
                "{title}: clicking ✕ did not close it (window {rect:?})"
            );
        }
    }

    /// No panel may overlap another panel or the bars, or leave the window, whatever
    /// combination is open and however small the window (down to a 1366×768 laptop at
    /// 150 % scaling).
    #[test]
    fn panels_never_overlap() {
        type Flag = fn(&mut Hud) -> &mut bool;
        let left: [(&str, Flag); 2] = [
            ("room", |h| &mut h.room_open),
            ("search", |h| &mut h.search_open),
        ];
        let right: [(&str, Flag); 2] = [
            ("sidebar", |h| &mut h.sidebar_open),
            ("settings", |h| &mut h.settings_open),
        ];
        let center: [(&str, Flag); 5] = [
            ("help", |h| &mut h.help_open),
            ("shelf", |h| &mut h.shelf_open),
            ("focus", |h| &mut h.focus_open),
            ("stats", |h| &mut h.stats_open),
            ("cards", |h| &mut h.cards_open),
        ];
        let week: Vec<(String, i64, i64)> = (0..7).map(|i| ("Mon".into(), i * 300, i)).collect();
        let recent: Vec<RecentEntry> = (0..12)
            .map(|i| RecentEntry {
                path: format!("/b{i}.pdf").into(),
                title: format!("A book with a fairly long title {i}"),
                page_count: 300,
                current_page: 12,
                missing: false,
            })
            .collect();
        for (w, h) in [
            (1920.0, 1080.0),
            (1280.0, 800.0),
            (1024.0, 640.0),
            (910.0, 512.0),
        ] {
            for (ln, lf) in left {
                for (rn, rf) in right {
                    for (cn, cf) in center {
                        let mut hud = Hud::new();
                        hud.shelf_open = false;
                        *lf(&mut hud) = true;
                        *rf(&mut hud) = true;
                        *cf(&mut hud) = true;
                        let mut model = model_with(Some(test_book()));
                        model.recent = &recent;
                        model.glass_active = true;
                        model.status = Some("Click the cover (or press →) to open the book.");
                        model.study.stats.week = &week;
                        let ctx = egui::Context::default();
                        let screen = egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(w, h));
                        for _ in 0..4 {
                            let input = egui::RawInput {
                                screen_rect: Some(screen),
                                ..Default::default()
                            };
                            ctx.run_ui(input, |ui| {
                                hud.ui(ui, &model);
                            })
                            .drop_without_applying_deltas();
                        }
                        let case = format!("{w}x{h} {ln}+{rn}+{cn}");
                        let rects = hud.panel_rects.clone();
                        // Bars plus at least one panel (narrow windows show fewer at once).
                        assert!(rects.len() >= 3, "{case}: panels shown: {}", rects.len());
                        if w >= 1280.0 {
                            assert_eq!(rects.len(), 5, "{case}: all three panels fit");
                        }
                        for r in &rects {
                            assert!(
                                screen.expand(0.5).contains_rect(*r),
                                "{case}: {r:?} leaves the window"
                            );
                        }
                        for (i, a) in rects.iter().enumerate() {
                            for b in &rects[i + 1..] {
                                let o = a.intersect(*b);
                                assert!(
                                    !o.is_positive() || o.area() < 1.0,
                                    "{case}: {a:?} overlaps {b:?}"
                                );
                            }
                        }
                    }
                }
            }
        }
    }
}
